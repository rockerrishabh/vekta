use std::collections::{HashMap, HashSet};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::command::{
    Transaction, TransactionSummary, apply_inverse_actions, apply_transaction_atomic,
};
use crate::error::CoreError;
use crate::format::{HistoryEntry, RecoveryRecord, RecoveryRecordKind, RecoverySnapshot};
use crate::model::{Document, DocumentId, Node, NodeId, PageNode, RgbaColor, TransactionId};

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
    pub pages: Vec<PageSummaryView>,
    pub page_name: String,
    pub page_width: f64,
    pub page_height: f64,
    pub page_background: RgbaColor,
    pub layers: Vec<LayerItemView>,
    pub selection: Vec<NodeId>,
    pub selected_rect: Option<SelectedRectView>,
    pub can_undo: bool,
    pub can_redo: bool,
    pub undo_label: Option<String>,
    pub redo_label: Option<String>,
}

/// Layer tree item derived from Rust scene state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct LayerItemView {
    pub id: NodeId,
    pub name: String,
    pub kind: String,
    pub depth: usize,
    pub selected: bool,
    pub visible: bool,
    pub locked: bool,
    pub fill: Option<RgbaColor>,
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
    page_selections: HashMap<NodeId, Vec<NodeId>>,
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
    pub fn from_document(document: Document, is_clean: bool) -> Self {
        let active_page = document.initial_active_page().unwrap_or_default();
        Self {
            document,
            active_page,
            page_selections: HashMap::new(),
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            selection: Vec::new(),
            saved_undo_depth: if is_clean { Some(0) } else { None },
        }
    }

    /// Restores a session from a recovery snapshot and replays any newer journal records.
    pub fn from_recovery(
        snapshot: RecoverySnapshot,
        records: &[RecoveryRecord],
    ) -> Result<Self, CoreError> {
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
            page_selections: HashMap::new(),
            undo_stack: snapshot.undo_stack,
            redo_stack: snapshot.redo_stack,
            selection: Vec::new(),
            saved_undo_depth: snapshot.saved_undo_depth,
        };
        session.replay_recovery_records(records)?;
        session.ensure_valid_active_page();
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
        self.active_page = page_id;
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
        if let Some(title) = new_title {
            self.document.title = title;
        }
        if self.document.revision == saved_revision {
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
    #[must_use]
    pub fn to_recovery_snapshot(
        &self,
        file_path: Option<String>,
        created_at_unix_ms: Option<u64>,
    ) -> RecoverySnapshot {
        RecoverySnapshot {
            document_id: self.document.id,
            file_path,
            created_at_unix_ms,
            active_page: Some(self.active_page),
            document: self.document.clone(),
            undo_stack: self.undo_stack.clone(),
            redo_stack: self.redo_stack.clone(),
            saved_undo_depth: self.saved_undo_depth,
        }
    }

    /// Validates and applies a `Transaction` atomically, pushing an undo entry and returning a
    /// recovery journal record.
    pub fn apply_transaction(&mut self, tx: Transaction) -> Result<CommittedMutation, CoreError> {
        let (next_doc, inverse, summary) = apply_transaction_atomic(&self.document, &tx)?;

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
        let entry = self.undo_stack.pop().ok_or(CoreError::NothingToUndo)?;
        let base_revision = self.document.revision;
        let next_doc = apply_inverse_actions(&self.document, &entry.inverse)?;
        let resulting_revision = next_doc.revision;
        let label = entry.label.clone();

        self.document = next_doc;
        self.redo_stack.push(entry);
        self.ensure_valid_active_page();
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
        let entry = self.redo_stack.pop().ok_or(CoreError::NothingToRedo)?;
        let mut forward = entry.forward.clone();
        forward.base_revision = self.document.revision;
        let (next_doc, inverse, mut summary) = apply_transaction_atomic(&self.document, &forward)?;

        let tx_id = TransactionId::new();
        summary.transaction_id = tx_id;
        summary.label = format!("Redo {}", entry.label);

        self.document = next_doc;
        self.undo_stack.push(HistoryEntry {
            label: entry.label,
            forward,
            inverse,
        });
        self.ensure_valid_active_page();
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

    /// Replays recovery journal records in revision order, skipping entries already covered
    /// by the current document revision and deduplicating by `transaction_id`.
    pub fn replay_recovery_records(
        &mut self,
        records: &[RecoveryRecord],
    ) -> Result<usize, CoreError> {
        let mut sorted: Vec<&RecoveryRecord> = records
            .iter()
            .filter(|r| r.document_id == self.document.id)
            .collect();
        sorted.sort_by_key(|r| (r.base_revision, r.resulting_revision));

        let mut seen_txs = HashSet::new();
        let mut replayed = 0usize;

        for record in sorted {
            if !seen_txs.insert(record.transaction_id) {
                continue;
            }
            if record.resulting_revision <= self.document.revision {
                continue;
            }
            if record.base_revision != self.document.revision {
                return Err(CoreError::RecoveryError(format!(
                    "non-contiguous recovery record: expected base_revision {}, found {}",
                    self.document.revision, record.base_revision
                )));
            }
            match &record.action {
                RecoveryRecordKind::ApplyTransaction { transaction } => {
                    let mut tx = transaction.clone();
                    tx.base_revision = self.document.revision;
                    self.apply_transaction(tx)?;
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
        let (page_name, page_width, page_height, page_background, children) = match page {
            Ok(p) => (
                p.name.clone(),
                p.width,
                p.height,
                p.background,
                p.children.as_slice(),
            ),
            Err(_) => (
                "Page 1".to_string(),
                Document::DEFAULT_PAGE_WIDTH,
                Document::DEFAULT_PAGE_HEIGHT,
                RgbaColor::WHITE,
                &[][..],
            ),
        };

        let mut layers = Vec::new();
        self.collect_layer_views(children, 0, &mut layers);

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

        EditorViewState {
            document_id: self.document.id,
            title: self.document.title.clone(),
            revision: self.document.revision,
            dirty: self.is_dirty(),
            active_page_id: self.active_page,
            pages,
            page_name,
            page_width,
            page_height,
            page_background,
            layers,
            selection: self.selection.clone(),
            selected_rect,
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

    fn collect_layer_views(&self, children: &[NodeId], depth: usize, out: &mut Vec<LayerItemView>) {
        for &child_id in children.iter().rev() {
            let Some(node) = self.document.nodes.get(&child_id) else {
                continue;
            };
            match node {
                Node::Rect(r) => out.push(LayerItemView {
                    id: r.id,
                    name: r.name.clone(),
                    kind: "rectangle".to_string(),
                    depth,
                    selected: self.selection.contains(&r.id),
                    visible: r.visible,
                    locked: r.locked,
                    fill: Some(r.fill),
                }),
                Node::Frame(f) => {
                    out.push(LayerItemView {
                        id: f.id,
                        name: f.name.clone(),
                        kind: "frame".to_string(),
                        depth,
                        selected: self.selection.contains(&f.id),
                        visible: f.visible,
                        locked: f.locked,
                        fill: f.fill,
                    });
                    self.collect_layer_views(&f.children, depth + 1, out);
                }
                Node::Group(g) => {
                    out.push(LayerItemView {
                        id: g.id,
                        name: g.name.clone(),
                        kind: "group".to_string(),
                        depth,
                        selected: self.selection.contains(&g.id),
                        visible: g.visible,
                        locked: g.locked,
                        fill: None,
                    });
                    self.collect_layer_views(&g.children, depth + 1, out);
                }
                Node::Page(_) => {}
            }
        }
    }
}
