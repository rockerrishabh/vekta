use std::collections::HashSet;

use kurbo::{Point, Rect};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::error::CoreError;
use crate::math::{local_affine, normalize_angle_deg, recover_local_pose, transformed_aabb};
use crate::model::{
    Document, FrameNode, GroupNode, Guide, GuideAxis, MAX_DOCUMENT_GUIDES, MAX_DOCUMENT_NODES,
    MAX_GEOMETRY_MAGNITUDE, MAX_HIERARCHY_DEPTH, Node, NodeId, PageNode, PageSurface, RectNode,
    RgbaColor, TransactionId,
};

/// Current version of the `EditorCommand` mutation schema.
pub const COMMAND_SCHEMA_VERSION: u32 = 1;

/// Minimum allowed node width/height in parent-local coordinates.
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

/// Versioned mutation commands operating on stable node IDs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EditorCommand {
    /// Creates a new rectangle inside the specified container (`Page`, `Frame`, or `Group`).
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
    /// Creates a new frame container inside the specified container (`Page`, `Frame`, or `Group`).
    CreateFrame {
        id: NodeId,
        parent_id: NodeId,
        name: Option<String>,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
        #[serde(default)]
        rotation_deg: f64,
        #[serde(default)]
        fill: Option<RgbaColor>,
        #[serde(default = "default_true_cmd")]
        clip_content: bool,
    },
    /// Groups existing sibling nodes under a tight-fitting `GroupNode` at the top-most child index.
    CreateGroup {
        id: NodeId,
        parent_id: NodeId,
        name: Option<String>,
        child_ids: Vec<NodeId>,
    },
    /// Dissolves a group into its parent container at the group's layer index, preserving world poses.
    Ungroup { group_id: NodeId },
    /// Moves nodes to a new parent container (or index), preserving page-space poses.
    ReparentNodes {
        node_ids: Vec<NodeId>,
        new_parent_id: NodeId,
        #[serde(default)]
        index: Option<usize>,
    },
    /// Translates one or more existing nodes by `(dx, dy)` in their respective parent-local coordinates.
    MoveNodes {
        node_ids: Vec<NodeId>,
        dx: f64,
        dy: f64,
    },
    /// Sets the exact position and dimensions of a rectangle in parent-local coordinates.
    SetRectGeometry {
        node_id: NodeId,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
    },
    /// Sets position, dimensions, and rotation of a `Rect`, `Frame`, or `Group` in parent-local space.
    SetNodeTransform {
        node_id: NodeId,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
        rotation_deg: f64,
    },
    /// Sets the solid fill color of one or more nodes (or frame background).
    SetFill {
        node_ids: Vec<NodeId>,
        fill: RgbaColor,
    },
    /// Clears the optional background fill of one or more `Frame` nodes to transparent (`None`).
    ClearFill { node_ids: Vec<NodeId> },
    /// Sets page artboard dimensions (`width`, `height`) cleanly in one undo step.
    ResizePage {
        page_id: NodeId,
        width: f64,
        height: f64,
    },
    /// Sets visibility (`visible`) on a node without affecting sibling world poses.
    SetVisibility { node_id: NodeId, visible: bool },
    /// Sets lock flag (`locked`) on a node.
    SetLocked { node_id: NodeId, locked: bool },
    /// Toggles `clip_content` on a `FrameNode`.
    SetFrameClip { node_id: NodeId, clip_content: bool },
    /// Creates a new page in the document.
    CreatePage {
        id: NodeId,
        name: Option<String>,
        width: f64,
        height: f64,
        background: RgbaColor,
        /// Page surface mode; defaults to LegacyBounded so historical
        /// (v2-era) journals replay with identical semantics.
        #[serde(default)]
        surface: PageSurface,
    },
    /// Deletes a page from the document (fails with `CannotDeleteLastPage` if only 1 page remains).
    DeletePage { page_id: NodeId },
    /// Duplicates a page and its whole subtree with fresh identifiers.
    /// `node_replacements` maps every node in the source subtree
    /// (including the page itself) to its fresh id, in preorder;
    /// `guide_replacements` does the same for the page's guides.
    /// Carrying the full map in the command keeps replay deterministic.
    DuplicatePage {
        source_page_id: NodeId,
        node_replacements: Vec<(NodeId, NodeId)>,
        guide_replacements: Vec<(NodeId, NodeId)>,
    },
    /// Sets the document title (trimmed; non-empty; bounded length).
    SetDocumentTitle { title: String },
    /// Reorders a page to `new_index` in `Document.pages`.
    ReorderPage { page_id: NodeId, new_index: usize },
    /// Deletes one or more child nodes (and their subtrees) from their parents.
    DeleteNodes { node_ids: Vec<NodeId> },
    /// Renames an existing node.
    RenameNode { node_id: NodeId, name: String },
    /// Creates an alignment guide on the specified page in page coordinates.
    CreateGuide {
        id: NodeId,
        page_id: NodeId,
        axis: GuideAxis,
        position: f64,
    },
    /// Moves an existing alignment guide to a new position in page coordinates.
    MoveGuide {
        page_id: NodeId,
        guide_id: NodeId,
        position: f64,
    },
    /// Removes an alignment guide from the specified page.
    DeleteGuide { page_id: NodeId, guide_id: NodeId },
    /// Inserts a cloned/pasted subtree (`root_id` plus descendants in `nodes`) into `parent_id`
    /// at optional child `index` (appending on top when `None`).
    InsertSubtree {
        parent_id: NodeId,
        #[serde(default)]
        index: Option<usize>,
        root_id: NodeId,
        nodes: Vec<Node>,
    },
}

fn default_true_cmd() -> bool {
    true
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
        parent_id: NodeId,
        node_id: NodeId,
    },
    RestoreNodeEntry {
        node: Node,
    },
    ReplaceNode {
        node: Node,
    },
    DeletePage {
        page_id: NodeId,
    },
    /// Removes a page and its entire subtree (undo of DuplicatePage).
    DeletePageSubtree {
        page_id: NodeId,
    },
    RestorePage {
        index: usize,
        page: PageNode,
    },
    RestorePageOrder {
        pages: Vec<NodeId>,
    },
    RemoveInsertedNode {
        node_id: NodeId,
    },
    SetDocumentTitle {
        title: String,
    },
}

fn depth_limit_error(node_id: NodeId) -> CoreError {
    CoreError::InvalidGeometry {
        node_id,
        reason: format!("scene hierarchy exceeds the maximum depth of {MAX_HIERARCHY_DEPTH}"),
    }
}

/// Rejects when adding `additional` nodes would exceed the documented
/// total-node bound (pages included), evaluated against the candidate.
fn ensure_node_capacity(doc: &Document, additional: usize) -> Result<(), CoreError> {
    let total = doc.nodes.len().checked_add(additional).ok_or_else(|| {
        CoreError::InvalidDocument(format!(
            "document exceeds the maximum of {MAX_DOCUMENT_NODES} nodes"
        ))
    })?;
    if total > MAX_DOCUMENT_NODES {
        return Err(CoreError::InvalidDocument(format!(
            "document exceeds the maximum of {MAX_DOCUMENT_NODES} nodes"
        )));
    }
    Ok(())
}

/// Ancestor count of `node_id` under the page-root convention (page = 0).
/// Bounded: bails as soon as the limit is exceeded and is cycle-safe, so
/// it is safe to run against temporarily invalid candidate states.
fn hierarchy_depth_of(doc: &Document, node_id: NodeId) -> Result<usize, CoreError> {
    let mut visited = HashSet::new();
    let mut depth = 0usize;
    let mut cur = node_id;
    loop {
        if !visited.insert(cur) {
            return Err(CoreError::InvalidGeometry {
                node_id: cur,
                reason: "scene hierarchy contains a cycle".to_string(),
            });
        }
        match doc.parent_of(cur) {
            Some(parent) => {
                depth = depth
                    .checked_add(1)
                    .ok_or_else(|| depth_limit_error(node_id))?;
                if depth > MAX_HIERARCHY_DEPTH {
                    return Err(depth_limit_error(node_id));
                }
                cur = parent;
            }
            None => break,
        }
    }
    Ok(depth)
}

/// Height (longest edge count) of the subtree rooted at `root` in the
/// candidate. Iterative and cycle/ownership-checked; bails once the
/// depth limit is provably exceeded so work stays bounded.
fn subtree_height(doc: &Document, root: NodeId) -> Result<usize, CoreError> {
    let mut visited = HashSet::new();
    let mut stack = vec![(root, 0usize)];
    let mut height = 0usize;
    while let Some((cur, rel)) = stack.pop() {
        if !visited.insert(cur) {
            return Err(CoreError::InvalidGeometry {
                node_id: cur,
                reason: "subtree contains a cycle or repeated ownership".to_string(),
            });
        }
        if rel > height {
            height = rel;
        }
        if rel >= MAX_HIERARCHY_DEPTH {
            return Err(depth_limit_error(root));
        }
        let node = doc.nodes.get(&cur).ok_or(CoreError::NodeNotFound(cur))?;
        if let Some(children) = node.children() {
            for &cid in children {
                let next_rel = rel.checked_add(1).ok_or_else(|| depth_limit_error(root))?;
                stack.push((cid, next_rel));
            }
        }
    }
    Ok(height)
}

/// Ensures a new child under `parent_id` would land within the depth limit.
fn ensure_child_depth(
    doc: &Document,
    parent_id: NodeId,
    child_id: NodeId,
) -> Result<(), CoreError> {
    let parent_depth = hierarchy_depth_of(doc, parent_id)?;
    match parent_depth.checked_add(1) {
        Some(depth) if depth <= MAX_HIERARCHY_DEPTH => Ok(()),
        _ => Err(depth_limit_error(child_id)),
    }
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
    // Checked before cloning: a document at u64::MAX remains readable and
    // saveable, but no operation may produce a further revision.
    let resulting_revision = doc
        .revision
        .checked_add(1)
        .ok_or(CoreError::RevisionExhausted(doc.revision))?;

    let mut next = doc.clone();
    let mut inverse = Vec::new();
    let mut created_nodes = Vec::new();
    let mut modified_nodes = Vec::new();
    let mut deleted_nodes = Vec::new();
    let mut deferred_refits: Vec<NodeId> = Vec::new();

    for cmd in &tx.commands {
        // Coordinate-basis contract: InsertSubtree root poses are expressed
        // in the destination parent's local frame as of that command's
        // execution in the candidate. Paste/duplication builders precompute
        // a whole batch against the pre-transaction destination frame, so
        // deferred refits must NOT drain between inserts of one batch —
        // refitting the destination mid-batch shifts its origin and strands
        // later inserts in the old basis (the S06 world x=60 -> x=10
        // corruption). Structural commands that read destination bounds or
        // transforms (group/ungroup/reparent/delete) still drain first and
        // observe refitted intermediate state; deferred refits run once at
        // transaction end, preserving every inserted child's world pose.
        if matches!(
            cmd,
            EditorCommand::CreateGroup { .. }
                | EditorCommand::Ungroup { .. }
                | EditorCommand::ReparentNodes { .. }
                | EditorCommand::DeleteNodes { .. }
        ) {
            for pid in deferred_refits.drain(..) {
                refit_ancestor_groups(&mut next, Some(pid), &mut inverse);
            }
        }
        match cmd {
            EditorCommand::CreateRectangle {
                id,
                page_id: parent_id,
                name,
                x,
                y,
                width,
                height,
                fill,
            } => {
                validate_rect_geometry(*id, *x, *y, *width, *height, 0.0)?;
                if next.nodes.contains_key(id) {
                    return Err(CoreError::DuplicateNodeId(*id));
                }
                ensure_container_unlocked(&next, *parent_id)?;
                ensure_node_capacity(&next, 1)?;
                ensure_child_depth(&next, *parent_id, *id)?;
                let node_name = match name {
                    Some(n) if !n.trim().is_empty() => n.trim().to_string(),
                    _ => next.next_rectangle_name(),
                };
                append_child_to_container(&mut next, *parent_id, *id)?;
                next.nodes.insert(
                    *id,
                    Node::Rect(RectNode {
                        id: *id,
                        name: node_name,
                        x: *x,
                        y: *y,
                        width: *width,
                        height: *height,
                        rotation_deg: 0.0,
                        fill: *fill,
                        visible: true,
                        locked: false,
                    }),
                );
                inverse.push(InverseAction::DeleteCreated {
                    parent_id: *parent_id,
                    node_id: *id,
                });
                if !deferred_refits.contains(parent_id) {
                    deferred_refits.push(*parent_id);
                }
                created_nodes.push(*id);
            }
            EditorCommand::CreateFrame {
                id,
                parent_id,
                name,
                x,
                y,
                width,
                height,
                rotation_deg,
                fill,
                clip_content,
            } => {
                validate_rect_geometry(*id, *x, *y, *width, *height, *rotation_deg)?;
                if next.nodes.contains_key(id) {
                    return Err(CoreError::DuplicateNodeId(*id));
                }
                ensure_container_unlocked(&next, *parent_id)?;
                ensure_node_capacity(&next, 1)?;
                ensure_child_depth(&next, *parent_id, *id)?;
                let node_name = match name {
                    Some(n) if !n.trim().is_empty() => n.trim().to_string(),
                    _ => next.next_frame_name(),
                };
                append_child_to_container(&mut next, *parent_id, *id)?;
                next.nodes.insert(
                    *id,
                    Node::Frame(FrameNode {
                        id: *id,
                        name: node_name,
                        x: *x,
                        y: *y,
                        width: *width,
                        height: *height,
                        rotation_deg: normalize_angle_deg(*rotation_deg),
                        fill: *fill,
                        clip_content: *clip_content,
                        visible: true,
                        locked: false,
                        children: Vec::new(),
                    }),
                );
                inverse.push(InverseAction::DeleteCreated {
                    parent_id: *parent_id,
                    node_id: *id,
                });
                if !deferred_refits.contains(parent_id) {
                    deferred_refits.push(*parent_id);
                }
                created_nodes.push(*id);
            }
            EditorCommand::CreateGroup {
                id,
                parent_id,
                name,
                child_ids,
            } => {
                if next.nodes.contains_key(id) {
                    return Err(CoreError::DuplicateNodeId(*id));
                }
                if child_ids.is_empty() {
                    return Err(CoreError::InvalidGeometry {
                        node_id: *id,
                        reason: "group requires at least one child node".to_string(),
                    });
                }
                ensure_container_unlocked(&next, *parent_id)?;
                let parent_before = next
                    .nodes
                    .get(parent_id)
                    .cloned()
                    .ok_or(CoreError::NodeNotFound(*parent_id))?;
                let parent_children = parent_before
                    .children()
                    .ok_or(CoreError::NotAContainer(*parent_id))?
                    .to_vec();

                let mut unique_children = HashSet::new();
                for &cid in child_ids {
                    if !unique_children.insert(cid) {
                        return Err(CoreError::InvalidGeometry {
                            node_id: cid,
                            reason: "duplicate child node in group".to_string(),
                        });
                    }
                    if !parent_children.contains(&cid) {
                        return Err(CoreError::NodeNotFound(cid));
                    }
                    if next.is_effectively_locked(cid) {
                        return Err(CoreError::NodeLocked(cid));
                    }
                }

                // Preserve relative layer order bottom-to-top and insert group at top-most child index.
                let ordered: Vec<NodeId> = parent_children
                    .iter()
                    .copied()
                    .filter(|cid| unique_children.contains(cid))
                    .collect();
                let top_idx = parent_children
                    .iter()
                    .rposition(|cid| unique_children.contains(cid))
                    .ok_or(CoreError::NodeNotFound(ordered[0]))?;
                let removed_before_top = ordered.len() - 1;
                let insert_idx = top_idx.saturating_sub(removed_before_top);

                // Grouping pushes each child one level deeper: bound the
                // resulting depth against the candidate before mutating.
                ensure_node_capacity(&next, 1)?;
                let parent_depth = hierarchy_depth_of(&next, *parent_id)?;
                for &cid in &ordered {
                    let height = subtree_height(&next, cid)?;
                    let deepest = parent_depth
                        .checked_add(1)
                        .and_then(|d| d.checked_add(1))
                        .and_then(|d| d.checked_add(height));
                    match deepest {
                        Some(d) if d <= MAX_HIERARCHY_DEPTH => {}
                        _ => return Err(depth_limit_error(*id)),
                    }
                }

                let mut bounds: Option<Rect> = None;
                for &cid in &ordered {
                    let child = next.nodes.get(&cid).ok_or(CoreError::NodeNotFound(cid))?;
                    let (w, h) = child.size();
                    let child_aabb = transformed_aabb(child.local_affine(), w, h);
                    bounds = Some(match bounds {
                        Some(acc) => acc.union(child_aabb),
                        None => child_aabb,
                    });
                }
                let bounds = bounds.ok_or(CoreError::EmptyTransaction)?;
                let gx = bounds.x0;
                let gy = bounds.y0;
                let gw = bounds.width().max(MIN_RECT_SIZE);
                let gh = bounds.height().max(MIN_RECT_SIZE);
                // Derived group frame must stay within the supported
                // magnitude envelope: positions within the authored bound,
                // spans within what two bounded positions plus a bounded
                // size can produce (with rotation-diagonal headroom).
                if gx.abs() > MAX_GEOMETRY_MAGNITUDE
                    || gy.abs() > MAX_GEOMETRY_MAGNITUDE
                    || gw > 4.0 * MAX_GEOMETRY_MAGNITUDE
                    || gh > 4.0 * MAX_GEOMETRY_MAGNITUDE
                {
                    return Err(CoreError::InvalidGeometry {
                        node_id: *id,
                        reason: "group bounds exceed the supported geometry magnitude".to_string(),
                    });
                }

                let group_name = match name {
                    Some(n) if !n.trim().is_empty() => n.trim().to_string(),
                    _ => next.next_group_name(),
                };

                // Record parent snapshot and shift each child into group-local space.
                inverse.push(InverseAction::ReplaceNode {
                    node: parent_before,
                });
                for &cid in &ordered {
                    let prev_child = next
                        .nodes
                        .get(&cid)
                        .cloned()
                        .ok_or(CoreError::NodeNotFound(cid))?;
                    inverse.push(InverseAction::ReplaceNode { node: prev_child });
                    if let Some(child_mut) = next.nodes.get_mut(&cid) {
                        translate_node_local_origin(child_mut, -gx, -gy);
                    }
                    if !modified_nodes.contains(&cid) {
                        modified_nodes.push(cid);
                    }
                }

                if let Some(parent_mut) = next.nodes.get_mut(parent_id).and_then(Node::children_mut)
                {
                    parent_mut.retain(|cid| !unique_children.contains(cid));
                    let at = insert_idx.min(parent_mut.len());
                    parent_mut.insert(at, *id);
                }

                next.nodes.insert(
                    *id,
                    Node::Group(GroupNode {
                        id: *id,
                        name: group_name,
                        x: gx,
                        y: gy,
                        width: gw,
                        height: gh,
                        rotation_deg: 0.0,
                        visible: true,
                        locked: false,
                        children: ordered,
                    }),
                );
                inverse.push(InverseAction::DeleteCreated {
                    parent_id: *parent_id,
                    node_id: *id,
                });
                if !deferred_refits.contains(parent_id) {
                    deferred_refits.push(*parent_id);
                }
                created_nodes.push(*id);
            }
            EditorCommand::Ungroup { group_id } => {
                if next.is_effectively_locked(*group_id) {
                    return Err(CoreError::NodeLocked(*group_id));
                }
                let group = match next.nodes.get(group_id).cloned() {
                    Some(Node::Group(g)) => g,
                    Some(_) => return Err(CoreError::NotAContainer(*group_id)),
                    None => return Err(CoreError::NodeNotFound(*group_id)),
                };
                let parent_id = next
                    .parent_of(*group_id)
                    .ok_or(CoreError::NodeNotFound(*group_id))?;
                let parent_before = next
                    .nodes
                    .get(&parent_id)
                    .cloned()
                    .ok_or(CoreError::NodeNotFound(parent_id))?;

                let group_local = group.local_affine();
                let mut child_snapshots = Vec::with_capacity(group.children.len());
                for &cid in &group.children {
                    let child = next
                        .nodes
                        .get(&cid)
                        .cloned()
                        .ok_or(CoreError::NodeNotFound(cid))?;
                    child_snapshots.push(child);
                }

                // Update children into group's parent coordinates.
                for child_prev in child_snapshots {
                    let cid = child_prev.id();
                    let (w, h) = child_prev.size();
                    let new_local = group_local * child_prev.local_affine();
                    let (nx, ny, nrot) = recover_local_pose(new_local, w, h);
                    inverse.push(InverseAction::ReplaceNode { node: child_prev });
                    if let Some(child_mut) = next.nodes.get_mut(&cid) {
                        set_node_local_pose(child_mut, nx, ny, w, h, nrot);
                    }
                    if !modified_nodes.contains(&cid) {
                        modified_nodes.push(cid);
                    }
                }

                // Replace group_id with its children in exact original order at group_id's index.
                inverse.push(InverseAction::ReplaceNode {
                    node: parent_before,
                });
                if let Some(parent_children) =
                    next.nodes.get_mut(&parent_id).and_then(Node::children_mut)
                {
                    let idx = parent_children
                        .iter()
                        .position(|id| id == group_id)
                        .ok_or(CoreError::NodeNotFound(*group_id))?;
                    parent_children.remove(idx);
                    for (offset, &cid) in group.children.iter().enumerate() {
                        parent_children.insert(idx + offset, cid);
                    }
                }
                next.nodes.remove(group_id);
                inverse.push(InverseAction::RestoreNodeEntry {
                    node: Node::Group(group),
                });
                if !deferred_refits.contains(&parent_id) {
                    deferred_refits.push(parent_id);
                }
                deleted_nodes.push(*group_id);
            }
            EditorCommand::ReparentNodes {
                node_ids,
                new_parent_id,
                index,
            } => {
                ensure_container_unlocked(&next, *new_parent_id)?;
                let roots = dedup_selected_roots(&next, node_ids);
                if roots.is_empty() {
                    continue;
                }
                for &id in &roots {
                    if next.pages.contains(&id) {
                        return Err(CoreError::CannotDeletePage(id));
                    }
                    if next.is_effectively_locked(id) {
                        return Err(CoreError::NodeLocked(id));
                    }
                    if id == *new_parent_id || next.is_descendant_of(id, *new_parent_id) {
                        return Err(CoreError::CyclicReparent {
                            node_id: id,
                            parent_id: *new_parent_id,
                        });
                    }
                }

                // Bound resulting depth for every moved subtree before any
                // pose or topology mutation takes place.
                let dest_depth = hierarchy_depth_of(&next, *new_parent_id)?;
                for &id in &roots {
                    let height = subtree_height(&next, id)?;
                    let deepest = dest_depth
                        .checked_add(1)
                        .and_then(|d| d.checked_add(height));
                    match deepest {
                        Some(d) if d <= MAX_HIERARCHY_DEPTH => {}
                        _ => return Err(depth_limit_error(id)),
                    }
                }

                let inv_new_parent_world = next.world_transform(*new_parent_id)?.inverse();
                let mut world_poses = Vec::with_capacity(roots.len());
                let mut old_parents = Vec::new();
                for &id in &roots {
                    let w = next.world_transform(id)?;
                    let old_p = next.parent_of(id).ok_or(CoreError::NodeNotFound(id))?;
                    if !old_parents.contains(&old_p) {
                        old_parents.push(old_p);
                    }
                    world_poses.push((id, w));
                }

                let mut snapped_parents = HashSet::new();
                for &old_p in &old_parents {
                    if snapped_parents.insert(old_p) {
                        let prev_p = next
                            .nodes
                            .get(&old_p)
                            .cloned()
                            .ok_or(CoreError::NodeNotFound(old_p))?;
                        inverse.push(InverseAction::ReplaceNode { node: prev_p });
                    }
                }
                if snapped_parents.insert(*new_parent_id) {
                    let prev_new_p = next
                        .nodes
                        .get(new_parent_id)
                        .cloned()
                        .ok_or(CoreError::NodeNotFound(*new_parent_id))?;
                    inverse.push(InverseAction::ReplaceNode { node: prev_new_p });
                }

                for (id, old_world) in &world_poses {
                    let old_p = next.parent_of(*id).ok_or(CoreError::NodeNotFound(*id))?;
                    if let Some(children) = next.nodes.get_mut(&old_p).and_then(Node::children_mut)
                    {
                        children.retain(|cid| cid != id);
                    }
                    let prev_child = next
                        .nodes
                        .get(id)
                        .cloned()
                        .ok_or(CoreError::NodeNotFound(*id))?;
                    let (w, h) = prev_child.size();
                    inverse.push(InverseAction::ReplaceNode { node: prev_child });
                    let (nx, ny, nrot) =
                        recover_local_pose(inv_new_parent_world * *old_world, w, h);
                    if let Some(child_mut) = next.nodes.get_mut(id) {
                        set_node_local_pose(child_mut, nx, ny, w, h, nrot);
                    }
                    if !modified_nodes.contains(id) {
                        modified_nodes.push(*id);
                    }
                }

                if let Some(new_children) = next
                    .nodes
                    .get_mut(new_parent_id)
                    .and_then(Node::children_mut)
                {
                    let base_idx = index.unwrap_or(new_children.len()).min(new_children.len());
                    for (offset, &(id, _)) in world_poses.iter().enumerate() {
                        new_children.insert(base_idx + offset, id);
                    }
                }

                for old_p in old_parents {
                    if old_p != *new_parent_id && !deferred_refits.contains(&old_p) {
                        deferred_refits.push(old_p);
                    }
                }
                if !deferred_refits.contains(new_parent_id) {
                    deferred_refits.push(*new_parent_id);
                }
            }
            EditorCommand::MoveNodes { node_ids, dx, dy } => {
                if !dx.is_finite() || !dy.is_finite() {
                    return Err(CoreError::InvalidGeometry {
                        node_id: node_ids
                            .first()
                            .copied()
                            .or_else(|| doc.pages.first().copied())
                            .unwrap_or_default(),
                        reason: "translation delta must be finite".to_string(),
                    });
                }
                let roots = dedup_selected_roots(&next, node_ids);
                let mut parents_to_refit = Vec::new();
                for node_id in roots {
                    if !next.nodes.contains_key(&node_id) {
                        return Err(CoreError::NodeNotFound(node_id));
                    }
                    if matches!(next.nodes.get(&node_id), Some(Node::Page(_))) {
                        return Err(CoreError::NotARectangle(node_id));
                    }
                    if next.is_effectively_locked(node_id) {
                        continue;
                    }
                    if let Some(pid) = next.parent_of(node_id)
                        && !parents_to_refit.contains(&pid)
                    {
                        parents_to_refit.push(pid);
                    }
                    let prev = next
                        .nodes
                        .get(&node_id)
                        .cloned()
                        .ok_or(CoreError::NodeNotFound(node_id))?;
                    match next.nodes.get_mut(&node_id) {
                        Some(Node::Rect(rect)) => {
                            let nx = rect.x + *dx;
                            let ny = rect.y + *dy;
                            validate_rect_geometry(
                                node_id,
                                nx,
                                ny,
                                rect.width,
                                rect.height,
                                rect.rotation_deg,
                            )?;
                            rect.x = nx;
                            rect.y = ny;
                        }
                        Some(Node::Frame(frame)) => {
                            let nx = frame.x + *dx;
                            let ny = frame.y + *dy;
                            validate_rect_geometry(
                                node_id,
                                nx,
                                ny,
                                frame.width,
                                frame.height,
                                frame.rotation_deg,
                            )?;
                            frame.x = nx;
                            frame.y = ny;
                        }
                        Some(Node::Group(group)) => {
                            let nx = group.x + *dx;
                            let ny = group.y + *dy;
                            validate_rect_geometry(
                                node_id,
                                nx,
                                ny,
                                group.width,
                                group.height,
                                group.rotation_deg,
                            )?;
                            group.x = nx;
                            group.y = ny;
                        }
                        Some(Node::Page(_)) => return Err(CoreError::NotARectangle(node_id)),
                        None => return Err(CoreError::NodeNotFound(node_id)),
                    }
                    inverse.push(InverseAction::ReplaceNode { node: prev });
                    if !modified_nodes.contains(&node_id) {
                        modified_nodes.push(node_id);
                    }
                }
                for pid in parents_to_refit {
                    if !deferred_refits.contains(&pid) {
                        deferred_refits.push(pid);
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
                validate_rect_geometry(*node_id, *x, *y, *width, *height, 0.0)?;
                let prev = next
                    .nodes
                    .get(node_id)
                    .cloned()
                    .ok_or(CoreError::NodeNotFound(*node_id))?;
                if next.is_effectively_locked(*node_id) {
                    return Err(CoreError::NodeLocked(*node_id));
                }
                match next.nodes.get_mut(node_id) {
                    Some(Node::Rect(rect)) => {
                        rect.x = *x;
                        rect.y = *y;
                        rect.width = *width;
                        rect.height = *height;
                    }
                    Some(Node::Frame(frame)) => {
                        frame.x = *x;
                        frame.y = *y;
                        frame.width = *width;
                        frame.height = *height;
                    }
                    Some(Node::Page(_) | Node::Group(_)) => {
                        return Err(CoreError::NotARectangle(*node_id));
                    }
                    None => return Err(CoreError::NodeNotFound(*node_id)),
                }
                inverse.push(InverseAction::ReplaceNode { node: prev });
                if let Some(pid) = next.parent_of(*node_id)
                    && !deferred_refits.contains(&pid)
                {
                    deferred_refits.push(pid);
                }
                if !modified_nodes.contains(node_id) {
                    modified_nodes.push(*node_id);
                }
            }
            EditorCommand::SetNodeTransform {
                node_id,
                x,
                y,
                width,
                height,
                rotation_deg,
            } => {
                validate_rect_geometry(*node_id, *x, *y, *width, *height, *rotation_deg)?;
                let prev = next
                    .nodes
                    .get(node_id)
                    .cloned()
                    .ok_or(CoreError::NodeNotFound(*node_id))?;
                if matches!(prev, Node::Page(_)) {
                    return Err(CoreError::NotARectangle(*node_id));
                }
                if next.is_effectively_locked(*node_id) {
                    return Err(CoreError::NodeLocked(*node_id));
                }
                let rot = normalize_angle_deg(*rotation_deg);
                if let Some(node_mut) = next.nodes.get_mut(node_id) {
                    set_node_local_pose(node_mut, *x, *y, *width, *height, rot);
                }
                inverse.push(InverseAction::ReplaceNode { node: prev });
                if let Some(pid) = next.parent_of(*node_id)
                    && !deferred_refits.contains(&pid)
                {
                    deferred_refits.push(pid);
                }
                if !modified_nodes.contains(node_id) {
                    modified_nodes.push(*node_id);
                }
            }
            EditorCommand::SetFill { node_ids, fill } => {
                let mut first_locked: Option<NodeId> = None;
                for &node_id in node_ids {
                    let prev = next
                        .nodes
                        .get(&node_id)
                        .cloned()
                        .ok_or(CoreError::NodeNotFound(node_id))?;
                    if !matches!(prev, Node::Page(_)) && next.is_effectively_locked(node_id) {
                        first_locked.get_or_insert(node_id);
                        continue;
                    }
                    match next.nodes.get_mut(&node_id) {
                        Some(Node::Rect(rect)) => {
                            rect.fill = *fill;
                        }
                        Some(Node::Frame(frame)) => {
                            frame.fill = Some(*fill);
                        }
                        Some(Node::Page(page)) => {
                            page.background = *fill;
                        }
                        Some(Node::Group(_)) => {}
                        None => return Err(CoreError::NodeNotFound(node_id)),
                    }
                    inverse.push(InverseAction::ReplaceNode { node: prev });
                    if !modified_nodes.contains(&node_id) {
                        modified_nodes.push(node_id);
                    }
                }
                if modified_nodes.is_empty()
                    && let Some(locked_id) = first_locked
                {
                    return Err(CoreError::NodeLocked(locked_id));
                }
            }
            EditorCommand::ClearFill { node_ids } => {
                let mut first_locked: Option<NodeId> = None;
                for &node_id in node_ids {
                    let prev = next
                        .nodes
                        .get(&node_id)
                        .cloned()
                        .ok_or(CoreError::NodeNotFound(node_id))?;
                    if next.is_effectively_locked(node_id) {
                        first_locked.get_or_insert(node_id);
                        continue;
                    }
                    if let Some(Node::Frame(frame)) = next.nodes.get_mut(&node_id)
                        && frame.fill.is_some()
                    {
                        frame.fill = None;
                        inverse.push(InverseAction::ReplaceNode { node: prev });
                        if !modified_nodes.contains(&node_id) {
                            modified_nodes.push(node_id);
                        }
                    }
                }
                if modified_nodes.is_empty()
                    && let Some(locked_id) = first_locked
                {
                    return Err(CoreError::NodeLocked(locked_id));
                }
            }
            EditorCommand::ResizePage {
                page_id,
                width,
                height,
            } => {
                validate_rect_geometry(*page_id, 0.0, 0.0, *width, *height, 0.0)?;
                let prev = match next.nodes.get(page_id).cloned() {
                    Some(Node::Page(p)) => p,
                    Some(_) => return Err(CoreError::NotAPage(*page_id)),
                    None => return Err(CoreError::NodeNotFound(*page_id)),
                };
                if prev.surface == PageSurface::Infinite {
                    return Err(CoreError::InvalidDocument(
                        "cannot resize an infinite page".to_string(),
                    ));
                }
                if let Some(Node::Page(page_mut)) = next.nodes.get_mut(page_id) {
                    page_mut.width = *width;
                    page_mut.height = *height;
                }
                inverse.push(InverseAction::ReplaceNode {
                    node: Node::Page(prev),
                });
                if !modified_nodes.contains(page_id) {
                    modified_nodes.push(*page_id);
                }
            }
            EditorCommand::SetVisibility { node_id, visible } => {
                let prev = next
                    .nodes
                    .get(node_id)
                    .cloned()
                    .ok_or(CoreError::NodeNotFound(*node_id))?;
                match next.nodes.get_mut(node_id) {
                    Some(Node::Rect(rect)) => rect.visible = *visible,
                    Some(Node::Frame(frame)) => frame.visible = *visible,
                    Some(Node::Group(group)) => group.visible = *visible,
                    Some(Node::Page(_)) => return Err(CoreError::NotARectangle(*node_id)),
                    None => return Err(CoreError::NodeNotFound(*node_id)),
                }
                inverse.push(InverseAction::ReplaceNode { node: prev });
                if !modified_nodes.contains(node_id) {
                    modified_nodes.push(*node_id);
                }
            }
            EditorCommand::SetLocked { node_id, locked } => {
                let prev = next
                    .nodes
                    .get(node_id)
                    .cloned()
                    .ok_or(CoreError::NodeNotFound(*node_id))?;
                match next.nodes.get_mut(node_id) {
                    Some(Node::Rect(rect)) => rect.locked = *locked,
                    Some(Node::Frame(frame)) => frame.locked = *locked,
                    Some(Node::Group(group)) => group.locked = *locked,
                    Some(Node::Page(_)) => return Err(CoreError::NotARectangle(*node_id)),
                    None => return Err(CoreError::NodeNotFound(*node_id)),
                }
                inverse.push(InverseAction::ReplaceNode { node: prev });
                if !modified_nodes.contains(node_id) {
                    modified_nodes.push(*node_id);
                }
            }
            EditorCommand::SetFrameClip {
                node_id,
                clip_content,
            } => {
                let prev = next
                    .nodes
                    .get(node_id)
                    .cloned()
                    .ok_or(CoreError::NodeNotFound(*node_id))?;
                if next.is_effectively_locked(*node_id) {
                    return Err(CoreError::NodeLocked(*node_id));
                }
                match next.nodes.get_mut(node_id) {
                    Some(Node::Frame(frame)) => frame.clip_content = *clip_content,
                    Some(_) => return Err(CoreError::NotAContainer(*node_id)),
                    None => return Err(CoreError::NodeNotFound(*node_id)),
                }
                inverse.push(InverseAction::ReplaceNode { node: prev });
                if !modified_nodes.contains(node_id) {
                    modified_nodes.push(*node_id);
                }
            }
            EditorCommand::CreatePage {
                id,
                name,
                width,
                height,
                background,
                surface,
            } => {
                match surface {
                    PageSurface::LegacyBounded => {
                        validate_rect_geometry(*id, 0.0, 0.0, *width, *height, 0.0)?;
                    }
                    PageSurface::Infinite => {
                        if *width != 0.0 || *height != 0.0 {
                            return Err(CoreError::InvalidDocument(
                                "infinite pages must have zero dimensions".to_string(),
                            ));
                        }
                    }
                }
                if next.nodes.contains_key(id) {
                    return Err(CoreError::DuplicateNodeId(*id));
                }
                ensure_node_capacity(&next, 1)?;
                let page_name = match name {
                    Some(n) if !n.trim().is_empty() => n.trim().to_string(),
                    _ => next.next_page_name(),
                };
                next.pages.push(*id);
                next.nodes.insert(
                    *id,
                    Node::Page(PageNode {
                        id: *id,
                        name: page_name,
                        width: *width,
                        height: *height,
                        background: *background,
                        surface: *surface,
                        children: Vec::new(),
                        guides: Vec::new(),
                    }),
                );
                inverse.push(InverseAction::DeletePage { page_id: *id });
                created_nodes.push(*id);
            }
            EditorCommand::DeletePage { page_id } => {
                if next.pages.len() <= 1 {
                    return Err(CoreError::CannotDeleteLastPage);
                }
                let index = next
                    .pages
                    .iter()
                    .position(|id| id == page_id)
                    .ok_or(CoreError::NodeNotFound(*page_id))?;
                let page = match next.nodes.get(page_id).cloned() {
                    Some(Node::Page(p)) => p,
                    Some(_) => return Err(CoreError::NotAPage(*page_id)),
                    None => return Err(CoreError::NodeNotFound(*page_id)),
                };
                for &cid in &page.children.clone() {
                    delete_subtree_entries(&mut next, cid, &mut inverse, &mut deleted_nodes);
                }
                next.pages.remove(index);
                next.nodes.remove(page_id);
                inverse.push(InverseAction::RestorePage { index, page });
                deleted_nodes.push(*page_id);
            }
            EditorCommand::DuplicatePage {
                source_page_id,
                node_replacements,
                guide_replacements,
            } => {
                let source = match next.nodes.get(source_page_id).cloned() {
                    Some(Node::Page(p)) => p,
                    Some(_) => return Err(CoreError::NotAPage(*source_page_id)),
                    None => return Err(CoreError::NodeNotFound(*source_page_id)),
                };
                let source_index = next
                    .pages
                    .iter()
                    .position(|id| id == source_page_id)
                    .ok_or(CoreError::NodeNotFound(*source_page_id))?;
                // Iterative preorder walk of the source subtree.
                let mut subtree_ids: Vec<NodeId> = Vec::new();
                let mut walk_stack: Vec<NodeId> = vec![*source_page_id];
                while let Some(id) = walk_stack.pop() {
                    subtree_ids.push(id);
                    let children: Vec<NodeId> = match next.nodes.get(&id) {
                        Some(Node::Page(p)) => p.children.clone(),
                        Some(Node::Frame(f)) => f.children.clone(),
                        Some(Node::Group(g)) => g.children.clone(),
                        _ => Vec::new(),
                    };
                    walk_stack.extend(children.iter().rev().copied());
                }
                if node_replacements.len() != subtree_ids.len() {
                    return Err(CoreError::InvalidDocument(
                        "duplicate page: replacement map does not cover the source subtree"
                            .to_string(),
                    ));
                }
                let mut remap: std::collections::HashMap<NodeId, NodeId> =
                    std::collections::HashMap::new();
                let mut seen_new: std::collections::HashSet<NodeId> =
                    std::collections::HashSet::new();
                for (old, new) in node_replacements {
                    if !subtree_ids.contains(old)
                        || remap.contains_key(old)
                        || !seen_new.insert(*new)
                    {
                        return Err(CoreError::InvalidDocument(
                            "duplicate page: replacement map is not a bijection over the source subtree"
                                .to_string(),
                        ));
                    }
                    if next.nodes.contains_key(new) {
                        return Err(CoreError::DuplicateNodeId(*new));
                    }
                    remap.insert(*old, *new);
                }
                if guide_replacements.len() != source.guides.len() {
                    return Err(CoreError::InvalidDocument(
                        "duplicate page: guide replacement map does not cover the source guides"
                            .to_string(),
                    ));
                }
                let mut existing_guide_ids: std::collections::HashSet<NodeId> =
                    std::collections::HashSet::new();
                for page_id in &next.pages {
                    if let Some(Node::Page(p)) = next.nodes.get(page_id) {
                        existing_guide_ids.extend(p.guides.iter().map(|g| g.id));
                    }
                }
                let total_guides: usize = next
                    .pages
                    .iter()
                    .filter_map(|id| match next.nodes.get(id) {
                        Some(Node::Page(p)) => Some(p.guides.len()),
                        _ => None,
                    })
                    .sum();
                if total_guides + source.guides.len() > MAX_DOCUMENT_GUIDES {
                    return Err(CoreError::InvalidDocument(format!(
                        "document exceeds the maximum of {MAX_DOCUMENT_GUIDES} guides"
                    )));
                }
                let mut guide_remap: std::collections::HashMap<NodeId, NodeId> =
                    std::collections::HashMap::new();
                for (old, new) in guide_replacements {
                    if !source.guides.iter().any(|g| g.id == *old)
                        || guide_remap.contains_key(old)
                        || existing_guide_ids.contains(new)
                        || !seen_new.insert(*new)
                    {
                        return Err(CoreError::InvalidDocument(
                            "duplicate page: guide replacement map is not a bijection over the source guides"
                                .to_string(),
                        ));
                    }
                    guide_remap.insert(*old, *new);
                }
                ensure_node_capacity(&next, node_replacements.len())?;
                for old_id in &subtree_ids {
                    let new_id = remap[old_id];
                    let mut node = next
                        .nodes
                        .get(old_id)
                        .cloned()
                        .ok_or(CoreError::NodeNotFound(*old_id))?;
                    match &mut node {
                        Node::Page(p) => {
                            p.id = new_id;
                            for child in &mut p.children {
                                *child = remap[child];
                            }
                            for guide in &mut p.guides {
                                guide.id = guide_remap[&guide.id];
                            }
                        }
                        Node::Frame(f) => {
                            f.id = new_id;
                            for child in &mut f.children {
                                *child = remap[child];
                            }
                        }
                        Node::Group(g) => {
                            g.id = new_id;
                            for child in &mut g.children {
                                *child = remap[child];
                            }
                        }
                        Node::Rect(r) => {
                            r.id = new_id;
                        }
                    }
                    next.nodes.insert(new_id, node);
                    created_nodes.push(new_id);
                }
                let new_page_id = remap[source_page_id];
                next.pages.insert(source_index + 1, new_page_id);
                inverse.push(InverseAction::DeletePageSubtree {
                    page_id: new_page_id,
                });
            }
            EditorCommand::SetDocumentTitle { title } => {
                let trimmed = title.trim();
                if trimmed.is_empty() {
                    return Err(CoreError::InvalidDocument(
                        "document title must not be empty".to_string(),
                    ));
                }
                if trimmed.chars().count() > 1024 {
                    return Err(CoreError::InvalidDocument(
                        "document title exceeds 1024 characters".to_string(),
                    ));
                }
                if next.title != trimmed {
                    inverse.push(InverseAction::SetDocumentTitle {
                        title: next.title.clone(),
                    });
                    next.title = trimmed.to_string();
                }
            }
            EditorCommand::ReorderPage { page_id, new_index } => {
                let Some(cur_idx) = next.pages.iter().position(|id| id == page_id) else {
                    return match next.nodes.get(page_id) {
                        Some(_) => Err(CoreError::NotAPage(*page_id)),
                        None => Err(CoreError::NodeNotFound(*page_id)),
                    };
                };
                let prev_pages = next.pages.clone();
                let id = next.pages.remove(cur_idx);
                let target_idx = (*new_index).min(next.pages.len());
                next.pages.insert(target_idx, id);
                inverse.push(InverseAction::RestorePageOrder { pages: prev_pages });
                if !modified_nodes.contains(page_id) {
                    modified_nodes.push(*page_id);
                }
            }
            EditorCommand::DeleteNodes { node_ids } => {
                let roots = dedup_selected_roots(&next, node_ids);
                let mut parents_to_refit = Vec::new();
                for node_id in roots {
                    if next.pages.contains(&node_id) {
                        return Err(CoreError::CannotDeletePage(node_id));
                    }
                    if !next.nodes.contains_key(&node_id) {
                        return Err(CoreError::NodeNotFound(node_id));
                    }
                    if next.is_effectively_locked(node_id) {
                        continue;
                    }
                    let parent_id = next
                        .parent_of(node_id)
                        .ok_or(CoreError::NodeNotFound(node_id))?;
                    let parent_before = next
                        .nodes
                        .get(&parent_id)
                        .cloned()
                        .ok_or(CoreError::NodeNotFound(parent_id))?;
                    inverse.push(InverseAction::ReplaceNode {
                        node: parent_before,
                    });
                    if let Some(children) =
                        next.nodes.get_mut(&parent_id).and_then(Node::children_mut)
                    {
                        children.retain(|&id| id != node_id);
                    }
                    delete_subtree_entries(&mut next, node_id, &mut inverse, &mut deleted_nodes);
                    if !parents_to_refit.contains(&parent_id) {
                        parents_to_refit.push(parent_id);
                    }
                }
                for pid in parents_to_refit {
                    if !deferred_refits.contains(&pid) {
                        deferred_refits.push(pid);
                    }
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
                if !matches!(prev, Node::Page(_)) && next.is_effectively_locked(*node_id) {
                    return Err(CoreError::NodeLocked(*node_id));
                }
                match next.nodes.get_mut(node_id) {
                    Some(Node::Page(page)) => page.name = trimmed.to_string(),
                    Some(Node::Frame(frame)) => frame.name = trimmed.to_string(),
                    Some(Node::Group(group)) => group.name = trimmed.to_string(),
                    Some(Node::Rect(rect)) => rect.name = trimmed.to_string(),
                    None => return Err(CoreError::NodeNotFound(*node_id)),
                }
                inverse.push(InverseAction::ReplaceNode { node: prev });
                if !modified_nodes.contains(node_id) {
                    modified_nodes.push(*node_id);
                }
            }
            EditorCommand::CreateGuide {
                id,
                page_id,
                axis,
                position,
            } => {
                if !position.is_finite() {
                    return Err(CoreError::InvalidGeometry {
                        node_id: *page_id,
                        reason: "guide position must be finite".to_string(),
                    });
                }
                let prev = match next.nodes.get(page_id).cloned() {
                    Some(Node::Page(p)) => p,
                    Some(_) => return Err(CoreError::NotAPage(*page_id)),
                    None => return Err(CoreError::NodeNotFound(*page_id)),
                };
                if prev.guides.iter().any(|g| g.id == *id) {
                    return Err(CoreError::DuplicateNodeId(*id));
                }
                if let Some(Node::Page(page_mut)) = next.nodes.get_mut(page_id) {
                    page_mut.guides.push(Guide {
                        id: *id,
                        axis: *axis,
                        position: *position,
                    });
                }
                inverse.push(InverseAction::ReplaceNode {
                    node: Node::Page(prev),
                });
                created_nodes.push(*id);
            }
            EditorCommand::MoveGuide {
                page_id,
                guide_id,
                position,
            } => {
                if !position.is_finite() {
                    return Err(CoreError::InvalidGeometry {
                        node_id: *page_id,
                        reason: "guide position must be finite".to_string(),
                    });
                }
                let prev = match next.nodes.get(page_id).cloned() {
                    Some(Node::Page(p)) => p,
                    Some(_) => return Err(CoreError::NotAPage(*page_id)),
                    None => return Err(CoreError::NodeNotFound(*page_id)),
                };
                if !prev.guides.iter().any(|g| g.id == *guide_id) {
                    return Err(CoreError::NodeNotFound(*guide_id));
                }
                if let Some(Node::Page(page_mut)) = next.nodes.get_mut(page_id)
                    && let Some(guide) = page_mut.guides.iter_mut().find(|g| g.id == *guide_id)
                {
                    guide.position = *position;
                }
                inverse.push(InverseAction::ReplaceNode {
                    node: Node::Page(prev),
                });
                if !modified_nodes.contains(guide_id) {
                    modified_nodes.push(*guide_id);
                }
            }
            EditorCommand::DeleteGuide { page_id, guide_id } => {
                let prev = match next.nodes.get(page_id).cloned() {
                    Some(Node::Page(p)) => p,
                    Some(_) => return Err(CoreError::NotAPage(*page_id)),
                    None => return Err(CoreError::NodeNotFound(*page_id)),
                };
                if !prev.guides.iter().any(|g| g.id == *guide_id) {
                    return Err(CoreError::NodeNotFound(*guide_id));
                }
                if let Some(Node::Page(page_mut)) = next.nodes.get_mut(page_id) {
                    page_mut.guides.retain(|g| g.id != *guide_id);
                }
                inverse.push(InverseAction::ReplaceNode {
                    node: Node::Page(prev),
                });
                deleted_nodes.push(*guide_id);
            }
            EditorCommand::InsertSubtree {
                parent_id,
                index,
                root_id,
                nodes,
            } => {
                ensure_container_unlocked(&next, *parent_id)?;
                if nodes.is_empty() {
                    return Err(CoreError::EmptyTransaction);
                }
                let mut map = HashSet::new();
                for n in nodes {
                    if matches!(n, Node::Page(_)) {
                        return Err(CoreError::CannotDeletePage(n.id()));
                    }
                    if !map.insert(n.id()) {
                        return Err(CoreError::DuplicateNodeId(n.id()));
                    }
                    if next.nodes.contains_key(&n.id()) {
                        return Err(CoreError::DuplicateNodeId(n.id()));
                    }
                    if let Some(pose) = match n {
                        Node::Rect(r) => Some((r.x, r.y, r.width, r.height, r.rotation_deg)),
                        Node::Frame(f) => Some((f.x, f.y, f.width, f.height, f.rotation_deg)),
                        Node::Group(g) => Some((g.x, g.y, g.width, g.height, g.rotation_deg)),
                        Node::Page(_) => None,
                    } {
                        validate_rect_geometry(n.id(), pose.0, pose.1, pose.2, pose.3, pose.4)?;
                    }
                }
                if !map.contains(root_id) {
                    return Err(CoreError::NodeNotFound(*root_id));
                }
                // Validate subtree connectivity & ensure zero dangling or cyclic child IDs.
                let node_lookup: std::collections::HashMap<NodeId, &Node> =
                    nodes.iter().map(|n| (n.id(), n)).collect();
                ensure_node_capacity(&next, nodes.len())?;
                let destination_depth = hierarchy_depth_of(&next, *parent_id)?;
                let mut reachable = HashSet::new();
                let mut stack = vec![(*root_id, 0usize)];
                while let Some((cur, rel_depth)) = stack.pop() {
                    if !reachable.insert(cur) {
                        return Err(CoreError::CyclicReparent {
                            node_id: cur,
                            parent_id: *root_id,
                        });
                    }
                    let absolute_depth = destination_depth
                        .checked_add(1)
                        .and_then(|d| d.checked_add(rel_depth));
                    match absolute_depth {
                        Some(d) if d <= MAX_HIERARCHY_DEPTH => {}
                        _ => return Err(depth_limit_error(*root_id)),
                    }
                    let node = node_lookup.get(&cur).ok_or(CoreError::NodeNotFound(cur))?;
                    if let Some(children) = node.children() {
                        for &cid in children {
                            if !node_lookup.contains_key(&cid) {
                                return Err(CoreError::NodeNotFound(cid));
                            }
                            let next_rel = rel_depth
                                .checked_add(1)
                                .ok_or_else(|| depth_limit_error(*root_id))?;
                            stack.push((cid, next_rel));
                        }
                    }
                }
                if reachable.len() != nodes.len() {
                    return Err(CoreError::InvalidGeometry {
                        node_id: *root_id,
                        reason: "inserted subtree contains unreachable nodes".to_string(),
                    });
                }

                let prev_parent = next
                    .nodes
                    .get(parent_id)
                    .cloned()
                    .ok_or(CoreError::NodeNotFound(*parent_id))?;
                inverse.push(InverseAction::ReplaceNode { node: prev_parent });
                for n in nodes {
                    next.nodes.insert(n.id(), n.clone());
                    inverse.push(InverseAction::RemoveInsertedNode { node_id: n.id() });
                }
                if let Some(children) = next.nodes.get_mut(parent_id).and_then(Node::children_mut) {
                    let at = index.unwrap_or(children.len()).min(children.len());
                    children.insert(at, *root_id);
                }
                if !deferred_refits.contains(parent_id) {
                    deferred_refits.push(*parent_id);
                }
                created_nodes.push(*root_id);
            }
        }
    }

    for pid in deferred_refits {
        refit_ancestor_groups(&mut next, Some(pid), &mut inverse);
    }

    // Layer-2 authoritative boundary (PR3C): the candidate must satisfy
    // every document invariant before it can commit. PR3A preflight has
    // already bounded intermediate states during execution; this final
    // pass is the commit oracle. On error the candidate is discarded
    // and the caller's document, history, and journal are untouched.
    next.validate()?;

    // No-op semantics (1.5e): a transaction that leaves the document
    // unchanged (same-value rename/fill, zero move, ...) must not advance
    // the revision or enter history/journal. `next.revision` still equals
    // the base here, so equality is exact. Callers detect the no-op via
    // `summary.resulting_revision == summary.base_revision`.
    if next == *doc {
        let summary = TransactionSummary {
            transaction_id: tx.transaction_id,
            base_revision: tx.base_revision,
            resulting_revision: tx.base_revision,
            label: tx.label.clone(),
            created_nodes: Vec::new(),
            modified_nodes: Vec::new(),
            deleted_nodes: Vec::new(),
        };
        return Ok((next, Vec::new(), summary));
    }

    next.revision = resulting_revision;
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
    let resulting_revision = doc
        .revision
        .checked_add(1)
        .ok_or(CoreError::RevisionExhausted(doc.revision))?;
    let mut next = doc.clone();
    for action in actions.iter().rev() {
        match action {
            InverseAction::DeleteCreated { parent_id, node_id } => {
                if let Some(children) = next.nodes.get_mut(parent_id).and_then(Node::children_mut) {
                    children.retain(|&id| id != *node_id);
                }
                next.nodes.remove(node_id);
            }
            InverseAction::RestoreNodeEntry { node } => {
                next.nodes.insert(node.id(), node.clone());
            }
            InverseAction::ReplaceNode { node } => {
                next.nodes.insert(node.id(), node.clone());
            }
            InverseAction::DeletePage { page_id } => {
                next.pages.retain(|&id| id != *page_id);
                next.nodes.remove(page_id);
            }
            InverseAction::RestorePage { index, page } => {
                let insert_at = (*index).min(next.pages.len());
                if !next.pages.contains(&page.id) {
                    next.pages.insert(insert_at, page.id);
                }
                next.nodes.insert(page.id, Node::Page(page.clone()));
            }
            InverseAction::RestorePageOrder { pages } => {
                next.pages = pages.clone();
            }
            InverseAction::DeletePageSubtree { page_id } => {
                let mut stack: Vec<NodeId> = vec![*page_id];
                let mut subtree_ids: Vec<NodeId> = Vec::new();
                while let Some(id) = stack.pop() {
                    subtree_ids.push(id);
                    if let Some(node) = next.nodes.get(&id) {
                        match node {
                            Node::Page(p) => stack.extend(p.children.iter().copied()),
                            Node::Frame(f) => stack.extend(f.children.iter().copied()),
                            Node::Group(g) => stack.extend(g.children.iter().copied()),
                            Node::Rect(_) => {}
                        }
                    }
                }
                for id in subtree_ids {
                    next.nodes.remove(&id);
                }
                next.pages.retain(|&id| id != *page_id);
            }
            InverseAction::SetDocumentTitle { title } => {
                next.title = title.clone();
            }
            InverseAction::RemoveInsertedNode { node_id } => {
                next.nodes.remove(node_id);
            }
        }
    }
    next.revision = resulting_revision;
    // Undo candidates cross the same authoritative boundary as forward
    // commits: a malformed inverse sequence must not replace the live
    // document with an invalid one (PR2 history atomicity preserves the
    // undo entry when this fails).
    next.validate()?;
    Ok(next)
}

fn ensure_container_unlocked(doc: &Document, container_id: NodeId) -> Result<(), CoreError> {
    match doc.nodes.get(&container_id) {
        Some(Node::Page(_) | Node::Frame(_) | Node::Group(_)) => {
            if doc.is_effectively_locked(container_id) {
                Err(CoreError::NodeLocked(container_id))
            } else {
                Ok(())
            }
        }
        Some(Node::Rect(_)) => Err(CoreError::NotAPage(container_id)),
        None => Err(CoreError::NodeNotFound(container_id)),
    }
}

fn append_child_to_container(
    doc: &mut Document,
    container_id: NodeId,
    child_id: NodeId,
) -> Result<(), CoreError> {
    match doc
        .nodes
        .get_mut(&container_id)
        .and_then(Node::children_mut)
    {
        Some(children) => {
            children.push(child_id);
            Ok(())
        }
        None => match doc.nodes.get(&container_id) {
            Some(_) => Err(CoreError::NotAPage(container_id)),
            None => Err(CoreError::NodeNotFound(container_id)),
        },
    }
}

fn delete_subtree_entries(
    doc: &mut Document,
    node_id: NodeId,
    inverse: &mut Vec<InverseAction>,
    deleted_nodes: &mut Vec<NodeId>,
) {
    // Iterative postorder, preserving the recursive version's exact
    // deleted-node and inverse-action ordering: a node is removed on
    // entry, its children are processed in order, and the node itself
    // is recorded only after all descendants.
    let mut stack: Vec<(NodeId, Option<Node>)> = vec![(node_id, None)];
    while let Some((id, state)) = stack.pop() {
        match state {
            None => {
                let Some(removed) = doc.nodes.remove(&id) else {
                    continue;
                };
                let children: Vec<NodeId> = removed
                    .children()
                    .map(|children| children.to_vec())
                    .unwrap_or_default();
                stack.push((id, Some(removed)));
                for cid in children.into_iter().rev() {
                    stack.push((cid, None));
                }
            }
            Some(removed) => {
                deleted_nodes.push(id);
                inverse.push(InverseAction::RestoreNodeEntry { node: removed });
            }
        }
    }
}

fn dedup_selected_roots(doc: &Document, node_ids: &[NodeId]) -> Vec<NodeId> {
    doc.dedup_selected_roots(node_ids)
}

fn translate_node_local_origin(node: &mut Node, dx: f64, dy: f64) {
    match node {
        Node::Rect(r) => {
            r.x += dx;
            r.y += dy;
        }
        Node::Frame(f) => {
            f.x += dx;
            f.y += dy;
        }
        Node::Group(g) => {
            g.x += dx;
            g.y += dy;
        }
        Node::Page(_) => {}
    }
}

fn set_node_local_pose(
    node: &mut Node,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    rotation_deg: f64,
) {
    match node {
        Node::Rect(r) => {
            r.x = x;
            r.y = y;
            r.width = width;
            r.height = height;
            r.rotation_deg = rotation_deg;
        }
        Node::Frame(f) => {
            f.x = x;
            f.y = y;
            f.width = width;
            f.height = height;
            f.rotation_deg = rotation_deg;
        }
        Node::Group(g) => {
            g.x = x;
            g.y = y;
            g.width = width;
            g.height = height;
            g.rotation_deg = rotation_deg;
        }
        Node::Page(_) => {}
    }
}

/// Refits ancestor `GroupNode`s from the inside out so each group tightly encloses its children
/// along the group's own axes without moving untouched siblings in world space.
fn refit_ancestor_groups(
    doc: &mut Document,
    mut current_id: Option<NodeId>,
    inverse: &mut Vec<InverseAction>,
) {
    let mut visited = HashSet::new();
    while let Some(gid) = current_id {
        if !visited.insert(gid) {
            break;
        }
        let Some(Node::Group(group)) = doc.nodes.get(&gid).cloned() else {
            break;
        };
        if group.children.is_empty() {
            current_id = doc.parent_of(gid);
            continue;
        }

        let mut union: Option<Rect> = None;
        for &cid in &group.children {
            let Some(child) = doc.nodes.get(&cid) else {
                continue;
            };
            let (cw, ch) = child.size();
            let aabb = transformed_aabb(child.local_affine(), cw, ch);
            union = Some(match union {
                Some(acc) => acc.union(aabb),
                None => aabb,
            });
        }
        let Some(bounds) = union else {
            current_id = doc.parent_of(gid);
            continue;
        };

        let new_w = bounds.width().max(MIN_RECT_SIZE);
        let new_h = bounds.height().max(MIN_RECT_SIZE);
        let g_old = group.local_affine();
        let new_c_in_old = Point::new((bounds.x0 + bounds.x1) * 0.5, (bounds.y0 + bounds.y1) * 0.5);
        let new_c_in_parent = g_old * new_c_in_old;
        let new_gx = new_c_in_parent.x - new_w * 0.5;
        let new_gy = new_c_in_parent.y - new_h * 0.5;

        let changed = (group.x - new_gx).abs() > 1e-9
            || (group.y - new_gy).abs() > 1e-9
            || (group.width - new_w).abs() > 1e-9
            || (group.height - new_h).abs() > 1e-9;
        if changed {
            let g_new = local_affine(new_gx, new_gy, new_w, new_h, group.rotation_deg);
            let rel = g_new.inverse() * g_old;

            inverse.push(InverseAction::ReplaceNode {
                node: Node::Group(group.clone()),
            });
            for &cid in &group.children {
                if let Some(prev_child) = doc.nodes.get(&cid).cloned() {
                    let (cw, ch) = prev_child.size();
                    let new_child_local = rel * prev_child.local_affine();
                    let (nx, ny, nrot) = recover_local_pose(new_child_local, cw, ch);
                    inverse.push(InverseAction::ReplaceNode { node: prev_child });
                    if let Some(child_mut) = doc.nodes.get_mut(&cid) {
                        set_node_local_pose(child_mut, nx, ny, cw, ch, nrot);
                    }
                }
            }
            if let Some(Node::Group(g_mut)) = doc.nodes.get_mut(&gid) {
                g_mut.x = new_gx;
                g_mut.y = new_gy;
                g_mut.width = new_w;
                g_mut.height = new_h;
            }
        }
        current_id = doc.parent_of(gid);
    }
}

fn validate_rect_geometry(
    node_id: NodeId,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    rotation_deg: f64,
) -> Result<(), CoreError> {
    if !x.is_finite()
        || !y.is_finite()
        || !width.is_finite()
        || !height.is_finite()
        || !rotation_deg.is_finite()
    {
        return Err(CoreError::InvalidGeometry {
            node_id,
            reason: "coordinates, dimensions, and rotation must be finite".to_string(),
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
    // Supported-range policy for newly authored geometry (see
    // MAX_GEOMETRY_MAGNITUDE). Persisted-document validation remains
    // finite-only; this check lives only on the command-input path
    // (create/set/move-result/resize/page/insert-payload).
    for value in [x, y, width, height] {
        if value.abs() > MAX_GEOMETRY_MAGNITUDE {
            return Err(CoreError::InvalidGeometry {
                node_id,
                reason: format!(
                    "geometry value {value:e} exceeds the supported maximum magnitude of \
                     {MAX_GEOMETRY_MAGNITUDE:e}"
                ),
            });
        }
    }
    Ok(())
}
