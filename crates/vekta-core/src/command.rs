use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::error::CoreError;
use crate::model::{Document, Node, NodeId, RectNode, RgbaColor, TransactionId};

/// Current version of the `EditorCommand` mutation schema.
pub const COMMAND_SCHEMA_VERSION: u32 = 1;

/// Minimum allowed rectangle width/height in document coordinates.
pub const MIN_RECT_SIZE: f64 = 1.0;

/// Atomic command batch submitted by UI tools, inspector controls, or AI proposals.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Transaction {
    pub schema_version: u32,
    pub transaction_id: TransactionId,
    pub base_revision: u64,
    pub label: String,
    pub commands: Vec<EditorCommand>,
}

impl Transaction {
    #[must_use]
    pub fn new(base_revision: u64, label: impl Into<String>, commands: Vec<EditorCommand>) -> Self {
        Self {
            schema_version: COMMAND_SCHEMA_VERSION,
            transaction_id: TransactionId::new(),
            base_revision,
            label: label.into(),
            commands,
        }
    }
}

/// Versioned mutation commands operating on stable node IDs in document coordinates.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EditorCommand {
    /// Creates a new rectangle on the specified page.
    CreateRectangle {
        id: NodeId,
        page_id: NodeId,
        name: Option<String>,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
        fill: RgbaColor,
    },
    /// Translates one or more existing nodes by `(dx, dy)` in document coordinates.
    MoveNodes {
        node_ids: Vec<NodeId>,
        dx: f64,
        dy: f64,
    },
    /// Sets the exact position and dimensions of a rectangle in document coordinates.
    SetRectGeometry {
        node_id: NodeId,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
    },
    /// Sets the solid fill color of one or more nodes.
    SetFill {
        node_ids: Vec<NodeId>,
        fill: RgbaColor,
    },
    /// Deletes one or more child nodes from their parent pages.
    DeleteNodes { node_ids: Vec<NodeId> },
    /// Renames an existing node.
    RenameNode { node_id: NodeId, name: String },
}

/// Summary returned after an atomic transaction succeeds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TransactionSummary {
    pub transaction_id: TransactionId,
    pub base_revision: u64,
    pub resulting_revision: u64,
    pub label: String,
    pub created_nodes: Vec<NodeId>,
    pub modified_nodes: Vec<NodeId>,
    pub deleted_nodes: Vec<NodeId>,
}

/// Exact inverse step recorded for deterministic undo/redo.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) enum InverseAction {
    DeleteCreated {
        page_id: NodeId,
        node_id: NodeId,
    },
    RestoreNode {
        page_id: NodeId,
        index: usize,
        node: Node,
    },
    ReplaceNode {
        node: Node,
    },
}

/// Validates and applies `tx` atomically to a cloned copy of `doc`, returning
/// `(next_doc, inverse_actions, summary)` without mutating `doc` on error.
pub(crate) fn apply_transaction_atomic(
    doc: &Document,
    tx: &Transaction,
) -> Result<(Document, Vec<InverseAction>, TransactionSummary), CoreError> {
    if tx.schema_version != COMMAND_SCHEMA_VERSION {
        return Err(CoreError::UnsupportedCommandSchema {
            found: tx.schema_version,
            supported: COMMAND_SCHEMA_VERSION,
        });
    }
    if tx.base_revision != doc.revision {
        return Err(CoreError::RevisionMismatch {
            expected: doc.revision,
            actual: tx.base_revision,
        });
    }
    if tx.commands.is_empty() {
        return Err(CoreError::EmptyTransaction);
    }

    let mut next = doc.clone();
    let mut inverse = Vec::new();
    let mut created_nodes = Vec::new();
    let mut modified_nodes = Vec::new();
    let mut deleted_nodes = Vec::new();

    for cmd in &tx.commands {
        match cmd {
            EditorCommand::CreateRectangle {
                id,
                page_id,
                name,
                x,
                y,
                width,
                height,
                fill,
            } => {
                validate_rect_geometry(*id, *x, *y, *width, *height)?;
                if next.nodes.contains_key(id) {
                    return Err(CoreError::DuplicateNodeId(*id));
                }
                let node_name = match name {
                    Some(n) if !n.trim().is_empty() => n.trim().to_string(),
                    _ => next.next_rectangle_name(),
                };
                match next.nodes.get_mut(page_id) {
                    Some(Node::Page(page)) => {
                        page.children.push(*id);
                    }
                    Some(_) => return Err(CoreError::NotAPage(*page_id)),
                    None => return Err(CoreError::NodeNotFound(*page_id)),
                }
                next.nodes.insert(
                    *id,
                    Node::Rect(RectNode {
                        id: *id,
                        name: node_name,
                        x: *x,
                        y: *y,
                        width: *width,
                        height: *height,
                        fill: *fill,
                    }),
                );
                inverse.push(InverseAction::DeleteCreated {
                    page_id: *page_id,
                    node_id: *id,
                });
                created_nodes.push(*id);
            }
            EditorCommand::MoveNodes { node_ids, dx, dy } => {
                if !dx.is_finite() || !dy.is_finite() {
                    return Err(CoreError::InvalidGeometry {
                        node_id: node_ids.first().copied().unwrap_or(doc.active_page),
                        reason: "translation delta must be finite".to_string(),
                    });
                }
                for &node_id in node_ids {
                    let prev = next
                        .nodes
                        .get(&node_id)
                        .cloned()
                        .ok_or(CoreError::NodeNotFound(node_id))?;
                    match next.nodes.get_mut(&node_id) {
                        Some(Node::Rect(rect)) => {
                            let nx = rect.x + *dx;
                            let ny = rect.y + *dy;
                            validate_rect_geometry(node_id, nx, ny, rect.width, rect.height)?;
                            rect.x = nx;
                            rect.y = ny;
                        }
                        Some(Node::Page(_)) => return Err(CoreError::NotARectangle(node_id)),
                        None => return Err(CoreError::NodeNotFound(node_id)),
                    }
                    inverse.push(InverseAction::ReplaceNode { node: prev });
                    if !modified_nodes.contains(&node_id) {
                        modified_nodes.push(node_id);
                    }
                }
            }
            EditorCommand::SetRectGeometry {
                node_id,
                x,
                y,
                width,
                height,
            } => {
                validate_rect_geometry(*node_id, *x, *y, *width, *height)?;
                let prev = next
                    .nodes
                    .get(node_id)
                    .cloned()
                    .ok_or(CoreError::NodeNotFound(*node_id))?;
                match next.nodes.get_mut(node_id) {
                    Some(Node::Rect(rect)) => {
                        rect.x = *x;
                        rect.y = *y;
                        rect.width = *width;
                        rect.height = *height;
                    }
                    Some(Node::Page(_)) => return Err(CoreError::NotARectangle(*node_id)),
                    None => return Err(CoreError::NodeNotFound(*node_id)),
                }
                inverse.push(InverseAction::ReplaceNode { node: prev });
                if !modified_nodes.contains(node_id) {
                    modified_nodes.push(*node_id);
                }
            }
            EditorCommand::SetFill { node_ids, fill } => {
                for &node_id in node_ids {
                    let prev = next
                        .nodes
                        .get(&node_id)
                        .cloned()
                        .ok_or(CoreError::NodeNotFound(node_id))?;
                    match next.nodes.get_mut(&node_id) {
                        Some(Node::Rect(rect)) => {
                            rect.fill = *fill;
                        }
                        Some(Node::Page(page)) => {
                            page.background = *fill;
                        }
                        None => return Err(CoreError::NodeNotFound(node_id)),
                    }
                    inverse.push(InverseAction::ReplaceNode { node: prev });
                    if !modified_nodes.contains(&node_id) {
                        modified_nodes.push(node_id);
                    }
                }
            }
            EditorCommand::DeleteNodes { node_ids } => {
                for &node_id in node_ids {
                    if next.pages.contains(&node_id) {
                        return Err(CoreError::CannotDeletePage(node_id));
                    }
                    let page_id = next
                        .parent_page_of(node_id)
                        .ok_or(CoreError::NodeNotFound(node_id))?;
                    let index = match next.nodes.get_mut(&page_id) {
                        Some(Node::Page(page)) => {
                            let idx = page
                                .children
                                .iter()
                                .position(|&id| id == node_id)
                                .ok_or(CoreError::NodeNotFound(node_id))?;
                            page.children.remove(idx);
                            idx
                        }
                        _ => return Err(CoreError::NotAPage(page_id)),
                    };
                    let removed = next
                        .nodes
                        .remove(&node_id)
                        .ok_or(CoreError::NodeNotFound(node_id))?;
                    inverse.push(InverseAction::RestoreNode {
                        page_id,
                        index,
                        node: removed,
                    });
                    deleted_nodes.push(node_id);
                }
            }
            EditorCommand::RenameNode { node_id, name } => {
                let trimmed = name.trim();
                if trimmed.is_empty() {
                    return Err(CoreError::InvalidGeometry {
                        node_id: *node_id,
                        reason: "node name cannot be empty".to_string(),
                    });
                }
                let prev = next
                    .nodes
                    .get(node_id)
                    .cloned()
                    .ok_or(CoreError::NodeNotFound(*node_id))?;
                match next.nodes.get_mut(node_id) {
                    Some(Node::Page(page)) => page.name = trimmed.to_string(),
                    Some(Node::Rect(rect)) => rect.name = trimmed.to_string(),
                    None => return Err(CoreError::NodeNotFound(*node_id)),
                }
                inverse.push(InverseAction::ReplaceNode { node: prev });
                if !modified_nodes.contains(node_id) {
                    modified_nodes.push(*node_id);
                }
            }
        }
    }

    next.revision += 1;
    let summary = TransactionSummary {
        transaction_id: tx.transaction_id,
        base_revision: tx.base_revision,
        resulting_revision: next.revision,
        label: tx.label.clone(),
        created_nodes,
        modified_nodes,
        deleted_nodes,
    };

    Ok((next, inverse, summary))
}

/// Applies inverse actions in reverse order to revert a transaction.
pub(crate) fn apply_inverse_actions(
    doc: &Document,
    actions: &[InverseAction],
) -> Result<Document, CoreError> {
    let mut next = doc.clone();
    for action in actions.iter().rev() {
        match action {
            InverseAction::DeleteCreated { page_id, node_id } => {
                if let Some(Node::Page(page)) = next.nodes.get_mut(page_id) {
                    page.children.retain(|&id| id != *node_id);
                }
                next.nodes.remove(node_id);
            }
            InverseAction::RestoreNode {
                page_id,
                index,
                node,
            } => {
                let id = node.id();
                if let Some(Node::Page(page)) = next.nodes.get_mut(page_id) {
                    let insert_at = (*index).min(page.children.len());
                    page.children.insert(insert_at, id);
                }
                next.nodes.insert(id, node.clone());
            }
            InverseAction::ReplaceNode { node } => {
                next.nodes.insert(node.id(), node.clone());
            }
        }
    }
    next.revision += 1;
    Ok(next)
}

fn validate_rect_geometry(
    node_id: NodeId,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
) -> Result<(), CoreError> {
    if !x.is_finite() || !y.is_finite() || !width.is_finite() || !height.is_finite() {
        return Err(CoreError::InvalidGeometry {
            node_id,
            reason: "coordinates and dimensions must be finite".to_string(),
        });
    }
    if width < MIN_RECT_SIZE || height < MIN_RECT_SIZE {
        return Err(CoreError::InvalidGeometry {
            node_id,
            reason: format!(
                "width ({width}) and height ({height}) must be at least {MIN_RECT_SIZE}"
            ),
        });
    }
    Ok(())
}
