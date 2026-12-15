//! Shared command-boundary helpers extracted from `command.rs`
//! mechanics for M03a PR2: capacity/depth guards, container checks,
//! geometry validation, shape creation insertion, and the generic
//! appearance-mutation loop (locked-skip + exact inverse restore).

use std::collections::HashSet;

use crate::command::{InverseAction, MIN_RECT_SIZE};
use crate::error::CoreError;
use crate::model::{
    Document, MAX_DOCUMENT_NODES, MAX_GEOMETRY_MAGNITUDE, MAX_HIERARCHY_DEPTH, Node, NodeId,
    RgbaColor,
};
use crate::shape::{EllipseNode, PolygonNode, StarNode, StrokeSpec};

pub(crate) fn depth_limit_error(node_id: NodeId) -> CoreError {
    CoreError::InvalidGeometry {
        node_id,
        reason: format!("scene hierarchy exceeds the maximum depth of {MAX_HIERARCHY_DEPTH}"),
    }
}

/// Rejects when adding `additional` nodes would exceed the documented
/// total-node bound (pages included), evaluated against the candidate.
pub(crate) fn ensure_node_capacity(doc: &Document, additional: usize) -> Result<(), CoreError> {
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
pub(crate) fn hierarchy_depth_of(doc: &Document, node_id: NodeId) -> Result<usize, CoreError> {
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
pub(crate) fn subtree_height(doc: &Document, root: NodeId) -> Result<usize, CoreError> {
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
pub(crate) fn ensure_child_depth(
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

pub(crate) fn ensure_container_unlocked(
    doc: &Document,
    container_id: NodeId,
) -> Result<(), CoreError> {
    match doc.nodes.get(&container_id) {
        Some(Node::Page(_) | Node::Frame(_) | Node::Group(_)) => {
            if doc.is_effectively_locked(container_id) {
                Err(CoreError::NodeLocked(container_id))
            } else {
                Ok(())
            }
        }
        Some(Node::Rect(_))
        | Some(Node::Ellipse(_))
        | Some(Node::Polygon(_))
        | Some(Node::Star(_)) => Err(CoreError::NotAPage(container_id)),
        None => Err(CoreError::NodeNotFound(container_id)),
    }
}

pub(crate) fn append_child_to_container(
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

pub(crate) fn validate_rect_geometry(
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

/// Default name for a newly created shape node (`"<Label> <n>"` where
/// `n` counts existing nodes of the same kind, 1-based).
#[must_use]
pub(crate) fn next_shape_name(doc: &Document, kind: &str, label: &str) -> String {
    let count = doc
        .nodes
        .values()
        .filter(|node| {
            matches!(
                (kind, node),
                ("ellipse", Node::Ellipse(_))
                    | ("polygon", Node::Polygon(_))
                    | ("star", Node::Star(_))
                    | ("rectangle", Node::Rect(_))
            )
        })
        .count();
    format!("{label} {}", count + 1)
}

/// Inserts a newly created shape node after the shared creation
/// guards (duplicate id, unlocked container, capacity, child depth),
/// registers the exact `DeleteCreated` inverse, and queues the parent
/// for group refit. Callers validate geometry/appearance first.
pub(crate) fn insert_created_shape(
    next: &mut Document,
    parent_id: NodeId,
    node: Node,
    inverse: &mut Vec<InverseAction>,
    deferred_refits: &mut Vec<NodeId>,
) -> Result<(), CoreError> {
    let id = node.id();
    if next.nodes.contains_key(&id) {
        return Err(CoreError::DuplicateNodeId(id));
    }
    ensure_container_unlocked(next, parent_id)?;
    ensure_node_capacity(next, 1)?;
    ensure_child_depth(next, parent_id, id)?;
    append_child_to_container(next, parent_id, id)?;
    next.nodes.insert(id, node);
    inverse.push(InverseAction::DeleteCreated {
        parent_id,
        node_id: id,
    });
    if !deferred_refits.contains(&parent_id) {
        deferred_refits.push(parent_id);
    }
    Ok(())
}

/// Generic appearance-mutation loop over a node selection, mirroring
/// the established `SetFill` semantics: locked nodes are skipped
/// (error only when nothing at all was modified), each applied node
/// records an exact `ReplaceNode` inverse, and the closure decides
/// applicability (`Ok(true)` = applied, `Ok(false)` = tolerated
/// no-op for this kind, `Err` = incompatible kind rejects the whole
/// transaction atomically).
pub(crate) fn mutate_appearance<F>(
    next: &mut Document,
    node_ids: &[NodeId],
    inverse: &mut Vec<InverseAction>,
    modified_nodes: &mut Vec<NodeId>,
    mut apply: F,
) -> Result<(), CoreError>
where
    F: FnMut(&mut Node) -> Result<bool, CoreError>,
{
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
        let applied = {
            let node = next
                .nodes
                .get_mut(&node_id)
                .ok_or(CoreError::NodeNotFound(node_id))?;
            apply(node)?
        };
        if applied {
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
    Ok(())
}

fn incompatible(command: &str) -> CoreError {
    CoreError::InvalidDocument(format!("{command} applies only to supported shape nodes"))
}

/// Shared creation path for parameterized shapes: geometry +
/// appearance validation, default naming, guarded insertion.
#[allow(clippy::too_many_arguments)]
pub(crate) fn create_ellipse(
    next: &mut Document,
    id: NodeId,
    parent_id: NodeId,
    name: &Option<String>,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    fill: &Option<RgbaColor>,
    stroke: &Option<StrokeSpec>,
    opacity: f64,
    inverse: &mut Vec<InverseAction>,
    deferred_refits: &mut Vec<NodeId>,
) -> Result<(), CoreError> {
    validate_rect_geometry(id, x, y, width, height, 0.0)?;
    crate::shape::validate_shape_appearance(stroke, opacity)?;
    let node_name = match name {
        Some(n) if !n.trim().is_empty() => n.trim().to_string(),
        _ => next_shape_name(next, "ellipse", "Ellipse"),
    };
    insert_created_shape(
        next,
        parent_id,
        Node::Ellipse(EllipseNode {
            id,
            name: node_name,
            x,
            y,
            width,
            height,
            rotation_deg: 0.0,
            fill: *fill,
            stroke: stroke.clone(),
            opacity,
            visible: true,
            locked: false,
        }),
        inverse,
        deferred_refits,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn create_polygon(
    next: &mut Document,
    id: NodeId,
    parent_id: NodeId,
    name: &Option<String>,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    sides: u32,
    corner_radius: f64,
    fill: &Option<RgbaColor>,
    stroke: &Option<StrokeSpec>,
    opacity: f64,
    inverse: &mut Vec<InverseAction>,
    deferred_refits: &mut Vec<NodeId>,
) -> Result<(), CoreError> {
    validate_rect_geometry(id, x, y, width, height, 0.0)?;
    crate::shape::validate_polygon_params(sides, corner_radius)?;
    crate::shape::validate_shape_appearance(stroke, opacity)?;
    let node_name = match name {
        Some(n) if !n.trim().is_empty() => n.trim().to_string(),
        _ => next_shape_name(next, "polygon", "Polygon"),
    };
    insert_created_shape(
        next,
        parent_id,
        Node::Polygon(PolygonNode {
            id,
            name: node_name,
            x,
            y,
            width,
            height,
            rotation_deg: 0.0,
            sides,
            corner_radius,
            fill: *fill,
            stroke: stroke.clone(),
            opacity,
            visible: true,
            locked: false,
        }),
        inverse,
        deferred_refits,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn create_star(
    next: &mut Document,
    id: NodeId,
    parent_id: NodeId,
    name: &Option<String>,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    points: u32,
    inner_ratio: f64,
    corner_radius: f64,
    fill: &Option<RgbaColor>,
    stroke: &Option<StrokeSpec>,
    opacity: f64,
    inverse: &mut Vec<InverseAction>,
    deferred_refits: &mut Vec<NodeId>,
) -> Result<(), CoreError> {
    validate_rect_geometry(id, x, y, width, height, 0.0)?;
    crate::shape::validate_star_params(points, inner_ratio, corner_radius)?;
    crate::shape::validate_shape_appearance(stroke, opacity)?;
    let node_name = match name {
        Some(n) if !n.trim().is_empty() => n.trim().to_string(),
        _ => next_shape_name(next, "star", "Star"),
    };
    insert_created_shape(
        next,
        parent_id,
        Node::Star(StarNode {
            id,
            name: node_name,
            x,
            y,
            width,
            height,
            rotation_deg: 0.0,
            points,
            inner_ratio,
            corner_radius,
            fill: *fill,
            stroke: stroke.clone(),
            opacity,
            visible: true,
            locked: false,
        }),
        inverse,
        deferred_refits,
    )
}

pub(crate) fn set_stroke(
    next: &mut Document,
    node_ids: &[NodeId],
    inverse: &mut Vec<InverseAction>,
    modified_nodes: &mut Vec<NodeId>,
    stroke: &Option<StrokeSpec>,
) -> Result<(), CoreError> {
    if let Some(spec) = stroke {
        crate::shape::validate_stroke_spec(spec)?;
    }
    mutate_appearance(next, node_ids, inverse, modified_nodes, |node| match node {
        Node::Rect(r) => {
            r.stroke = stroke.clone();
            Ok(true)
        }
        Node::Ellipse(e) => {
            e.stroke = stroke.clone();
            Ok(true)
        }
        Node::Polygon(p) => {
            p.stroke = stroke.clone();
            Ok(true)
        }
        Node::Star(s) => {
            s.stroke = stroke.clone();
            Ok(true)
        }
        _ => Err(incompatible("SetStroke")),
    })
}

pub(crate) fn set_opacity(
    next: &mut Document,
    node_ids: &[NodeId],
    inverse: &mut Vec<InverseAction>,
    modified_nodes: &mut Vec<NodeId>,
    opacity: f64,
) -> Result<(), CoreError> {
    crate::shape::validate_opacity(opacity)?;
    mutate_appearance(next, node_ids, inverse, modified_nodes, |node| match node {
        Node::Rect(r) => {
            r.opacity = opacity;
            Ok(true)
        }
        Node::Ellipse(e) => {
            e.opacity = opacity;
            Ok(true)
        }
        Node::Polygon(p) => {
            p.opacity = opacity;
            Ok(true)
        }
        Node::Star(s) => {
            s.opacity = opacity;
            Ok(true)
        }
        _ => Err(incompatible("SetOpacity")),
    })
}

pub(crate) fn set_corner_radii(
    next: &mut Document,
    node_ids: &[NodeId],
    inverse: &mut Vec<InverseAction>,
    modified_nodes: &mut Vec<NodeId>,
    corner_radii: [f64; 4],
) -> Result<(), CoreError> {
    for radius in corner_radii {
        crate::shape::validate_corner_radius(radius)?;
    }
    mutate_appearance(next, node_ids, inverse, modified_nodes, |node| match node {
        Node::Rect(r) => {
            let max_r = (r.width.min(r.height) / 2.0).max(0.0);
            r.corner_radii = corner_radii.map(|v| v.clamp(0.0, max_r));
            Ok(true)
        }
        Node::Polygon(p) => {
            let max_r = (p.width.min(p.height) / 2.0).max(0.0);
            p.corner_radius = corner_radii[0].clamp(0.0, max_r);
            Ok(true)
        }
        Node::Star(s) => {
            let max_r = (s.width.min(s.height) / 2.0).max(0.0);
            s.corner_radius = corner_radii[0].clamp(0.0, max_r);
            Ok(true)
        }
        _ => Err(incompatible("SetCornerRadii")),
    })
}

pub(crate) fn set_polygon_sides(
    next: &mut Document,
    node_ids: &[NodeId],
    inverse: &mut Vec<InverseAction>,
    modified_nodes: &mut Vec<NodeId>,
    sides: u32,
) -> Result<(), CoreError> {
    crate::shape::validate_polygon_params(sides, 0.0)?;
    mutate_appearance(next, node_ids, inverse, modified_nodes, |node| match node {
        Node::Polygon(p) => {
            p.sides = sides;
            Ok(true)
        }
        _ => Err(incompatible("SetPolygonSides")),
    })
}

pub(crate) fn set_star_points(
    next: &mut Document,
    node_ids: &[NodeId],
    inverse: &mut Vec<InverseAction>,
    modified_nodes: &mut Vec<NodeId>,
    points: u32,
) -> Result<(), CoreError> {
    crate::shape::validate_star_params(points, 0.5, 0.0)?;
    mutate_appearance(next, node_ids, inverse, modified_nodes, |node| match node {
        Node::Star(s) => {
            s.points = points;
            Ok(true)
        }
        _ => Err(incompatible("SetStarPoints")),
    })
}

pub(crate) fn set_star_inner_ratio(
    next: &mut Document,
    node_ids: &[NodeId],
    inverse: &mut Vec<InverseAction>,
    modified_nodes: &mut Vec<NodeId>,
    inner_ratio: f64,
) -> Result<(), CoreError> {
    crate::shape::validate_star_params(5, inner_ratio, 0.0)?;
    mutate_appearance(next, node_ids, inverse, modified_nodes, |node| match node {
        Node::Star(s) => {
            s.inner_ratio = inner_ratio;
            Ok(true)
        }
        _ => Err(incompatible("SetStarInnerRatio")),
    })
}

pub(crate) fn translate_node_local_origin(node: &mut Node, dx: f64, dy: f64) {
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

pub(crate) fn set_node_local_pose(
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
        Node::Ellipse(e) => {
            e.x = x;
            e.y = y;
            e.width = width;
            e.height = height;
            e.rotation_deg = rotation_deg;
        }
        Node::Polygon(p) => {
            p.x = x;
            p.y = y;
            p.width = width;
            p.height = height;
            p.rotation_deg = rotation_deg;
        }
        Node::Star(s) => {
            s.x = x;
            s.y = y;
            s.width = width;
            s.height = height;
            s.rotation_deg = rotation_deg;
        }
        Node::Page(_) => {}
    }
}
