use std::collections::HashSet;

use kurbo::{Affine, Point, Rect};
use serde::{Deserialize, Serialize};

use crate::command::{EditorCommand, MIN_RECT_SIZE};
use crate::error::CoreError;
use crate::math::{
    NodePose, normalize_angle_deg, recover_local_pose, resize_with_fixed_anchor, transformed_aabb,
    world_delta_to_local,
};
use crate::model::{Document, GuideAxis, MAX_GEOMETRY_MAGNITUDE, Node, NodeId};

/// Alignment options supported for two or more movable selected roots.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlignOption {
    Left,
    CenterX,
    Right,
    Top,
    MiddleY,
    Bottom,
}

/// Distribution axes supported for three or more movable selected roots.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DistributeAxis {
    Horizontal,
    Vertical,
}

/// Visual guide segment emitted when live drag snapping matches a target.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SnapGuideLine {
    pub axis: GuideAxis,
    pub position: f64,
    pub start: f64,
    pub end: f64,
}

/// Result of snapping a page-space drag delta.
#[derive(Debug, Clone, PartialEq)]
pub struct SnapOutcome {
    pub dx: f64,
    pub dy: f64,
    pub guides: Vec<SnapGuideLine>,
}

#[derive(Debug, Clone, Copy)]
struct SnapTarget {
    pos: f64,
    span_min: f64,
    span_max: f64,
}

/// Computes snapped `(dx, dy)` in page coordinates for a moving selection union box `moving_start_aabb`
/// translated by `(raw_dx, raw_dy)`. Tolerance is `6.0 / zoom` page units (`6` CSS pixels).
#[allow(clippy::too_many_arguments)]
#[must_use]
pub fn snap_drag_delta(
    doc: &Document,
    page_id: NodeId,
    moving_roots: &[NodeId],
    moving_start_aabb: Rect,
    raw_dx: f64,
    raw_dy: f64,
    zoom: f64,
    guides_visible: bool,
    bypass_snap: bool,
) -> SnapOutcome {
    if bypass_snap {
        return SnapOutcome {
            dx: raw_dx,
            dy: raw_dy,
            guides: Vec::new(),
        };
    }

    let Ok(page) = doc.page_node(page_id) else {
        return SnapOutcome {
            dx: raw_dx,
            dy: raw_dy,
            guides: Vec::new(),
        };
    };

    let moving_set: HashSet<NodeId> = moving_roots.iter().copied().collect();
    let mut x_targets = Vec::new();
    let mut y_targets = Vec::new();

    // Page edges (visible stationary reference lines).
    x_targets.push(SnapTarget {
        pos: 0.0,
        span_min: 0.0,
        span_max: page.height,
    });
    x_targets.push(SnapTarget {
        pos: page.width,
        span_min: 0.0,
        span_max: page.height,
    });
    y_targets.push(SnapTarget {
        pos: 0.0,
        span_min: 0.0,
        span_max: page.width,
    });
    y_targets.push(SnapTarget {
        pos: page.height,
        span_min: 0.0,
        span_max: page.width,
    });

    // User-defined page guides when visible.
    if guides_visible {
        for g in &page.guides {
            match g.axis {
                GuideAxis::Vertical => x_targets.push(SnapTarget {
                    pos: g.position,
                    span_min: 0.0,
                    span_max: page.height,
                }),
                GuideAxis::Horizontal => y_targets.push(SnapTarget {
                    pos: g.position,
                    span_min: 0.0,
                    span_max: page.width,
                }),
            }
        }
    }

    // Visible stationary nodes on active page outside moving subtrees (including locked visible nodes).
    for &child_id in &page.children {
        collect_snap_targets(
            doc,
            child_id,
            Affine::IDENTITY,
            &moving_set,
            &mut x_targets,
            &mut y_targets,
        );
    }

    let threshold = 6.0 / zoom.max(1e-6);
    let cand_x0 = moving_start_aabb.x0 + raw_dx;
    let cand_x1 = moving_start_aabb.x1 + raw_dx;
    let cand_xc = (cand_x0 + cand_x1) * 0.5;
    let cand_xs = [cand_x0, cand_xc, cand_x1];

    let cand_y0 = moving_start_aabb.y0 + raw_dy;
    let cand_y1 = moving_start_aabb.y1 + raw_dy;
    let cand_yc = (cand_y0 + cand_y1) * 0.5;
    let cand_ys = [cand_y0, cand_yc, cand_y1];

    let snap_x = find_best_snap(&cand_xs, &x_targets, threshold);
    let snap_y = find_best_snap(&cand_ys, &y_targets, threshold);

    let final_dx = raw_dx + snap_x.map_or(0.0, |s| s.delta);
    let final_dy = raw_dy + snap_y.map_or(0.0, |s| s.delta);

    let snapped_box = Rect::new(
        moving_start_aabb.x0 + final_dx,
        moving_start_aabb.y0 + final_dy,
        moving_start_aabb.x1 + final_dx,
        moving_start_aabb.y1 + final_dy,
    );

    let mut guides = Vec::new();
    if let Some(sx) = snap_x {
        collect_matching_guides(
            GuideAxis::Vertical,
            sx.snapped_pos,
            snapped_box.y0,
            snapped_box.y1,
            &x_targets,
            &mut guides,
        );
    }
    if let Some(sy) = snap_y {
        collect_matching_guides(
            GuideAxis::Horizontal,
            sy.snapped_pos,
            snapped_box.x0,
            snapped_box.x1,
            &y_targets,
            &mut guides,
        );
    }

    SnapOutcome {
        dx: final_dx,
        dy: final_dy,
        guides,
    }
}

#[derive(Clone, Copy)]
struct BestSnap {
    delta: f64,
    snapped_pos: f64,
}

fn find_best_snap(
    candidates: &[f64; 3],
    targets: &[SnapTarget],
    threshold: f64,
) -> Option<BestSnap> {
    let mut best_abs = threshold + 1e-9;
    let mut best: Option<BestSnap> = None;
    for &c in candidates {
        for t in targets {
            let delta = t.pos - c;
            let abs = delta.abs();
            if abs <= threshold + 1e-9 && abs < best_abs - 1e-12 {
                best_abs = abs;
                best = Some(BestSnap {
                    delta,
                    snapped_pos: t.pos,
                });
            }
        }
    }
    best
}

fn collect_matching_guides(
    axis: GuideAxis,
    snapped_pos: f64,
    box_min: f64,
    box_max: f64,
    targets: &[SnapTarget],
    out: &mut Vec<SnapGuideLine>,
) {
    let mut span_min = box_min;
    let mut span_max = box_max;
    let mut matched = false;
    for t in targets {
        if (t.pos - snapped_pos).abs() < 1e-5 {
            matched = true;
            span_min = span_min.min(t.span_min);
            span_max = span_max.max(t.span_max);
        }
    }
    if matched {
        out.push(SnapGuideLine {
            axis,
            position: snapped_pos,
            start: span_min,
            end: span_max,
        });
    }
}

fn collect_snap_targets(
    doc: &Document,
    node_id: NodeId,
    parent_world: Affine,
    moving_set: &HashSet<NodeId>,
    x_targets: &mut Vec<SnapTarget>,
    y_targets: &mut Vec<SnapTarget>,
) {
    if moving_set.contains(&node_id) {
        return;
    }
    let Some(node) = doc.nodes.get(&node_id) else {
        return;
    };
    if !node.is_visible() {
        return;
    }

    let world = parent_world * node.local_affine();
    let (w, h) = node.size();
    let aabb = transformed_aabb(world, w, h);

    for pos in [aabb.x0, (aabb.x0 + aabb.x1) * 0.5, aabb.x1] {
        x_targets.push(SnapTarget {
            pos,
            span_min: aabb.y0,
            span_max: aabb.y1,
        });
    }
    for pos in [aabb.y0, (aabb.y0 + aabb.y1) * 0.5, aabb.y1] {
        y_targets.push(SnapTarget {
            pos,
            span_min: aabb.x0,
            span_max: aabb.x1,
        });
    }

    if let Some(children) = node.children() {
        for &cid in children {
            collect_snap_targets(doc, cid, world, moving_set, x_targets, y_targets);
        }
    }
}

/// Returns movable (unlocked, non-page, deduped) selected roots on `active_page`.
#[must_use]
pub fn movable_selected_roots(
    doc: &Document,
    active_page: NodeId,
    selection: &[NodeId],
) -> Vec<NodeId> {
    let deduped = doc.dedup_selected_roots(selection);
    deduped
        .into_iter()
        .filter(|&id| {
            doc.parent_page_of(id) == Some(active_page)
                && !matches!(doc.nodes.get(&id), Some(Node::Page(_)) | None)
                && !doc.is_effectively_locked(id)
        })
        .collect()
}

struct MeasuredRoot {
    id: NodeId,
    aabb: Rect,
    parent_world: Affine,
}

fn measure_roots(doc: &Document, roots: &[NodeId]) -> Option<(bool, Vec<MeasuredRoot>, Rect)> {
    let first_parent = doc.parent_of(*roots.first()?)?;
    let same_parent = roots
        .iter()
        .all(|&id| doc.parent_of(id) == Some(first_parent));

    let mut items = Vec::with_capacity(roots.len());
    let mut union: Option<Rect> = None;

    for &id in roots {
        let node = doc.nodes.get(&id)?;
        let (w, h) = node.size();
        let parent_world = doc.parent_world_transform(id).ok()?;
        let xform = if same_parent {
            node.local_affine()
        } else {
            doc.world_transform(id).ok()?
        };
        let aabb = transformed_aabb(xform, w, h);
        union = Some(match union {
            Some(acc) => acc.union(aabb),
            None => aabb,
        });
        items.push(MeasuredRoot {
            id,
            aabb,
            parent_world,
        });
    }

    Some((same_parent, items, union?))
}

fn move_command_in_measurement_space(
    item: &MeasuredRoot,
    same_parent: bool,
    dx: f64,
    dy: f64,
) -> Option<EditorCommand> {
    if dx.abs() <= 1e-9 && dy.abs() <= 1e-9 {
        return None;
    }
    let (local_dx, local_dy) = if same_parent {
        (dx, dy)
    } else {
        let delta = world_delta_to_local(item.parent_world, dx, dy)?;
        (delta.x, delta.y)
    };
    if local_dx.abs() <= 1e-9 && local_dy.abs() <= 1e-9 {
        return None;
    }
    Some(EditorCommand::MoveNodes {
        node_ids: vec![item.id],
        dx: local_dx,
        dy: local_dy,
    })
}

/// Plans atomic `MoveNodes` commands to align `>= 2` selected movable roots.
/// Uses parent-local axes when all roots share one immediate parent, or page space when mixed.
#[must_use]
pub fn build_align_commands(
    doc: &Document,
    active_page: NodeId,
    selection: &[NodeId],
    option: AlignOption,
) -> Vec<EditorCommand> {
    let roots = movable_selected_roots(doc, active_page, selection);
    if roots.len() < 2 {
        return Vec::new();
    }
    let Some((same_parent, items, union)) = measure_roots(doc, &roots) else {
        return Vec::new();
    };

    let mut commands = Vec::new();
    for item in &items {
        let (dx, dy) = match option {
            AlignOption::Left => (union.x0 - item.aabb.x0, 0.0),
            AlignOption::CenterX => {
                let target_cx = (union.x0 + union.x1) * 0.5;
                let item_cx = (item.aabb.x0 + item.aabb.x1) * 0.5;
                (target_cx - item_cx, 0.0)
            }
            AlignOption::Right => (union.x1 - item.aabb.x1, 0.0),
            AlignOption::Top => (0.0, union.y0 - item.aabb.y0),
            AlignOption::MiddleY => {
                let target_cy = (union.y0 + union.y1) * 0.5;
                let item_cy = (item.aabb.y0 + item.aabb.y1) * 0.5;
                (0.0, target_cy - item_cy)
            }
            AlignOption::Bottom => (0.0, union.y1 - item.aabb.y1),
        };
        if let Some(cmd) = move_command_in_measurement_space(item, same_parent, dx, dy) {
            commands.push(cmd);
        }
    }
    commands
}

/// Plans atomic `MoveNodes` commands to distribute `>= 3` selected movable roots with equal
/// edge-to-edge gaps while keeping the outermost two items fixed.
#[must_use]
pub fn build_distribute_commands(
    doc: &Document,
    active_page: NodeId,
    selection: &[NodeId],
    axis: DistributeAxis,
) -> Vec<EditorCommand> {
    let roots = movable_selected_roots(doc, active_page, selection);
    if roots.len() < 3 {
        return Vec::new();
    }
    let Some((same_parent, mut items, _)) = measure_roots(doc, &roots) else {
        return Vec::new();
    };

    items.sort_by(|a, b| {
        let (sa, ea, sb, eb) = match axis {
            DistributeAxis::Horizontal => (a.aabb.x0, a.aabb.x1, b.aabb.x0, b.aabb.x1),
            DistributeAxis::Vertical => (a.aabb.y0, a.aabb.y1, b.aabb.y0, b.aabb.y1),
        };
        sa.total_cmp(&sb)
            .then_with(|| ea.total_cmp(&eb))
            .then_with(|| a.id.cmp(&b.id))
    });

    let first_start = match axis {
        DistributeAxis::Horizontal => items[0].aabb.x0,
        DistributeAxis::Vertical => items[0].aabb.y0,
    };
    let last_end = match axis {
        DistributeAxis::Horizontal => items[items.len() - 1].aabb.x1,
        DistributeAxis::Vertical => items[items.len() - 1].aabb.y1,
    };
    let total_size: f64 = items
        .iter()
        .map(|it| match axis {
            DistributeAxis::Horizontal => it.aabb.width(),
            DistributeAxis::Vertical => it.aabb.height(),
        })
        .sum();
    let gap = ((last_end - first_start) - total_size) / ((items.len() - 1) as f64);

    let mut cursor = match axis {
        DistributeAxis::Horizontal => items[0].aabb.x1 + gap,
        DistributeAxis::Vertical => items[0].aabb.y1 + gap,
    };

    let mut commands = Vec::new();
    for item in &items[1..items.len() - 1] {
        let (dx, dy, size) = match axis {
            DistributeAxis::Horizontal => {
                let w = item.aabb.width();
                (cursor - item.aabb.x0, 0.0, w)
            }
            DistributeAxis::Vertical => {
                let h = item.aabb.height();
                (0.0, cursor - item.aabb.y0, h)
            }
        };
        if let Some(cmd) = move_command_in_measurement_space(item, same_parent, dx, dy) {
            commands.push(cmd);
        }
        cursor += size + gap;
    }

    commands
}

/// Computes resized `(x, y, width, height)` for a single node holding `anchor_frac` fixed in parent/world space,
/// plus any proportional/orthogonal child transforms when `node_id` is a `GroupNode`.
#[must_use]
pub fn build_resize_node_commands(
    doc: &Document,
    node_id: NodeId,
    anchor_frac: (f64, f64),
    new_size: (f64, f64),
) -> Vec<EditorCommand> {
    let Some(pose) = doc.node_pose(node_id) else {
        return Vec::new();
    };
    let safe_size = (new_size.0.max(MIN_RECT_SIZE), new_size.1.max(MIN_RECT_SIZE));
    let (new_x, new_y) = resize_with_fixed_anchor(pose, anchor_frac, safe_size);
    let sx = safe_size.0 / pose.width.max(1e-9);
    let sy = safe_size.1 / pose.height.max(1e-9);

    let mut commands = Vec::new();
    if matches!(doc.nodes.get(&node_id), Some(Node::Group(_))) {
        append_scaled_group_children(doc, node_id, sx, sy, &mut commands);
    }
    commands.push(EditorCommand::SetNodeTransform {
        node_id,
        x: new_x,
        y: new_y,
        width: safe_size.0,
        height: safe_size.1,
        rotation_deg: pose.rotation_deg,
    });
    commands
}

/// Plans atomic Inspector transform commands for `node_id`, changing ONLY fields passed as `Some`
/// so untouched values preserve exact sub-pixel precision. When `width` or `height` changes on a
/// `GroupNode`, child nodes scale identically to canvas resize handles before updating the group.
#[must_use]
pub fn build_inspector_transform_commands(
    doc: &Document,
    node_id: NodeId,
    x: Option<f64>,
    y: Option<f64>,
    width: Option<f64>,
    height: Option<f64>,
    rotation_deg: Option<f64>,
) -> Vec<EditorCommand> {
    let Some(pose) = doc.node_pose(node_id) else {
        return Vec::new();
    };
    if matches!(doc.nodes.get(&node_id), Some(Node::Page(_)) | None)
        || doc.is_effectively_locked(node_id)
    {
        return Vec::new();
    }

    let next_x = x.unwrap_or(pose.x);
    let next_y = y.unwrap_or(pose.y);
    let next_w = width.unwrap_or(pose.width).max(MIN_RECT_SIZE);
    let next_h = height.unwrap_or(pose.height).max(MIN_RECT_SIZE);
    let next_rot = rotation_deg.map_or(pose.rotation_deg, normalize_angle_deg);

    if ![next_x, next_y, next_w, next_h, next_rot]
        .iter()
        .all(|v| v.is_finite())
    {
        return Vec::new();
    }

    let mut commands = Vec::new();
    let size_changed = (next_w - pose.width).abs() > 1e-12 || (next_h - pose.height).abs() > 1e-12;
    if size_changed && matches!(doc.nodes.get(&node_id), Some(Node::Group(_))) {
        let sx = next_w / pose.width.max(1e-9);
        let sy = next_h / pose.height.max(1e-9);
        append_scaled_group_children(doc, node_id, sx, sy, &mut commands);
    }

    commands.push(EditorCommand::SetNodeTransform {
        node_id,
        x: next_x,
        y: next_y,
        width: next_w,
        height: next_h,
        rotation_deg: next_rot,
    });
    commands
}

/// Builds `SetNodeTransform` commands to scale `roots` cleanly from `start_aabb` into `new_aabb`.
#[must_use]
pub fn build_resize_multi_commands(
    doc: &Document,
    roots: &[NodeId],
    start_aabb: Rect,
    new_aabb: Rect,
) -> Vec<EditorCommand> {
    let sw = start_aabb.width().max(1e-9);
    let sh = start_aabb.height().max(1e-9);
    let sx = new_aabb.width() / sw;
    let sy = new_aabb.height() / sh;

    let mut commands = Vec::new();
    for &id in roots {
        let Some(pose) = doc.node_pose(id) else {
            continue;
        };
        let Ok(world) = doc.world_transform(id) else {
            continue;
        };
        let Ok(parent_world) = doc.parent_world_transform(id) else {
            continue;
        };

        let old_world_center = world * Point::new(pose.width * 0.5, pose.height * 0.5);
        let new_world_center = Point::new(
            new_aabb.x0 + (old_world_center.x - start_aabb.x0) * sx,
            new_aabb.y0 + (old_world_center.y - start_aabb.y0) * sy,
        );
        let new_parent_center = parent_world.inverse() * new_world_center;

        let [a, b, _, _, _, _] = world.as_coeffs();
        let world_rot = b.atan2(a).to_degrees();
        let quarter_turns = (world_rot.rem_euclid(180.0) - 90.0).abs() < 1e-4;
        let (child_sx, child_sy) = if quarter_turns { (sy, sx) } else { (sx, sy) };

        let new_w = (pose.width * child_sx).max(MIN_RECT_SIZE);
        let new_h = (pose.height * child_sy).max(MIN_RECT_SIZE);
        let new_x = new_parent_center.x - new_w * 0.5;
        let new_y = new_parent_center.y - new_h * 0.5;

        if matches!(doc.nodes.get(&id), Some(Node::Group(_))) {
            append_scaled_group_children(doc, id, child_sx, child_sy, &mut commands);
        }
        commands.push(EditorCommand::SetNodeTransform {
            node_id: id,
            x: new_x,
            y: new_y,
            width: new_w,
            height: new_h,
            rotation_deg: pose.rotation_deg,
        });
    }
    commands
}

fn append_scaled_group_children(
    doc: &Document,
    group_id: NodeId,
    sx: f64,
    sy: f64,
    out: &mut Vec<EditorCommand>,
) {
    // Generalizes over containers (1.5b): group scaling recurses through
    // Frame children as well, scaling their descendants in frame-local
    // space, so contents track the frame's scaled geometry.
    let Some(children) = doc.nodes.get(&group_id).and_then(Node::children) else {
        return;
    };
    for &cid in children {
        let Some(pose) = doc.node_pose(cid) else {
            continue;
        };
        let quarter_turns = (pose.rotation_deg.rem_euclid(180.0) - 90.0).abs() < 1e-4;
        let (csx, csy) = if quarter_turns { (sy, sx) } else { (sx, sy) };
        let new_w = (pose.width * csx).max(MIN_RECT_SIZE);
        let new_h = (pose.height * csy).max(MIN_RECT_SIZE);
        let cx = pose.x + pose.width * 0.5;
        let cy = pose.y + pose.height * 0.5;
        let new_x = cx * sx - new_w * 0.5;
        let new_y = cy * sy - new_h * 0.5;

        if matches!(doc.nodes.get(&cid), Some(Node::Group(_) | Node::Frame(_))) {
            append_scaled_group_children(doc, cid, csx, csy, out);
        }
        out.push(EditorCommand::SetNodeTransform {
            node_id: cid,
            x: new_x,
            y: new_y,
            width: new_w,
            height: new_h,
            rotation_deg: pose.rotation_deg,
        });
    }
}

/// Builds `SetNodeTransform` commands to rotate `roots` by `delta_deg` clockwise around `pivot_doc`.
/// When rotating a single node around its own center, `(x, y, width, height)` stay invariant.
#[must_use]
pub fn build_rotate_nodes_commands(
    doc: &Document,
    roots: &[NodeId],
    pivot_doc: Point,
    delta_deg: f64,
) -> Vec<EditorCommand> {
    if roots.len() == 1 {
        let id = roots[0];
        let Some(pose) = doc.node_pose(id) else {
            return Vec::new();
        };
        return vec![EditorCommand::SetNodeTransform {
            node_id: id,
            x: pose.x,
            y: pose.y,
            width: pose.width,
            height: pose.height,
            rotation_deg: normalize_angle_deg(pose.rotation_deg + delta_deg),
        }];
    }

    let rot = Affine::translate((pivot_doc.x, pivot_doc.y))
        * Affine::rotate(delta_deg.to_radians())
        * Affine::translate((-pivot_doc.x, -pivot_doc.y));

    let mut commands = Vec::with_capacity(roots.len());
    for &id in roots {
        let Some(pose) = doc.node_pose(id) else {
            continue;
        };
        let Ok(old_world) = doc.world_transform(id) else {
            continue;
        };
        let Ok(parent_world) = doc.parent_world_transform(id) else {
            continue;
        };
        let new_local = parent_world.inverse() * rot * old_world;
        let (nx, ny, nrot) = recover_local_pose(new_local, pose.width, pose.height);
        commands.push(EditorCommand::SetNodeTransform {
            node_id: id,
            x: nx,
            y: ny,
            width: pose.width,
            height: pose.height,
            rotation_deg: nrot,
        });
    }
    commands
}

/// Hard bounds for transient Inspector preview input (S17). The byte cap
/// applies before parsing; the count cap after. Inspector previews are
/// small by construction (one selection's fill/transform edits).
pub const MAX_PREVIEW_COMMANDS_JSON_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_PREVIEW_COMMANDS: usize = 256;

/// Byte-length admission for preview JSON, checked before parsing.
pub fn check_preview_json_len(len: usize) -> Result<(), CoreError> {
    if len > MAX_PREVIEW_COMMANDS_JSON_BYTES {
        return Err(CoreError::InvalidDocument(format!(
            "preview commands JSON exceeds the maximum size of {MAX_PREVIEW_COMMANDS_JSON_BYTES} bytes"
        )));
    }
    Ok(())
}

/// Allowlist + identifier/geometry validation for transient previews.
/// Only the four variants `apply_preview_commands` implements are
/// accepted; structural/mutation commands are rejected. Geometry must
/// be finite, at least `MIN_RECT_SIZE`, and within the supported
/// magnitude envelope. Pure and host-testable; the WASM boundary maps
/// these typed errors to JS values.
pub fn validate_preview_commands(
    doc: &Document,
    commands: &[EditorCommand],
) -> Result<(), CoreError> {
    if commands.len() > MAX_PREVIEW_COMMANDS {
        return Err(CoreError::InvalidDocument(format!(
            "preview command count {} exceeds the maximum of {MAX_PREVIEW_COMMANDS}",
            commands.len()
        )));
    }
    for command in commands {
        match command {
            EditorCommand::SetNodeTransform {
                node_id,
                x,
                y,
                width,
                height,
                rotation_deg,
            } => {
                if !doc.nodes.contains_key(node_id) {
                    return Err(CoreError::NodeNotFound(*node_id));
                }
                if ![*x, *y, *width, *height, *rotation_deg]
                    .iter()
                    .all(|v| v.is_finite())
                {
                    return Err(CoreError::InvalidGeometry {
                        node_id: *node_id,
                        reason: "preview geometry must be finite".to_string(),
                    });
                }
                if *width < MIN_RECT_SIZE || *height < MIN_RECT_SIZE {
                    return Err(CoreError::InvalidGeometry {
                        node_id: *node_id,
                        reason: "preview dimensions below minimum size".to_string(),
                    });
                }
                if [*x, *y, *width, *height]
                    .iter()
                    .any(|v| v.abs() > MAX_GEOMETRY_MAGNITUDE)
                {
                    return Err(CoreError::InvalidGeometry {
                        node_id: *node_id,
                        reason: "preview geometry exceeds supported magnitude".to_string(),
                    });
                }
            }
            EditorCommand::SetFill { node_ids, .. } | EditorCommand::ClearFill { node_ids } => {
                for node_id in node_ids {
                    if !doc.nodes.contains_key(node_id) {
                        return Err(CoreError::NodeNotFound(*node_id));
                    }
                }
            }
            EditorCommand::ResizePage {
                page_id,
                width,
                height,
            } => {
                if !matches!(doc.nodes.get(page_id), Some(Node::Page(_))) {
                    return Err(CoreError::NotAPage(*page_id));
                }
                if !width.is_finite()
                    || !height.is_finite()
                    || *width < MIN_RECT_SIZE
                    || *height < MIN_RECT_SIZE
                    || width.abs() > MAX_GEOMETRY_MAGNITUDE
                    || height.abs() > MAX_GEOMETRY_MAGNITUDE
                {
                    return Err(CoreError::InvalidGeometry {
                        node_id: *page_id,
                        reason: "preview page dimensions invalid".to_string(),
                    });
                }
            }
            _ => {
                return Err(CoreError::InvalidDocument(
                    "preview command not allowed: only SetNodeTransform, SetFill, \
                     ClearFill and ResizePage may be previewed"
                        .to_string(),
                ));
            }
        }
    }
    Ok(())
}

/// Applies transient Inspector/interaction preview commands (`SetNodeTransform`, `SetFill`,
/// `ClearFill`, `ResizePage`) onto a transient preview `Document` without touching revision or history.
pub fn apply_preview_commands(doc: &mut Document, commands: &[EditorCommand]) {
    for cmd in commands {
        match cmd {
            EditorCommand::SetNodeTransform {
                node_id,
                x,
                y,
                width,
                height,
                rotation_deg,
            } => {
                if ![*x, *y, *width, *height, *rotation_deg]
                    .iter()
                    .all(|v| v.is_finite())
                    || *width < MIN_RECT_SIZE
                    || *height < MIN_RECT_SIZE
                {
                    continue;
                }
                match doc.nodes.get_mut(node_id) {
                    Some(Node::Rect(r)) => {
                        r.x = *x;
                        r.y = *y;
                        r.width = *width;
                        r.height = *height;
                        r.rotation_deg = normalize_angle_deg(*rotation_deg);
                    }
                    Some(Node::Frame(f)) => {
                        f.x = *x;
                        f.y = *y;
                        f.width = *width;
                        f.height = *height;
                        f.rotation_deg = normalize_angle_deg(*rotation_deg);
                    }
                    Some(Node::Group(g)) => {
                        g.x = *x;
                        g.y = *y;
                        g.width = *width;
                        g.height = *height;
                        g.rotation_deg = normalize_angle_deg(*rotation_deg);
                    }
                    _ => {}
                }
            }
            EditorCommand::SetFill { node_ids, fill } => {
                for &node_id in node_ids {
                    let is_page = matches!(doc.nodes.get(&node_id), Some(Node::Page(_)));
                    if !is_page && doc.is_effectively_locked(node_id) {
                        continue;
                    }
                    match doc.nodes.get_mut(&node_id) {
                        Some(Node::Rect(rect)) => rect.fill = *fill,
                        Some(Node::Frame(frame)) => frame.fill = Some(*fill),
                        Some(Node::Page(page)) => page.background = *fill,
                        Some(Node::Group(_)) | None => {}
                    }
                }
            }
            EditorCommand::ClearFill { node_ids } => {
                for &node_id in node_ids {
                    if doc.is_effectively_locked(node_id) {
                        continue;
                    }
                    if let Some(Node::Frame(frame)) = doc.nodes.get_mut(&node_id) {
                        frame.fill = None;
                    }
                }
            }
            EditorCommand::ResizePage {
                page_id,
                width,
                height,
            } => {
                if !width.is_finite()
                    || !height.is_finite()
                    || *width < MIN_RECT_SIZE
                    || *height < MIN_RECT_SIZE
                {
                    continue;
                }
                if let Some(Node::Page(page)) = doc.nodes.get_mut(page_id) {
                    page.width = *width;
                    page.height = *height;
                }
            }
            _ => {}
        }
    }
}

/// Computes local `(dx, dy)` and target pose for single-node resize clamped at `MIN_RECT_SIZE`.
#[must_use]
pub fn solve_single_obb_resize(
    pose: NodePose,
    parent_world: Affine,
    handle_frac: (f64, f64),
    doc_pt: Point,
    keep_aspect: bool,
    from_center: bool,
) -> ((f64, f64), (f64, f64)) {
    let anchor_frac = if from_center {
        (0.5, 0.5)
    } else {
        (
            if (handle_frac.0 - 0.5).abs() < 1e-6 {
                0.5
            } else {
                1.0 - handle_frac.0
            },
            if (handle_frac.1 - 0.5).abs() < 1e-6 {
                0.5
            } else {
                1.0 - handle_frac.1
            },
        )
    };

    let p_pt = parent_world.inverse() * doc_pt;
    let old_local =
        crate::math::local_affine(pose.x, pose.y, pose.width, pose.height, pose.rotation_deg);
    let anchor_parent =
        old_local * Point::new(anchor_frac.0 * pose.width, anchor_frac.1 * pose.height);

    let theta = pose.rotation_deg.to_radians();
    let (sin_t, cos_t) = theta.sin_cos();
    let delta = p_pt - anchor_parent;
    let local_dx = delta.x * cos_t + delta.y * sin_t;
    let local_dy = -delta.x * sin_t + delta.y * cos_t;

    let scale_factor = if from_center { 2.0 } else { 1.0 };

    let mut raw_w = if handle_frac.0 > 0.75 {
        local_dx * scale_factor
    } else if handle_frac.0 < 0.25 {
        -local_dx * scale_factor
    } else {
        pose.width
    };
    let mut raw_h = if handle_frac.1 > 0.75 {
        local_dy * scale_factor
    } else if handle_frac.1 < 0.25 {
        -local_dy * scale_factor
    } else {
        pose.height
    };

    raw_w = raw_w.max(MIN_RECT_SIZE);
    raw_h = raw_h.max(MIN_RECT_SIZE);

    if keep_aspect {
        let aspect = pose.width / pose.height.max(1e-9);
        if (handle_frac.0 - 0.5).abs() > 1e-6 && (handle_frac.1 - 0.5).abs() > 1e-6 {
            let sx = raw_w / pose.width.max(1e-9);
            let sy = raw_h / pose.height.max(1e-9);
            let min_scale =
                (MIN_RECT_SIZE / pose.width.max(1e-9)).max(MIN_RECT_SIZE / pose.height.max(1e-9));
            let s = sx.max(sy).max(min_scale);
            raw_w = pose.width * s;
            raw_h = pose.height * s;
        } else if (handle_frac.0 - 0.5).abs() > 1e-6 {
            let min_w = (MIN_RECT_SIZE * aspect).max(MIN_RECT_SIZE);
            raw_w = raw_w.max(min_w);
            raw_h = (raw_w / aspect).max(MIN_RECT_SIZE);
        } else if (handle_frac.1 - 0.5).abs() > 1e-6 {
            let min_h = (MIN_RECT_SIZE / aspect.max(1e-9)).max(MIN_RECT_SIZE);
            raw_h = raw_h.max(min_h);
            raw_w = (raw_h * aspect).max(MIN_RECT_SIZE);
        }
    }

    (anchor_frac, (raw_w, raw_h))
}

/// Plans atomic commands (`ReparentNodes` if mixed parents, then `CreateGroup`) to group `>= 1`
/// unlocked selected roots in one undoable transaction, preserving world poses and layer order.
#[must_use]
pub fn build_group_selection_commands(
    doc: &Document,
    active_page: NodeId,
    selection: &[NodeId],
) -> (Vec<EditorCommand>, Option<NodeId>) {
    let roots = movable_selected_roots(doc, active_page, selection);
    if roots.is_empty() {
        return (Vec::new(), None);
    }

    let Some(first_parent) = doc.parent_of(roots[0]) else {
        return (Vec::new(), None);
    };
    let same_parent = roots
        .iter()
        .all(|&id| doc.parent_of(id) == Some(first_parent));

    let target_parent = if same_parent {
        first_parent
    } else {
        lowest_common_unlocked_container(doc, active_page, &roots)
    };

    let mut commands = Vec::new();
    if !same_parent {
        let needs_reparent: Vec<NodeId> = roots
            .iter()
            .copied()
            .filter(|&id| doc.parent_of(id) != Some(target_parent))
            .collect();
        if !needs_reparent.is_empty() {
            commands.push(EditorCommand::ReparentNodes {
                node_ids: needs_reparent,
                new_parent_id: target_parent,
                index: None,
            });
        }
    }

    let group_id = NodeId::new();
    commands.push(EditorCommand::CreateGroup {
        id: group_id,
        parent_id: target_parent,
        name: None,
        child_ids: roots,
    });
    (commands, Some(group_id))
}

/// Plans `Ungroup` commands for all unlocked selected `GroupNode` roots on `active_page`,
/// returning the commands and the ordered child IDs that will become top-level siblings.
#[must_use]
pub fn build_ungroup_selection_commands(
    doc: &Document,
    active_page: NodeId,
    selection: &[NodeId],
) -> (Vec<EditorCommand>, Vec<NodeId>) {
    let roots = movable_selected_roots(doc, active_page, selection);
    let mut commands = Vec::new();
    let mut released_children = Vec::new();
    for id in roots {
        if let Some(Node::Group(group)) = doc.nodes.get(&id) {
            released_children.extend_from_slice(&group.children);
            commands.push(EditorCommand::Ungroup { group_id: id });
        }
    }
    (commands, released_children)
}

fn lowest_common_unlocked_container(
    doc: &Document,
    active_page: NodeId,
    roots: &[NodeId],
) -> NodeId {
    let Some(first) = roots.first().copied() else {
        return active_page;
    };
    let mut candidate = doc.parent_of(first);
    let mut visited = HashSet::new();
    while let Some(cid) = candidate {
        if !visited.insert(cid) {
            break;
        }
        if cid == active_page {
            return active_page;
        }
        let all_inside = roots.iter().all(|&rid| doc.is_descendant_of(cid, rid));
        let is_valid_container = matches!(
            doc.nodes.get(&cid),
            Some(Node::Page(_) | Node::Frame(_) | Node::Group(_))
        ) && !doc.is_effectively_locked(cid);
        if all_inside && is_valid_container && !roots.contains(&cid) {
            return cid;
        }
        candidate = doc.parent_of(cid);
    }
    active_page
}
