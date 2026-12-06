use std::collections::HashSet;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::command::{
    Transaction, TransactionSummary, apply_inverse_actions, apply_transaction_atomic,
};
use crate::error::CoreError;
use crate::format::{HistoryEntry, RecoveryRecord, RecoveryRecordKind, RecoverySnapshot};
use crate::model::{Document, DocumentId, Node, NodeId, RgbaColor, TransactionId};

/// Derived read-only view of the editor state exposed to React UI panels.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct EditorViewState {
    pub document_id: DocumentId,
    pub title: String,
    pub revision: u64,
    pub dirty: bool,
    pub active_page_id: NodeId,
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
    pub selected: bool,
    pub fill: RgbaColor,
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
    pub fill: RgbaColor,
}

/// Outcome returned when a mutation commits and should be journaled.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CommittedMutation {
    pub summary: TransactionSummary,
    pub recovery_record: RecoveryRecord,
    pub view: EditorViewState,
}

/// Authoritative single-document editor session with undo/redo, selection, and recovery support.
#[derive(Debug, Clone)]
pub struct EditorSession {
    document: Document,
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

    /// Creates a session from a loaded document.
    #[must_use]
    pub fn from_document(document: Document, is_clean: bool) -> Self {
        Self {
            document,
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
        let mut session = Self {
            document: snapshot.document,
            undo_stack: snapshot.undo_stack,
            redo_stack: snapshot.redo_stack,
            selection: Vec::new(),
            saved_undo_depth: snapshot.saved_undo_depth,
        };
        session.replay_recovery_records(records)?;
        Ok(session)
    }

    #[must_use]
    pub fn document(&self) -> &Document {
        &self.document
    }

    #[must_use]
    pub fn revision(&self) -> u64 {
        self.document.revision
    }

    #[must_use]
    pub fn is_dirty(&self) -> bool {
        self.saved_undo_depth != Some(self.undo_stack.len())
    }

    #[must_use]
    pub fn selection(&self) -> &[NodeId] {
        &self.selection
    }

    /// Replaces the current runtime selection without mutating the document or dirty state.
    pub fn set_selection(&mut self, node_ids: Vec<NodeId>) {
        let mut valid = Vec::with_capacity(node_ids.len());
        for id in node_ids {
            if self.document.nodes.contains_key(&id)
                && id != self.document.active_page
                && !valid.contains(&id)
            {
                valid.push(id);
            }
        }
        self.selection = valid;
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

        // Prune deleted nodes from selection; auto-select newly created nodes.
        self.selection
            .retain(|id| self.document.nodes.contains_key(id));
        if !summary.created_nodes.is_empty() {
            self.selection = summary.created_nodes.clone();
        }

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
        self.selection
            .retain(|id| self.document.nodes.contains_key(id));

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
        self.selection
            .retain(|id| self.document.nodes.contains_key(id));
        if !summary.created_nodes.is_empty() {
            self.selection = summary.created_nodes.clone();
        }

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
        let page = self.document.active_page_node();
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

        // Top-most layer first in UI layer panel (reverse of bottom-to-top render order).
        let mut layers = Vec::with_capacity(children.len());
        for &child_id in children.iter().rev() {
            if let Some(Node::Rect(rect)) = self.document.nodes.get(&child_id) {
                layers.push(LayerItemView {
                    id: rect.id,
                    name: rect.name.clone(),
                    kind: "rectangle".to_string(),
                    selected: self.selection.contains(&rect.id),
                    fill: rect.fill,
                });
            }
        }

        let selected_rect = self.selection.first().and_then(|id| {
            if let Some(Node::Rect(rect)) = self.document.nodes.get(id) {
                Some(SelectedRectView {
                    id: rect.id,
                    name: rect.name.clone(),
                    x: rect.x,
                    y: rect.y,
                    width: rect.width,
                    height: rect.height,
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
            active_page_id: self.document.active_page,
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
}
