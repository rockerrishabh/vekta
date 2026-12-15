use std::collections::{HashMap, HashSet};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::command::EditorCommand;
use crate::error::CoreError;
use crate::math::{local_affine, normalize_angle_deg, recover_local_pose, world_delta_to_local};
use crate::model::{Document, DocumentId, Node, NodeId};
use crate::ops::movable_selected_roots;

/// Versioned clipboard format identifier written and parsed by Vekta.
pub const CLIPBOARD_FORMAT: &str = "vekta/clipboard.v1";

/// Page-space offset applied by `Duplicate` (`Ctrl+D`).
pub const DUPLICATE_OFFSET_PAGE_UNITS: f64 = 10.0;

/// Serialized versioned clipboard payload containing one or more copied subtrees, ordered
/// bottom-to-top in relative layer order alongside their source page-space poses.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct VektaClipboardPayload {
    pub format: String,
    pub source_document_id: DocumentId,
    pub items: Vec<ClipboardItem>,
}

/// One copied root node and its descendant subtree with its source page-space pose.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ClipboardItem {
    pub root_id: NodeId,
    pub source_page_x: f64,
    pub source_page_y: f64,
    pub source_page_rotation_deg: f64,
    pub nodes: Vec<Node>,
}

/// Captures `selection` on `active_page` into a versioned `vekta/clipboard.v1` payload.
/// Returns `None` when no non-page nodes on `active_page` are selected.
#[must_use]
pub fn copy_selection_to_clipboard(
    doc: &Document,
    active_page: NodeId,
    selection: &[NodeId],
) -> Option<VektaClipboardPayload> {
    let mut roots: Vec<NodeId> = doc
        .dedup_selected_roots(selection)
        .into_iter()
        .filter(|&id| {
            doc.parent_page_of(id) == Some(active_page)
                && !matches!(doc.nodes.get(&id), Some(Node::Page(_)) | None)
        })
        .collect();

    if roots.is_empty() {
        return None;
    }

    sort_roots_in_layer_order(doc, active_page, &mut roots);

    let mut items = Vec::with_capacity(roots.len());
    for root_id in roots {
        let Some(node) = doc.nodes.get(&root_id) else {
            continue;
        };
        let Ok(world) = doc.world_transform(root_id) else {
            continue;
        };
        let (w, h) = node.size();
        let (source_page_x, source_page_y, source_page_rotation_deg) =
            recover_local_pose(world, w, h);
        let mut nodes = Vec::new();
        collect_subtree_preorder(doc, root_id, &mut nodes);
        if nodes.is_empty() {
            continue;
        }
        items.push(ClipboardItem {
            root_id,
            source_page_x,
            source_page_y,
            source_page_rotation_deg,
            nodes,
        });
    }

    if items.is_empty() {
        return None;
    }

    Some(VektaClipboardPayload {
        format: CLIPBOARD_FORMAT.to_string(),
        source_document_id: doc.id,
        items,
    })
}

/// Parses and validates a serialized `vekta/clipboard.v1` JSON payload.
pub fn parse_clipboard_payload(raw: &str) -> Result<VektaClipboardPayload, CoreError> {
    let payload: VektaClipboardPayload = serde_json::from_str(raw)
        .map_err(|err| CoreError::UnsupportedClipboardFormat(err.to_string()))?;
    validate_clipboard_payload(&payload)?;
    Ok(payload)
}

/// Remaps every `NodeId` in `item` cleanly to fresh unique `NodeId`s, preserving parent-child links.
#[must_use]
pub fn remap_subtree_fresh_ids(item: &ClipboardItem) -> Option<(NodeId, Vec<Node>)> {
    let mut id_map = HashMap::with_capacity(item.nodes.len());
    for node in &item.nodes {
        if id_map.contains_key(&node.id()) {
            return None;
        }
        id_map.insert(node.id(), NodeId::new());
    }
    let &new_root_id = id_map.get(&item.root_id)?;

    let mut remapped = Vec::with_capacity(item.nodes.len());
    for node in &item.nodes {
        let new_id = *id_map.get(&node.id())?;
        let next_node = match node {
            Node::Page(_) => return None,
            Node::Rect(r) => {
                let mut copy = r.clone();
                copy.id = new_id;
                Node::Rect(copy)
            }
            Node::Ellipse(e) => {
                let mut copy = e.clone();
                copy.id = new_id;
                Node::Ellipse(copy)
            }
            Node::Polygon(p) => {
                let mut copy = p.clone();
                copy.id = new_id;
                Node::Polygon(copy)
            }
            Node::Star(s) => {
                let mut copy = s.clone();
                copy.id = new_id;
                Node::Star(copy)
            }
            Node::Frame(f) => {
                let mut copy = f.clone();
                copy.id = new_id;
                copy.children = f
                    .children
                    .iter()
                    .map(|cid| id_map.get(cid).copied())
                    .collect::<Option<Vec<_>>>()?;
                Node::Frame(copy)
            }
            Node::Group(g) => {
                let mut copy = g.clone();
                copy.id = new_id;
                copy.children = g
                    .children
                    .iter()
                    .map(|cid| id_map.get(cid).copied())
                    .collect::<Option<Vec<_>>>()?;
                Node::Group(copy)
            }
        };
        remapped.push(next_node);
    }

    Some((new_root_id, remapped))
}

/// Builds one atomic batch of `InsertSubtree` commands pasting `payload` into `destination_parent`.
/// Each copied root's source page-space pose + `paste_offset` is mapped into
/// `inverse(destination_parent_world)` while subtree descendants preserve parent-relative geometry.
#[must_use]
pub fn build_paste_commands(
    doc: &Document,
    destination_parent: NodeId,
    payload: &VektaClipboardPayload,
    paste_offset: (f64, f64),
) -> (Vec<EditorCommand>, Vec<NodeId>) {
    if payload.format != CLIPBOARD_FORMAT || payload.items.is_empty() {
        return (Vec::new(), Vec::new());
    }
    if !matches!(
        doc.nodes.get(&destination_parent),
        Some(Node::Page(_) | Node::Frame(_) | Node::Group(_))
    ) || doc.is_effectively_locked(destination_parent)
    {
        return (Vec::new(), Vec::new());
    }
    let Ok(dest_parent_world) = doc.world_transform(destination_parent) else {
        return (Vec::new(), Vec::new());
    };
    let [a, b, c, d, _, _] = dest_parent_world.as_coeffs();
    let det = a * d - b * c;
    if !det.is_finite() || det.abs() < 1e-12 {
        return (Vec::new(), Vec::new());
    }
    let dest_parent_world_inv = dest_parent_world.inverse();

    let mut commands = Vec::with_capacity(payload.items.len());
    let mut pasted_roots = Vec::with_capacity(payload.items.len());

    for item in &payload.items {
        let Some((new_root_id, mut remapped_nodes)) = remap_subtree_fresh_ids(item) else {
            return (Vec::new(), Vec::new());
        };
        let Some(root_mut) = remapped_nodes.iter_mut().find(|n| n.id() == new_root_id) else {
            return (Vec::new(), Vec::new());
        };
        let (w, h) = root_mut.size();
        let target_world = local_affine(
            item.source_page_x + paste_offset.0,
            item.source_page_y + paste_offset.1,
            w,
            h,
            item.source_page_rotation_deg,
        );
        let target_local = dest_parent_world_inv * target_world;
        let (lx, ly, lrot) = recover_local_pose(target_local, w, h);
        set_node_pose(root_mut, lx, ly, normalize_angle_deg(lrot));

        commands.push(EditorCommand::InsertSubtree {
            parent_id: destination_parent,
            index: None,
            root_id: new_root_id,
            nodes: remapped_nodes,
        });
        pasted_roots.push(new_root_id);
    }

    (commands, pasted_roots)
}

/// Builds one atomic batch of `InsertSubtree` commands duplicating movable selected roots on
/// `active_page`. Each copy gets fresh `NodeId`s, is inserted immediately above its source in
/// layer order, and is offset by `(+10, +10)` page units.
#[must_use]
pub fn build_duplicate_commands(
    doc: &Document,
    active_page: NodeId,
    selection: &[NodeId],
) -> (Vec<EditorCommand>, Vec<NodeId>) {
    let mut roots = movable_selected_roots(doc, active_page, selection);
    if roots.is_empty() {
        return (Vec::new(), Vec::new());
    }
    sort_roots_in_layer_order(doc, active_page, &mut roots);

    let mut commands = Vec::with_capacity(roots.len());
    let mut duplicated_roots = Vec::with_capacity(roots.len());
    let mut insertions_per_parent: HashMap<NodeId, usize> = HashMap::new();

    for root_id in roots {
        let Some(parent_id) = doc.parent_of(root_id) else {
            continue;
        };
        if doc.is_effectively_locked(parent_id) {
            continue;
        }
        let Some(siblings) = doc.nodes.get(&parent_id).and_then(Node::children) else {
            continue;
        };
        let Some(src_index) = siblings.iter().position(|&id| id == root_id) else {
            continue;
        };
        let Ok(parent_world) = doc.parent_world_transform(root_id) else {
            continue;
        };
        let Some(local_delta) = world_delta_to_local(
            parent_world,
            DUPLICATE_OFFSET_PAGE_UNITS,
            DUPLICATE_OFFSET_PAGE_UNITS,
        ) else {
            continue;
        };

        let mut source_nodes = Vec::new();
        collect_subtree_preorder(doc, root_id, &mut source_nodes);
        if source_nodes.is_empty() {
            continue;
        }
        let dummy_item = ClipboardItem {
            root_id,
            source_page_x: 0.0,
            source_page_y: 0.0,
            source_page_rotation_deg: 0.0,
            nodes: source_nodes,
        };
        let Some((new_root_id, mut remapped_nodes)) = remap_subtree_fresh_ids(&dummy_item) else {
            continue;
        };
        let Some(root_mut) = remapped_nodes.iter_mut().find(|n| n.id() == new_root_id) else {
            continue;
        };
        offset_node_xy(root_mut, local_delta.x, local_delta.y);

        let prior = insertions_per_parent.entry(parent_id).or_insert(0);
        let insert_index = src_index + 1 + *prior;
        *prior += 1;

        commands.push(EditorCommand::InsertSubtree {
            parent_id,
            index: Some(insert_index),
            root_id: new_root_id,
            nodes: remapped_nodes,
        });
        duplicated_roots.push(new_root_id);
    }

    (commands, duplicated_roots)
}

fn validate_clipboard_payload(payload: &VektaClipboardPayload) -> Result<(), CoreError> {
    if payload.format != CLIPBOARD_FORMAT {
        return Err(CoreError::UnsupportedClipboardFormat(format!(
            "expected {CLIPBOARD_FORMAT}, got {}",
            payload.format
        )));
    }
    if payload.items.is_empty() {
        return Err(CoreError::UnsupportedClipboardFormat(
            "clipboard payload has no items".to_string(),
        ));
    }

    for item in &payload.items {
        if !item.source_page_x.is_finite()
            || !item.source_page_y.is_finite()
            || !item.source_page_rotation_deg.is_finite()
        {
            return Err(CoreError::UnsupportedClipboardFormat(
                "non-finite clipboard source pose".to_string(),
            ));
        }
        if item.nodes.is_empty() {
            return Err(CoreError::UnsupportedClipboardFormat(
                "clipboard item has empty node list".to_string(),
            ));
        }

        let mut map = HashMap::with_capacity(item.nodes.len());
        for node in &item.nodes {
            if matches!(node, Node::Page(_)) {
                return Err(CoreError::UnsupportedClipboardFormat(
                    "clipboard items cannot contain Page nodes".to_string(),
                ));
            }
            if !pose_values_valid(node) {
                return Err(CoreError::UnsupportedClipboardFormat(
                    "clipboard item has invalid geometry".to_string(),
                ));
            }
            if map.insert(node.id(), node).is_some() {
                return Err(CoreError::UnsupportedClipboardFormat(
                    "duplicate node ID in clipboard item".to_string(),
                ));
            }
        }
        if !map.contains_key(&item.root_id) {
            return Err(CoreError::UnsupportedClipboardFormat(
                "clipboard root node missing from nodes list".to_string(),
            ));
        }

        let mut reachable = HashSet::new();
        let mut stack = vec![item.root_id];
        while let Some(cur) = stack.pop() {
            if !reachable.insert(cur) {
                return Err(CoreError::UnsupportedClipboardFormat(
                    "cycle in clipboard subtree".to_string(),
                ));
            }
            let node = map.get(&cur).ok_or_else(|| {
                CoreError::UnsupportedClipboardFormat("dangling node in clipboard item".to_string())
            })?;
            if let Some(children) = node.children() {
                for &cid in children {
                    if !map.contains_key(&cid) {
                        return Err(CoreError::UnsupportedClipboardFormat(
                            "dangling child in clipboard item".to_string(),
                        ));
                    }
                    stack.push(cid);
                }
            }
        }
        if reachable.len() != item.nodes.len() {
            return Err(CoreError::UnsupportedClipboardFormat(
                "unreachable node in clipboard item".to_string(),
            ));
        }
    }

    Ok(())
}

fn pose_values_valid(node: &Node) -> bool {
    match node {
        Node::Rect(r) => {
            r.x.is_finite()
                && r.y.is_finite()
                && r.width.is_finite()
                && r.height.is_finite()
                && r.rotation_deg.is_finite()
                && r.width >= crate::command::MIN_RECT_SIZE
                && r.height >= crate::command::MIN_RECT_SIZE
        }
        Node::Frame(f) => {
            f.x.is_finite()
                && f.y.is_finite()
                && f.width.is_finite()
                && f.height.is_finite()
                && f.rotation_deg.is_finite()
                && f.width >= crate::command::MIN_RECT_SIZE
                && f.height >= crate::command::MIN_RECT_SIZE
        }
        Node::Group(g) => {
            g.x.is_finite()
                && g.y.is_finite()
                && g.width.is_finite()
                && g.height.is_finite()
                && g.rotation_deg.is_finite()
                && g.width >= crate::command::MIN_RECT_SIZE
                && g.height >= crate::command::MIN_RECT_SIZE
        }
        Node::Ellipse(e) => {
            e.x.is_finite()
                && e.y.is_finite()
                && e.width.is_finite()
                && e.height.is_finite()
                && e.rotation_deg.is_finite()
                && e.width >= crate::command::MIN_RECT_SIZE
                && e.height >= crate::command::MIN_RECT_SIZE
                && crate::shape::validate_shape_appearance(&e.stroke, e.opacity).is_ok()
        }
        Node::Polygon(p) => {
            p.x.is_finite()
                && p.y.is_finite()
                && p.width.is_finite()
                && p.height.is_finite()
                && p.rotation_deg.is_finite()
                && p.width >= crate::command::MIN_RECT_SIZE
                && p.height >= crate::command::MIN_RECT_SIZE
                && crate::shape::validate_polygon_params(p.sides, p.corner_radius).is_ok()
                && crate::shape::validate_shape_appearance(&p.stroke, p.opacity).is_ok()
        }
        Node::Star(s) => {
            s.x.is_finite()
                && s.y.is_finite()
                && s.width.is_finite()
                && s.height.is_finite()
                && s.rotation_deg.is_finite()
                && s.width >= crate::command::MIN_RECT_SIZE
                && s.height >= crate::command::MIN_RECT_SIZE
                && crate::shape::validate_star_params(s.points, s.inner_ratio, s.corner_radius)
                    .is_ok()
                && crate::shape::validate_shape_appearance(&s.stroke, s.opacity).is_ok()
        }
        Node::Page(_) => false,
    }
}

fn set_node_pose(node: &mut Node, x: f64, y: f64, rotation_deg: f64) {
    match node {
        Node::Rect(r) => {
            r.x = x;
            r.y = y;
            r.rotation_deg = rotation_deg;
        }
        Node::Frame(f) => {
            f.x = x;
            f.y = y;
            f.rotation_deg = rotation_deg;
        }
        Node::Group(g) => {
            g.x = x;
            g.y = y;
            g.rotation_deg = rotation_deg;
        }
        Node::Ellipse(e) => {
            e.x = x;
            e.y = y;
            e.rotation_deg = rotation_deg;
        }
        Node::Polygon(p) => {
            p.x = x;
            p.y = y;
            p.rotation_deg = rotation_deg;
        }
        Node::Star(s) => {
            s.x = x;
            s.y = y;
            s.rotation_deg = rotation_deg;
        }
        Node::Page(_) => {}
    }
}

fn offset_node_xy(node: &mut Node, dx: f64, dy: f64) {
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
        Node::Ellipse(e) => {
            e.x += dx;
            e.y += dy;
        }
        Node::Polygon(p) => {
            p.x += dx;
            p.y += dy;
        }
        Node::Star(s) => {
            s.x += dx;
            s.y += dy;
        }
        Node::Page(_) => {}
    }
}

fn sort_roots_in_layer_order(doc: &Document, active_page: NodeId, roots: &mut [NodeId]) {
    let mut order = HashMap::new();
    let mut counter = 0usize;
    index_subtree_order(doc, active_page, &mut counter, &mut order);
    roots.sort_by_key(|id| order.get(id).copied().unwrap_or(usize::MAX));
}

fn index_subtree_order(
    doc: &Document,
    node_id: NodeId,
    counter: &mut usize,
    order: &mut HashMap<NodeId, usize>,
) {
    // Iterative preorder with the same assignment order as the former
    // recursive walk: node first, then children left-to-right.
    let mut stack = vec![node_id];
    while let Some(id) = stack.pop() {
        order.insert(id, *counter);
        *counter += 1;
        if let Some(children) = doc.nodes.get(&id).and_then(Node::children) {
            for &cid in children.iter().rev() {
                stack.push(cid);
            }
        }
    }
}

fn collect_subtree_preorder(doc: &Document, node_id: NodeId, out: &mut Vec<Node>) {
    // Iterative preorder: node first, then children left-to-right.
    let mut stack = vec![node_id];
    while let Some(id) = stack.pop() {
        let Some(node) = doc.nodes.get(&id) else {
            continue;
        };
        out.push(node.clone());
        if let Some(children) = node.children() {
            for &cid in children.iter().rev() {
                stack.push(cid);
            }
        }
    }
}
