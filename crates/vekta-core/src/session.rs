use std::collections::{HashMap, HashSet};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::command::{
    Transaction, TransactionSummary, apply_inverse_actions, apply_transaction_atomic,
};
use crate::error::CoreError;
use crate::format::{
    HistoryEntry, MAX_RECOVERY_COMMANDS_PER_TRANSACTION, MAX_RECOVERY_COMMANDS_TOTAL,
    MAX_RECOVERY_HISTORY_ENTRIES, MAX_RECOVERY_INVERSE_ACTIONS, RecoveryRecord, RecoveryRecordKind,
    RecoverySnapshot, RecoveryWorkMeter, doc_work_units, transaction_work_units,
    validate_recovery_records, work_delta_units,
};
use crate::model::{Document, DocumentId, Guide, Node, NodeId, PageNode, RgbaColor, TransactionId};

/// Why a scene-valid snapshot cannot be fully recovered (PR 4C).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DegradedRecoveryReason {
    /// History/journal reconstruction exceeds the deterministic work budget.
    BudgetExhausted,
    /// Undo/redo history fails reconstruction (mismatch or invalid entries).
    HistoryInvalid,
    /// Snapshot history is intact but journal replay cannot complete.
    JournalInvalid,
}

/// Outcome of checking whether a snapshot qualifies for degraded
/// (snapshot-only) recovery. Scene invalidity is an `Err`, never an
/// eligibility outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DegradedEligibility {
    FullRecoveryIntact,
    Degraded(DegradedRecoveryReason),
}

impl RecoverySnapshot {
    /// Validates snapshot metadata and proves its undo/redo entries apply to their historical states.
    pub fn validate(&self) -> Result<(), CoreError> {
        let mut meter = RecoveryWorkMeter::new();
        self.validate_with_meter(&mut meter)
    }

    /// Charges this validation against `meter` (shared with journal replay
    /// when called from `EditorSession::from_recovery`, so one recovery
    /// operation has one cumulative deterministic budget).
    pub fn validate_with_meter(&self, meter: &mut RecoveryWorkMeter) -> Result<(), CoreError> {
        let snapshot_units = self.validate_scene_with_meter(meter)?;
        self.validate_history_with_meter(meter, snapshot_units)
    }

    /// Scene-only validation: identity consistency and the document's own
    /// invariants, with no history reconstruction. Returns the snapshot's
    /// work units for history-phase reservation math.
    pub fn validate_scene(&self) -> Result<(), CoreError> {
        let mut meter = RecoveryWorkMeter::new();
        self.validate_scene_with_meter(&mut meter).map(|_| ())
    }

    pub fn validate_scene_with_meter(
        &self,
        meter: &mut RecoveryWorkMeter,
    ) -> Result<u64, CoreError> {
        if self.document_id != self.document.id {
            return Err(CoreError::RecoveryError(
                "recovery snapshot document_id does not match its document".to_string(),
            ));
        }
        let snapshot_units = doc_work_units(&self.document);
        meter.charge(snapshot_units)?;
        self.document.validate()?;
        if let Some(active_page) = self.active_page
            && !matches!(self.document.nodes.get(&active_page), Some(Node::Page(_)))
        {
            return Err(CoreError::RecoveryError(format!(
                "recovery snapshot active_page references missing or non-page node {active_page}"
            )));
        }
        if self
            .file_path
            .as_ref()
            .is_some_and(|path| path.trim().is_empty())
        {
            return Err(CoreError::RecoveryError(
                "recovery snapshot file_path must not be empty".to_string(),
            ));
        }
        Ok(snapshot_units)
    }

    /// Classifies degraded-recovery eligibility (PR 4C): scene validity is
    /// required; history reconstruction failure (budget or corruption)
    /// yields `Degraded` with the failure class preserved.
    pub fn degraded_eligibility(&self) -> Result<DegradedEligibility, CoreError> {
        let mut scene_meter = RecoveryWorkMeter::new();
        let units = self.validate_scene_with_meter(&mut scene_meter)?;
        let mut meter = RecoveryWorkMeter::new();
        match self.validate_history_with_meter(&mut meter, units) {
            Ok(()) => Ok(DegradedEligibility::FullRecoveryIntact),
            Err(CoreError::RecoveryBudgetExhausted { .. }) => Ok(DegradedEligibility::Degraded(
                DegradedRecoveryReason::BudgetExhausted,
            )),
            Err(_) => Ok(DegradedEligibility::Degraded(
                DegradedRecoveryReason::HistoryInvalid,
            )),
        }
    }

    /// Builds the fresh-identity snapshot for degraded recovery: new
    /// document id, revision sequence restarted at 0 (monotonic within
    /// the new identity regardless of the original chain, including an
    /// exhausted original), empty history, no save destination, and no
    /// saved checkpoint (dirty until an explicit save).
    #[must_use]
    pub fn degraded_snapshot(&self, new_id: DocumentId) -> RecoverySnapshot {
        let mut document = self.document.clone();
        document.id = new_id;
        document.revision = 0;
        // The source snapshot was validated by the caller before this
        // fresh-identity copy was built; normalize its schema here too.
        document.schema_version = crate::model::CURRENT_DOCUMENT_SCHEMA_VERSION;
        RecoverySnapshot {
            document_id: new_id,
            file_path: None,
            created_at_unix_ms: self.created_at_unix_ms,
            active_page: self.active_page,
            document,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            saved_undo_depth: None,
        }
    }

    fn validate_history_with_meter(
        &self,
        meter: &mut RecoveryWorkMeter,
        snapshot_units: u64,
    ) -> Result<(), CoreError> {
        let total_entries = self.undo_stack.len().saturating_add(self.redo_stack.len());
        if total_entries > MAX_RECOVERY_HISTORY_ENTRIES {
            return Err(CoreError::RecoveryError(format!(
                "recovery history exceeds the maximum of {MAX_RECOVERY_HISTORY_ENTRIES} entries"
            )));
        }
        if self
            .saved_undo_depth
            .is_some_and(|depth| depth > total_entries)
        {
            return Err(CoreError::RecoveryError(
                "recovery snapshot saved_undo_depth exceeds its history length".to_string(),
            ));
        }
        // Historical reconstruction below uses synthetic revisions: walking
        // undo history backwards from a snapshot at u64::MAX must not
        // require live-revision headroom, and the reconstruction
        // comparisons already ignore revision values. A snapshot whose
        // live revision is exhausted is therefore still validatable as
        // long as its history entries are within the bounds above.

        let mut transaction_ids = HashSet::with_capacity(total_entries);
        let mut total_commands = 0usize;
        for entry in self.undo_stack.iter().chain(&self.redo_stack) {
            if entry.label != entry.forward.label {
                return Err(CoreError::RecoveryError(
                    "recovery history label does not match its forward transaction".to_string(),
                ));
            }
            if entry.forward.transaction_id.0.is_nil()
                || !transaction_ids.insert(entry.forward.transaction_id)
            {
                return Err(CoreError::RecoveryError(
                    "recovery history contains a nil or duplicate transaction id".to_string(),
                ));
            }
            if entry.forward.commands.is_empty()
                || entry.forward.commands.len() > MAX_RECOVERY_COMMANDS_PER_TRANSACTION
            {
                return Err(CoreError::RecoveryError(format!(
                    "history transaction command count must be between 1 and {MAX_RECOVERY_COMMANDS_PER_TRANSACTION}"
                )));
            }
            if entry.inverse.len() > MAX_RECOVERY_INVERSE_ACTIONS {
                return Err(CoreError::RecoveryError(format!(
                    "history inverse exceeds the maximum of {MAX_RECOVERY_INVERSE_ACTIONS} actions"
                )));
            }
            total_commands = total_commands.saturating_add(entry.forward.commands.len());
            if total_commands > MAX_RECOVERY_COMMANDS_TOTAL {
                return Err(CoreError::RecoveryError(format!(
                    "recovery history exceeds the maximum of {MAX_RECOVERY_COMMANDS_TOTAL} commands"
                )));
            }
            // Replay reservation for this entry: inverse reconstruction
            // (clone + validate) plus forward replay (clone + validate)
            // at snapshot-document scale, plus command/payload/inverse
            // processing. Charged here so oversized histories fail in the
            // metadata loop, before any replay traversal runs; candidate
            // growth beyond snapshot scale is topped up per step below.
            let entry_units = snapshot_units
                .saturating_mul(4)
                .saturating_add(transaction_work_units(&entry.forward))
                .saturating_add(entry.inverse.len() as u64);
            meter.charge(entry_units)?;
        }

        let mut earliest = self.document.clone();
        for entry in self.undo_stack.iter().rev() {
            meter.charge(work_delta_units(&earliest, snapshot_units))?;
            earliest.revision = 0;
            // apply_inverse_actions validates its candidate (PR3C), so no
            // separate per-step validate pass is needed here.
            earliest = apply_inverse_actions(&earliest, &entry.inverse)?;
        }

        let mut replayed = earliest;
        for entry in &self.undo_stack {
            meter.charge(work_delta_units(&replayed, snapshot_units))?;
            replayed.revision = 0;
            let mut forward = entry.forward.clone();
            forward.base_revision = replayed.revision;
            let (next, inverse, _) = apply_transaction_atomic(&replayed, &forward)?;
            if inverse != entry.inverse {
                return Err(CoreError::RecoveryError(format!(
                    "undo history inverse does not match transaction '{}'",
                    entry.label
                )));
            }
            replayed = next;
        }
        if !documents_match_ignoring_revision(&replayed, &self.document) {
            return Err(CoreError::RecoveryError(
                "undo history does not reconstruct the snapshot document".to_string(),
            ));
        }

        let mut future = self.document.clone();
        for entry in self.redo_stack.iter().rev() {
            meter.charge(work_delta_units(&future, snapshot_units))?;
            let before = future.clone();
            future.revision = 0;
            let mut forward = entry.forward.clone();
            forward.base_revision = future.revision;
            let (next, inverse, _) = apply_transaction_atomic(&future, &forward)?;
            if inverse != entry.inverse {
                return Err(CoreError::RecoveryError(format!(
                    "redo history inverse does not match transaction '{}'",
                    entry.label
                )));
            }
            meter.charge(work_delta_units(&next, snapshot_units))?;
            let restored = apply_inverse_actions(&next, &entry.inverse)?;
            if !documents_match_ignoring_revision(&restored, &before) {
                return Err(CoreError::RecoveryError(format!(
                    "redo history inverse does not restore the state before '{}'",
                    entry.label
                )));
            }
            future = next;
        }
        Ok(())
    }
}

fn documents_match_ignoring_revision(left: &Document, right: &Document) -> bool {
    let mut left = left.clone();
    let mut right = right.clone();
    left.revision = 0;
    right.revision = 0;
    left == right
}

/// Persisted-history target: half the reader budget. The other half is
/// reserved for journal replay after the checkpoint (one cumulative
/// meter spans snapshot validation + journal replay in `from_recovery`),
/// so a checkpoint at the full limit would leave no journal headroom.
const SNAPSHOT_HISTORY_TARGET_UNITS: u64 = crate::format::MAX_RECOVERY_WORK_UNITS / 2;

/// Computes the persisted (pruned) history stacks for a recovery
/// snapshot: drops oldest undo entries first (then oldest redo) until
/// the reader reservation — initial document pass plus per-entry
/// clone+validate reservation at snapshot scale plus command/payload/
/// inverse work, mirroring the PR4B meter charges — fits the target.
/// Returns adjusted saved depth (`None` when the saved position itself
/// was pruned away).
fn pruned_history_stacks(
    session: &EditorSession,
) -> (Vec<HistoryEntry>, Vec<HistoryEntry>, Option<usize>) {
    let doc_units = doc_work_units(&session.document);
    let entry_cost = |entry: &HistoryEntry| {
        doc_units
            .saturating_mul(4)
            .saturating_add(transaction_work_units(&entry.forward))
            .saturating_add(entry.inverse.len() as u64)
    };
    let undo_costs: Vec<u64> = session.undo_stack.iter().map(&entry_cost).collect();
    let redo_costs: Vec<u64> = session.redo_stack.iter().map(&entry_cost).collect();
    let mut total = doc_units;
    for cost in undo_costs.iter().chain(&redo_costs) {
        total = total.saturating_add(*cost);
    }

    let mut undo_drop = 0usize;
    let mut redo_drop = 0usize;
    while total > SNAPSHOT_HISTORY_TARGET_UNITS {
        if undo_drop < undo_costs.len() {
            total = total.saturating_sub(undo_costs[undo_drop]);
            undo_drop += 1;
        } else if redo_drop < redo_costs.len() {
            total = total.saturating_sub(redo_costs[redo_drop]);
            redo_drop += 1;
        } else {
            break;
        }
    }

    let saved_undo_depth = match session.saved_undo_depth {
        Some(depth) if depth > undo_drop => Some(depth - undo_drop),
        _ => None,
    };
    (
        session.undo_stack[undo_drop..].to_vec(),
        session.redo_stack[redo_drop..].to_vec(),
        saved_undo_depth,
    )
}

/// Admission charge for cloning a whole session as a replay candidate:
/// the document pass plus every history entry's command/inverse volume.
fn session_work_units(session: &EditorSession) -> u64 {
    let mut units = doc_work_units(&session.document);
    for entry in session.undo_stack.iter().chain(&session.redo_stack) {
        units = units
            .saturating_add(transaction_work_units(&entry.forward))
            .saturating_add(entry.inverse.len() as u64);
    }
    units
}

/// Compact page metadata exposed to the UI page bar and view state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PageSummaryView {
    pub id: NodeId,
    pub name: String,
    pub width: f64,
    pub height: f64,
}

/// Derived read-only view of the editor state exposed to React UI panels.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct EditorViewState {
    pub document_id: DocumentId,
    pub title: String,
    pub revision: u64,
    pub dirty: bool,
    pub active_page_id: NodeId,
    pub editing_scope_id: NodeId,
    pub guides_visible: bool,
    pub guides: Vec<Guide>,
    pub pages: Vec<PageSummaryView>,
    pub page_name: String,
    pub page_width: f64,
    pub page_height: f64,
    /// "legacy_bounded" | "infinite" (schema v3 page surface mode).
    pub page_surface: String,
    pub page_background: RgbaColor,
    pub layers: Vec<LayerItemView>,
    pub selection: Vec<NodeId>,
    pub selected_rect: Option<SelectedRectView>,
    pub selected_node: Option<SelectedNodeView>,
    #[serde(default)]
    pub selection_fillable_count: usize,
    #[serde(default)]
    pub selection_fill: Option<RgbaColor>,
    #[serde(default)]
    pub selection_fill_mixed: bool,
    #[serde(default)]
    pub selection_can_clear_fill: bool,
    pub can_undo: bool,
    pub can_redo: bool,
    pub undo_label: Option<String>,
    pub redo_label: Option<String>,
}

/// Layer tree item derived from Rust scene state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct LayerItemView {
    pub id: NodeId,
    pub parent_id: NodeId,
    pub index_in_parent: usize,
    pub name: String,
    pub kind: String,
    pub depth: usize,
    pub has_children: bool,
    pub child_count: usize,
    pub selected: bool,
    pub visible: bool,
    pub effectively_visible: bool,
    pub locked: bool,
    pub effectively_locked: bool,
    pub fill: Option<RgbaColor>,
    /// Parent-local pose, used for canvas frame-label projection.
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub rotation_deg: f64,
}

/// Selected node details for the inspector panel (`rectangle`, `frame`, or `group`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SelectedNodeView {
    pub id: NodeId,
    pub kind: String,
    pub name: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub rotation_deg: f64,
    pub fill: Option<RgbaColor>,
    pub clip_content: Option<bool>,
    pub visible: bool,
    pub locked: bool,
    #[serde(default)]
    pub effectively_locked: bool,
}

/// Selected rectangle details for the inspector panel.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SelectedRectView {
    pub id: NodeId,
    pub name: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub rotation_deg: f64,
    pub fill: RgbaColor,
}

/// Outcome returned when a mutation commits and should be journaled.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CommittedMutation {
    pub summary: TransactionSummary,
    pub recovery_record: RecoveryRecord,
    pub view: EditorViewState,
}

/// Authoritative single-document editor session with undo/redo, active page, selection, and recovery.
#[derive(Debug, Clone)]
pub struct EditorSession {
    document: Document,
    active_page: NodeId,
    editing_scope: NodeId,
    page_scopes: HashMap<NodeId, NodeId>,
    page_selections: HashMap<NodeId, Vec<NodeId>>,
    guides_visible: bool,
    undo_stack: Vec<HistoryEntry>,
    redo_stack: Vec<HistoryEntry>,
    selection: Vec<NodeId>,
    saved_undo_depth: Option<usize>,
}

impl EditorSession {
    /// Creates a new untitled editor session with one blank page.
    #[must_use]
    pub fn new_untitled() -> Self {
        Self::from_document(Document::new_default("Untitled"), true)
    }

    /// Creates a session from a loaded document, seeding active page from legacy `v1` hint or `pages[0]`.
    #[must_use]
    pub fn from_document(mut document: Document, is_clean: bool) -> Self {
        // Normalize older-schema documents (e.g. recovered v2 snapshots)
        // to the current schema; migration is additive (v2 -> v3 adds
        // serde-defaulted page surfaces only).
        document.schema_version = crate::model::CURRENT_DOCUMENT_SCHEMA_VERSION;
        let active_page = document.initial_active_page().unwrap_or_default();
        Self {
            document,
            active_page,
            editing_scope: active_page,
            page_scopes: HashMap::new(),
            page_selections: HashMap::new(),
            guides_visible: true,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            selection: Vec::new(),
            saved_undo_depth: if is_clean { Some(0) } else { None },
        }
    }

    /// Restores a session from a recovery snapshot and replays any newer journal records.
    pub fn from_recovery(
        mut snapshot: RecoverySnapshot,
        records: &[RecoveryRecord],
    ) -> Result<Self, CoreError> {
        let mut meter = RecoveryWorkMeter::new();
        snapshot.validate_with_meter(&mut meter)?;
        // Normalize ONLY after validation at the snapshot's own schema
        // version has passed (validation rejects future versions, so
        // this can never conceal an unsupported newer document):
        // recovered sessions continue on the current schema lineage,
        // matching from_document, so checkpoints/saves written from a
        // recovered v2 session are authored as v3.
        if snapshot.document.schema_version < crate::model::CURRENT_DOCUMENT_SCHEMA_VERSION {
            snapshot.document.schema_version = crate::model::CURRENT_DOCUMENT_SCHEMA_VERSION;
        }
        let initial_page = snapshot
            .active_page
            .filter(|id| {
                snapshot.document.pages.contains(id)
                    && matches!(snapshot.document.nodes.get(id), Some(Node::Page(_)))
            })
            .or_else(|| snapshot.document.initial_active_page())
            .unwrap_or_default();
        let mut session = Self {
            document: snapshot.document,
            active_page: initial_page,
            editing_scope: initial_page,
            page_scopes: HashMap::new(),
            page_selections: HashMap::new(),
            guides_visible: true,
            undo_stack: snapshot.undo_stack,
            redo_stack: snapshot.redo_stack,
            selection: Vec::new(),
            saved_undo_depth: snapshot.saved_undo_depth,
        };
        // The freshly built session is disposable on error, so replay runs
        // directly into it under the same cumulative meter (no candidate
        // clone needed; a failure returns no session at all).
        let initial_units = doc_work_units(&session.document);
        session.replay_into(records, &mut meter, initial_units)?;
        session.ensure_valid_active_page();
        session.ensure_valid_editing_scope();
        Ok(session)
    }

    #[must_use]
    pub fn document(&self) -> &Document {
        &self.document
    }

    #[must_use]
    pub fn active_page(&self) -> NodeId {
        self.active_page
    }

    #[must_use]
    pub fn editing_scope(&self) -> NodeId {
        self.editing_scope
    }

    #[must_use]
    pub fn guides_visible(&self) -> bool {
        self.guides_visible
    }

    pub fn set_guides_visible(&mut self, visible: bool) {
        self.guides_visible = visible;
    }

    /// Enters a `Frame` or `Group` container on the active page as the current editing scope.
    pub fn enter_scope(&mut self, container_id: NodeId) -> Result<(), CoreError> {
        if self.document.parent_page_of(container_id) != Some(self.active_page) {
            return Err(CoreError::NodeNotFound(container_id));
        }
        match self.document.nodes.get(&container_id) {
            Some(Node::Page(_) | Node::Frame(_) | Node::Group(_)) => {}
            Some(_) => return Err(CoreError::NotAContainer(container_id)),
            None => return Err(CoreError::NodeNotFound(container_id)),
        }
        self.editing_scope = container_id;
        self.page_scopes.insert(self.active_page, container_id);
        Ok(())
    }

    /// Exits the current container scope one level up toward the active page without touching document state.
    pub fn exit_scope(&mut self) -> bool {
        if self.editing_scope == self.active_page {
            return false;
        }
        self.editing_scope = self
            .document
            .parent_of(self.editing_scope)
            .unwrap_or(self.active_page);
        self.ensure_valid_editing_scope();
        self.set_selection(Vec::new());
        true
    }

    pub fn active_page_node(&self) -> Result<&PageNode, CoreError> {
        self.document.page_node(self.active_page)
    }

    #[must_use]
    pub fn revision(&self) -> u64 {
        self.document.revision
    }

    #[must_use]
    pub fn undo_depth(&self) -> usize {
        self.undo_stack.len()
    }

    #[must_use]
    pub fn redo_depth(&self) -> usize {
        self.redo_stack.len()
    }

    #[must_use]
    pub fn is_dirty(&self) -> bool {
        self.saved_undo_depth != Some(self.undo_stack.len())
    }

    #[must_use]
    pub fn selection(&self) -> &[NodeId] {
        &self.selection
    }

    /// Switches the session's active page and restores that page's saved selection without
    /// mutating `Document`, `revision`, `undo_depth`, or `dirty`.
    pub fn switch_page(&mut self, page_id: NodeId) -> Result<(), CoreError> {
        if !self.document.pages.contains(&page_id) {
            return match self.document.nodes.get(&page_id) {
                Some(_) => Err(CoreError::NotAPage(page_id)),
                None => Err(CoreError::NodeNotFound(page_id)),
            };
        }
        let _ = self.document.page_node(page_id)?;
        if page_id == self.active_page {
            return Ok(());
        }
        self.page_selections
            .insert(self.active_page, self.selection.clone());
        self.page_scopes
            .insert(self.active_page, self.editing_scope);
        self.active_page = page_id;
        self.editing_scope = self.page_scopes.get(&page_id).copied().unwrap_or(page_id);
        self.ensure_valid_editing_scope();
        let restored = self
            .page_selections
            .get(&page_id)
            .cloned()
            .unwrap_or_default();
        self.set_selection(restored);
        Ok(())
    }

    /// Replaces the current runtime selection without mutating the document or dirty state.
    pub fn set_selection(&mut self, node_ids: Vec<NodeId>) {
        let mut valid = Vec::with_capacity(node_ids.len());
        for id in node_ids {
            if self.document.nodes.contains_key(&id)
                && self.document.parent_page_of(id) == Some(self.active_page)
                && !matches!(self.document.nodes.get(&id), Some(Node::Page(_)))
                && !valid.contains(&id)
            {
                valid.push(id);
            }
        }
        self.selection = valid.clone();
        self.page_selections.insert(self.active_page, valid);
    }

    /// Marks the current undo depth as saved only if the live document revision still matches
    /// `saved_revision` (preventing edits committed during an async save from appearing clean).
    pub fn mark_saved_at_revision(&mut self, saved_revision: u64, new_title: Option<String>) {
        // Validate first: a stale saved_revision must not mutate the
        // document (title included) on its way to marking unsaved.
        if self.document.revision == saved_revision {
            if let Some(title) = new_title {
                self.document.title = title;
            }
            self.saved_undo_depth = Some(self.undo_stack.len());
        } else {
            self.saved_undo_depth = None;
        }
    }

    /// Marks the current undo depth as saved (called after synchronous save succeeds).
    pub fn mark_saved(&mut self, new_title: Option<String>) {
        self.mark_saved_at_revision(self.document.revision, new_title);
    }

    /// Captures a serializable snapshot for crash recovery or untitled persistence.
    ///
    /// RLC-01 lifecycle policy: the *persisted* history copy is pruned
    /// (oldest undo entries first, then oldest redo entries) until its
    /// projected reader reservation fits `MAX_RECOVERY_WORK_UNITS`, so a
    /// checkpoint written by supported editing always remains readable by
    /// the bounded recovery reader. The live session's stacks are never
    /// touched. If pruning discards the saved checkpoint position, the
    /// snapshot's `saved_undo_depth` becomes `None` (dirty) rather than a
    /// manufactured clean marker. Document edits are never pruned — only
    /// historical undo/redo reconstruction entries.
    #[must_use]
    pub fn to_recovery_snapshot(
        &self,
        file_path: Option<String>,
        created_at_unix_ms: Option<u64>,
    ) -> RecoverySnapshot {
        let (undo_stack, redo_stack, saved_undo_depth) = pruned_history_stacks(self);
        RecoverySnapshot {
            document_id: self.document.id,
            file_path,
            created_at_unix_ms,
            active_page: Some(self.active_page),
            document: self.document.clone(),
            undo_stack,
            redo_stack,
            saved_undo_depth,
        }
    }

    /// Validates and applies a `Transaction` atomically, pushing an undo entry and returning a
    /// recovery journal record.
    pub fn apply_transaction(&mut self, tx: Transaction) -> Result<CommittedMutation, CoreError> {
        let (next_doc, inverse, summary) = apply_transaction_atomic(&self.document, &tx)?;

        // No-op transaction (1.5e): resulting == base means the document is
        // unchanged. Push no history, clear no redo, emit no journal record
        // (the returned record is a placeholder with base == resulting that
        // the WASM finalize path refuses to enqueue). Session state,
        // selection, and dirty markers are all preserved exactly.
        if summary.resulting_revision == summary.base_revision {
            let recovery_record = RecoveryRecord {
                document_id: self.document.id,
                transaction_id: summary.transaction_id,
                base_revision: summary.base_revision,
                resulting_revision: summary.resulting_revision,
                action: RecoveryRecordKind::ApplyTransaction { transaction: tx },
            };
            return Ok(CommittedMutation {
                summary,
                recovery_record,
                view: self.view_state(),
            });
        }

        if let Some(saved_depth) = self.saved_undo_depth
            && self.undo_stack.len() < saved_depth
        {
            // Diverged from the saved branch of history.
            self.saved_undo_depth = None;
        }

        self.undo_stack.push(HistoryEntry {
            label: tx.label.clone(),
            forward: tx.clone(),
            inverse,
        });
        self.redo_stack.clear();
        self.document = next_doc;
        self.ensure_valid_active_page();
        self.ensure_valid_editing_scope();

        // Prune deleted nodes from selection; auto-select newly created non-page nodes on active page.
        self.selection.retain(|id| {
            self.document.nodes.contains_key(id)
                && self.document.parent_page_of(*id) == Some(self.active_page)
        });
        let created_on_active: Vec<NodeId> = summary
            .created_nodes
            .iter()
            .copied()
            .filter(|id| {
                !matches!(self.document.nodes.get(id), Some(Node::Page(_)))
                    && self.document.parent_page_of(*id) == Some(self.active_page)
            })
            .collect();
        if !created_on_active.is_empty() {
            self.selection = created_on_active;
        }
        self.page_selections
            .insert(self.active_page, self.selection.clone());

        let recovery_record = RecoveryRecord {
            document_id: self.document.id,
            transaction_id: summary.transaction_id,
            base_revision: summary.base_revision,
            resulting_revision: summary.resulting_revision,
            action: RecoveryRecordKind::ApplyTransaction { transaction: tx },
        };

        Ok(CommittedMutation {
            summary,
            recovery_record,
            view: self.view_state(),
        })
    }

    /// Undoes the latest transaction as one atomic step and produces a recovery record.
    pub fn undo(&mut self) -> Result<CommittedMutation, CoreError> {
        // Inspect without removing: the entry transfers to the redo stack
        // only after the candidate document applied successfully, so a
        // failed undo (e.g. revision exhaustion) consumes no history.
        let entry = self
            .undo_stack
            .last()
            .cloned()
            .ok_or(CoreError::NothingToUndo)?;
        let base_revision = self.document.revision;
        let next_doc = apply_inverse_actions(&self.document, &entry.inverse)?;
        let resulting_revision = next_doc.revision;
        let label = entry.label.clone();

        let popped = self.undo_stack.pop();
        debug_assert!(popped.is_some());
        self.document = next_doc;
        self.redo_stack.push(entry);
        self.ensure_valid_active_page();
        self.ensure_valid_editing_scope();
        self.selection.retain(|id| {
            self.document.nodes.contains_key(id)
                && self.document.parent_page_of(*id) == Some(self.active_page)
        });
        self.page_selections
            .insert(self.active_page, self.selection.clone());

        let tx_id = TransactionId::new();
        let summary = TransactionSummary {
            transaction_id: tx_id,
            base_revision,
            resulting_revision,
            label: format!("Undo {label}"),
            created_nodes: Vec::new(),
            modified_nodes: Vec::new(),
            deleted_nodes: Vec::new(),
        };
        let recovery_record = RecoveryRecord {
            document_id: self.document.id,
            transaction_id: tx_id,
            base_revision,
            resulting_revision,
            action: RecoveryRecordKind::Undo,
        };

        Ok(CommittedMutation {
            summary,
            recovery_record,
            view: self.view_state(),
        })
    }

    /// Redoes the latest undone transaction as one atomic step and produces a recovery record.
    pub fn redo(&mut self) -> Result<CommittedMutation, CoreError> {
        // Inspect without removing: the entry transfers back to the undo
        // stack only after successful application, mirroring undo().
        let entry = self
            .redo_stack
            .last()
            .cloned()
            .ok_or(CoreError::NothingToRedo)?;
        let mut forward = entry.forward.clone();
        forward.base_revision = self.document.revision;
        let (next_doc, inverse, mut summary) = apply_transaction_atomic(&self.document, &forward)?;

        // No-op redo (forward already reflected in the document): consume
        // the redo entry, push no undo entry, emit no journal record.
        if summary.resulting_revision == summary.base_revision {
            let popped = self.redo_stack.pop();
            debug_assert!(popped.is_some());
            let recovery_record = RecoveryRecord {
                document_id: self.document.id,
                transaction_id: summary.transaction_id,
                base_revision: summary.base_revision,
                resulting_revision: summary.resulting_revision,
                action: RecoveryRecordKind::Redo,
            };
            return Ok(CommittedMutation {
                summary,
                recovery_record,
                view: self.view_state(),
            });
        }

        let tx_id = TransactionId::new();
        summary.transaction_id = tx_id;
        summary.label = format!("Redo {}", entry.label);

        let popped = self.redo_stack.pop();
        debug_assert!(popped.is_some());
        self.document = next_doc;
        self.undo_stack.push(HistoryEntry {
            label: entry.label,
            forward,
            inverse,
        });
        self.ensure_valid_active_page();
        self.ensure_valid_editing_scope();
        self.selection.retain(|id| {
            self.document.nodes.contains_key(id)
                && self.document.parent_page_of(*id) == Some(self.active_page)
        });
        let created_on_active: Vec<NodeId> = summary
            .created_nodes
            .iter()
            .copied()
            .filter(|id| {
                !matches!(self.document.nodes.get(id), Some(Node::Page(_)))
                    && self.document.parent_page_of(*id) == Some(self.active_page)
            })
            .collect();
        if !created_on_active.is_empty() {
            self.selection = created_on_active;
        }
        self.page_selections
            .insert(self.active_page, self.selection.clone());

        let recovery_record = RecoveryRecord {
            document_id: self.document.id,
            transaction_id: tx_id,
            base_revision: summary.base_revision,
            resulting_revision: summary.resulting_revision,
            action: RecoveryRecordKind::Redo,
        };

        Ok(CommittedMutation {
            summary,
            recovery_record,
            view: self.view_state(),
        })
    }

    /// Validates and replays recovery journal records not already covered by the snapshot.
    pub fn replay_recovery_records(
        &mut self,
        records: &[RecoveryRecord],
    ) -> Result<usize, CoreError> {
        let mut meter = RecoveryWorkMeter::new();
        self.replay_recovery_records_with_meter(records, &mut meter)
    }

    /// Atomic replay under a caller-supplied cumulative meter: records are
    /// applied to an isolated candidate clone of this session and only
    /// committed back on complete success, so any failure (validation,
    /// execution, budget) preserves this session's full observable state.
    pub fn replay_recovery_records_with_meter(
        &mut self,
        records: &[RecoveryRecord],
        meter: &mut RecoveryWorkMeter,
    ) -> Result<usize, CoreError> {
        meter.charge(session_work_units(self))?;
        let initial_units = doc_work_units(&self.document);
        let mut candidate = self.clone();
        let replayed = candidate.replay_into(records, meter, initial_units)?;
        *self = candidate;
        Ok(replayed)
    }

    fn replay_into(
        &mut self,
        records: &[RecoveryRecord],
        meter: &mut RecoveryWorkMeter,
        initial_units: u64,
    ) -> Result<usize, CoreError> {
        let validated =
            validate_recovery_records(records, self.document.id, self.document.revision, meter)?;
        let mut replayed = 0usize;

        for record in &validated {
            if record.resulting_revision <= self.document.revision {
                continue;
            }
            if record.base_revision != self.document.revision {
                return Err(CoreError::RecoveryError(format!(
                    "non-contiguous recovery record: expected base_revision {}, found {}",
                    self.document.revision, record.base_revision
                )));
            }
            // Charge before applying: clone+validate reservation at the
            // initial document scale, growth delta above it, and the
            // session-finalization ancestor/selection work per commit.
            let units = initial_units
                .saturating_mul(2)
                .saturating_add(work_delta_units(&self.document, initial_units))
                .saturating_add(self.selection.len() as u64);
            meter.charge(units)?;
            match &record.action {
                RecoveryRecordKind::ApplyTransaction { transaction } => {
                    self.apply_transaction(transaction.clone())?;
                }
                RecoveryRecordKind::Undo => {
                    self.undo()?;
                }
                RecoveryRecordKind::Redo => {
                    self.redo()?;
                }
            }
            if self.document.revision != record.resulting_revision {
                return Err(CoreError::RecoveryError(format!(
                    "inconsistent recovery record revision: expected resulting_revision {}, got {}",
                    record.resulting_revision, self.document.revision
                )));
            }
            replayed += 1;
        }
        Ok(replayed)
    }

    /// Derives the UI view model directly from authoritative Rust state.
    #[must_use]
    pub fn view_state(&self) -> EditorViewState {
        let pages: Vec<PageSummaryView> = self
            .document
            .pages
            .iter()
            .filter_map(|pid| {
                if let Some(Node::Page(p)) = self.document.nodes.get(pid) {
                    Some(PageSummaryView {
                        id: p.id,
                        name: p.name.clone(),
                        width: p.width,
                        height: p.height,
                    })
                } else {
                    None
                }
            })
            .collect();

        let page = self.active_page_node();
        let (page_name, page_width, page_height, page_surface, page_background, guides, children) =
            match page {
                Ok(p) => (
                    p.name.clone(),
                    p.width,
                    p.height,
                    match p.surface {
                        crate::model::PageSurface::Infinite => "infinite".to_string(),
                        crate::model::PageSurface::LegacyBounded => "legacy_bounded".to_string(),
                    },
                    p.background,
                    p.guides.clone(),
                    p.children.as_slice(),
                ),
                Err(_) => (
                    "Page 1".to_string(),
                    Document::DEFAULT_PAGE_WIDTH,
                    Document::DEFAULT_PAGE_HEIGHT,
                    "legacy_bounded".to_string(),
                    RgbaColor::WHITE,
                    Vec::new(),
                    &[][..],
                ),
            };

        let mut layers = Vec::new();
        self.collect_layer_views(self.active_page, children, 0, true, false, &mut layers);

        let selected_rect = self.selection.first().and_then(|id| {
            if let Some(Node::Rect(rect)) = self.document.nodes.get(id) {
                Some(SelectedRectView {
                    id: rect.id,
                    name: rect.name.clone(),
                    x: rect.x,
                    y: rect.y,
                    width: rect.width,
                    height: rect.height,
                    rotation_deg: rect.rotation_deg,
                    fill: rect.fill,
                })
            } else {
                None
            }
        });

        let selected_node = if self.selection.len() == 1 {
            self.selection.first().and_then(|&id| {
                let eff_locked = self.document.is_effectively_locked(id);
                match self.document.nodes.get(&id) {
                    Some(Node::Rect(r)) => Some(SelectedNodeView {
                        id: r.id,
                        kind: "rectangle".to_string(),
                        name: r.name.clone(),
                        x: r.x,
                        y: r.y,
                        width: r.width,
                        height: r.height,
                        rotation_deg: r.rotation_deg,
                        fill: Some(r.fill),
                        clip_content: None,
                        visible: r.visible,
                        locked: r.locked,
                        effectively_locked: eff_locked,
                    }),
                    Some(Node::Frame(f)) => Some(SelectedNodeView {
                        id: f.id,
                        kind: "frame".to_string(),
                        name: f.name.clone(),
                        x: f.x,
                        y: f.y,
                        width: f.width,
                        height: f.height,
                        rotation_deg: f.rotation_deg,
                        fill: f.fill,
                        clip_content: Some(f.clip_content),
                        visible: f.visible,
                        locked: f.locked,
                        effectively_locked: eff_locked,
                    }),
                    Some(Node::Group(g)) => Some(SelectedNodeView {
                        id: g.id,
                        kind: "group".to_string(),
                        name: g.name.clone(),
                        x: g.x,
                        y: g.y,
                        width: g.width,
                        height: g.height,
                        rotation_deg: g.rotation_deg,
                        fill: None,
                        clip_content: None,
                        visible: g.visible,
                        locked: g.locked,
                        effectively_locked: eff_locked,
                    }),
                    _ => None,
                }
            })
        } else {
            None
        };

        let mut selection_fillable_count = 0usize;
        let mut unlocked_rect_count = 0usize;
        let mut unlocked_frame_count = 0usize;
        let mut any_frame_filled = false;
        let mut first_fill: Option<Option<RgbaColor>> = None;
        let mut selection_fill_mixed = false;
        for &id in &self.selection {
            if self.document.is_effectively_locked(id) {
                continue;
            }
            let node_fill = match self.document.nodes.get(&id) {
                Some(Node::Rect(r)) => {
                    unlocked_rect_count += 1;
                    Some(r.fill)
                }
                Some(Node::Frame(f)) => {
                    unlocked_frame_count += 1;
                    if f.fill.is_some() {
                        any_frame_filled = true;
                    }
                    f.fill
                }
                _ => continue,
            };
            selection_fillable_count += 1;
            match first_fill {
                None => first_fill = Some(node_fill),
                Some(existing) if existing != node_fill => {
                    selection_fill_mixed = true;
                }
                Some(_) => {}
            }
        }
        let selection_fill = if !selection_fill_mixed {
            first_fill.flatten()
        } else {
            None
        };
        let selection_can_clear_fill =
            unlocked_rect_count == 0 && unlocked_frame_count > 0 && any_frame_filled;

        EditorViewState {
            document_id: self.document.id,
            title: self.document.title.clone(),
            revision: self.document.revision,
            dirty: self.is_dirty(),
            active_page_id: self.active_page,
            editing_scope_id: self.editing_scope,
            guides_visible: self.guides_visible,
            guides,
            pages,
            page_name,
            page_width,
            page_height,
            page_surface,
            page_background,
            layers,
            selection: self.selection.clone(),
            selected_rect,
            selected_node,
            selection_fillable_count,
            selection_fill,
            selection_fill_mixed,
            selection_can_clear_fill,
            can_undo: !self.undo_stack.is_empty(),
            can_redo: !self.redo_stack.is_empty(),
            undo_label: self.undo_stack.last().map(|e| e.label.clone()),
            redo_label: self.redo_stack.last().map(|e| e.label.clone()),
        }
    }

    fn ensure_valid_active_page(&mut self) {
        if !self.document.pages.contains(&self.active_page)
            || !matches!(
                self.document.nodes.get(&self.active_page),
                Some(Node::Page(_))
            )
        {
            self.active_page = self.document.initial_active_page().unwrap_or_default();
        }
    }

    fn ensure_valid_editing_scope(&mut self) {
        let valid = self.document.parent_page_of(self.editing_scope) == Some(self.active_page)
            && matches!(
                self.document.nodes.get(&self.editing_scope),
                Some(Node::Page(_) | Node::Frame(_) | Node::Group(_))
            );
        if !valid {
            self.editing_scope = self.active_page;
        }
        self.page_scopes
            .insert(self.active_page, self.editing_scope);
    }

    fn collect_layer_views(
        &self,
        parent_id: NodeId,
        children: &[NodeId],
        depth: usize,
        parent_visible: bool,
        parent_locked: bool,
        out: &mut Vec<LayerItemView>,
    ) {
        for (idx, &child_id) in children.iter().enumerate().rev() {
            let Some(node) = self.document.nodes.get(&child_id) else {
                continue;
            };
            let eff_vis = parent_visible && node.is_visible();
            let eff_lock = parent_locked || node.is_locked();
            match node {
                Node::Rect(r) => out.push(LayerItemView {
                    id: r.id,
                    parent_id,
                    index_in_parent: idx,
                    name: r.name.clone(),
                    kind: "rectangle".to_string(),
                    depth,
                    has_children: false,
                    child_count: 0,
                    selected: self.selection.contains(&r.id),
                    visible: r.visible,
                    effectively_visible: eff_vis,
                    locked: r.locked,
                    effectively_locked: eff_lock,
                    fill: Some(r.fill),
                    x: r.x,
                    y: r.y,
                    width: r.width,
                    height: r.height,
                    rotation_deg: r.rotation_deg,
                }),
                Node::Frame(f) => {
                    out.push(LayerItemView {
                        id: f.id,
                        parent_id,
                        index_in_parent: idx,
                        name: f.name.clone(),
                        kind: "frame".to_string(),
                        depth,
                        has_children: !f.children.is_empty(),
                        child_count: f.children.len(),
                        selected: self.selection.contains(&f.id),
                        visible: f.visible,
                        effectively_visible: eff_vis,
                        locked: f.locked,
                        effectively_locked: eff_lock,
                        fill: f.fill,
                        x: f.x,
                        y: f.y,
                        width: f.width,
                        height: f.height,
                        rotation_deg: f.rotation_deg,
                    });
                    self.collect_layer_views(f.id, &f.children, depth + 1, eff_vis, eff_lock, out);
                }
                Node::Group(g) => {
                    out.push(LayerItemView {
                        id: g.id,
                        parent_id,
                        index_in_parent: idx,
                        name: g.name.clone(),
                        kind: "group".to_string(),
                        depth,
                        has_children: !g.children.is_empty(),
                        child_count: g.children.len(),
                        selected: self.selection.contains(&g.id),
                        visible: g.visible,
                        effectively_visible: eff_vis,
                        locked: g.locked,
                        effectively_locked: eff_lock,
                        fill: None,
                        x: g.x,
                        y: g.y,
                        width: g.width,
                        height: g.height,
                        rotation_deg: g.rotation_deg,
                    });
                    self.collect_layer_views(g.id, &g.children, depth + 1, eff_vis, eff_lock, out);
                }
                Node::Page(_) => {}
            }
        }
    }
}
