//! Parameterized shape nodes, appearance specs, deterministic outline
//! generation, and shape hit-testing (M03a PR1).
//!
//! This module is the single authoritative geometry implementation for
//! rect/ellipse/polygon/star nodes: renderers and hit-testing both
//! consume [`outline`] paths derived here, never frontend geometry.
//! `RectNode` also lives here (re-exported from `model`) so new shape
//! responsibilities do not grow `model.rs` past the file-size ratchet.

use kurbo::{Affine, BezPath, Ellipse, Point, Rect, RoundedRect, Shape, Stroke};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::error::CoreError;
use crate::math::local_affine;
use crate::model::{Document, Node, NodeId, PageSurface, RgbaColor};

/// Minimum polygon side count.
pub const MIN_POLYGON_SIDES: u32 = 3;
/// Maximum polygon side count.
pub const MAX_POLYGON_SIDES: u32 = 64;
/// Minimum star point count.
pub const MIN_STAR_POINTS: u32 = 2;
/// Maximum star point count.
pub const MAX_STAR_POINTS: u32 = 64;
/// Maximum dash-pattern entries.
pub const MAX_STROKE_DASHES: usize = 64;
/// Fixed miter limit for all stroke expansion (render + hit-test).
/// Bounds derived stroke geometry for acute joins.
pub const STROKE_MITER_LIMIT: f64 = 4.0;
/// Fixed flattening tolerance for outline generation (local units).
pub const OUTLINE_TOLERANCE: f64 = 0.1;

#[must_use]
pub fn default_opacity() -> f64 {
    1.0
}

#[must_use]
pub fn default_polygon_sides() -> u32 {
    6
}

#[must_use]
pub fn default_star_points() -> u32 {
    5
}

#[must_use]
pub fn default_star_inner_ratio() -> f64 {
    0.5
}

/// Stroke line-cap style.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StrokeCap {
    Butt,
    Round,
    Square,
}

/// Stroke line-join style.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StrokeJoin {
    Miter,
    Round,
    Bevel,
}

/// Stroke paint for a shape node. `None` on the node means no stroke.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct StrokeSpec {
    pub color: RgbaColor,
    pub width: f64,
    #[serde(default)]
    pub cap: StrokeCap,
    #[serde(default)]
    pub join: StrokeJoin,
    #[serde(default)]
    pub dashes: Vec<f64>,
}

impl Default for StrokeCap {
    fn default() -> Self {
        Self::Butt
    }
}

impl Default for StrokeJoin {
    fn default() -> Self {
        Self::Round
    }
}

fn invalid(message: String) -> CoreError {
    CoreError::InvalidDocument(message)
}

/// Validates a stroke spec: width finite in `(0, 1e15]`; dashes at most
/// 64 entries, each finite in `(0, 1e15]`, even length (alternating
/// on/off starting on), with positive total length.
pub fn validate_stroke_spec(spec: &StrokeSpec) -> Result<(), CoreError> {
    if !spec.width.is_finite() || spec.width <= 0.0 || spec.width > 1e15 {
        return Err(invalid(format!(
            "stroke width must be finite and in (0, 1e15], got {}",
            spec.width
        )));
    }
    if spec.dashes.len() > MAX_STROKE_DASHES {
        return Err(invalid(format!(
            "stroke dash pattern has {} entries; maximum is {MAX_STROKE_DASHES}",
            spec.dashes.len()
        )));
    }
    if spec.dashes.len() % 2 != 0 {
        return Err(invalid(
            "stroke dash pattern must have an even number of entries".to_string(),
        ));
    }
    let mut total = 0.0;
    for dash in &spec.dashes {
        if !dash.is_finite() || *dash <= 0.0 || *dash > 1e15 {
            return Err(invalid(format!(
                "stroke dash lengths must be finite and in (0, 1e15], got {dash}"
            )));
        }
        total += dash;
    }
    if !spec.dashes.is_empty() && total <= 0.0 {
        return Err(invalid(
            "stroke dash pattern total length must be positive".to_string(),
        ));
    }
    Ok(())
}

/// Validates normalized node opacity: finite `[0, 1]`.
pub fn validate_opacity(opacity: f64) -> Result<(), CoreError> {
    if !opacity.is_finite() || !(0.0..=1.0).contains(&opacity) {
        return Err(invalid(format!(
            "opacity must be finite and in [0, 1], got {opacity}"
        )));
    }
    Ok(())
}

/// Validates corner radii values: each finite and non-negative.
/// (Clamping to `min(w,h)/2` happens at the command boundary and in
/// outline generation; persisted values outside that range are
/// clamped at paint time, never silently rewritten here.)
pub fn validate_corner_radius(radius: f64) -> Result<(), CoreError> {
    if !radius.is_finite() || radius < 0.0 {
        return Err(invalid(format!(
            "corner radius must be finite and non-negative, got {radius}"
        )));
    }
    Ok(())
}

/// Validates the shared appearance triple for a shape node.
pub fn validate_shape_appearance(
    stroke: &Option<StrokeSpec>,
    opacity: f64,
) -> Result<(), CoreError> {
    if let Some(spec) = stroke {
        validate_stroke_spec(spec)?;
    }
    validate_opacity(opacity)
}

/// Effective painted alpha byte for a paint color under node opacity:
/// `round((paint.a / 255) * opacity * 255)`, clamped to `[0, 255]`.
/// Stored paint alphas are never rewritten by opacity.
#[must_use]
pub fn effective_alpha(paint_alpha: u8, opacity: f64) -> u8 {
    let scaled = (f64::from(paint_alpha) / 255.0 * opacity * 255.0).round();
    scaled.clamp(0.0, 255.0) as u8
}

macro_rules! pose_impl {
    ($ty:ty) => {
        impl $ty {
            #[must_use]
            pub fn local_rect(&self) -> Rect {
                Rect::new(0.0, 0.0, self.width, self.height)
            }

            #[must_use]
            pub fn local_affine(&self) -> Affine {
                local_affine(self.x, self.y, self.width, self.height, self.rotation_deg)
            }
        }
    };
}

/// Axis-aligned rectangle with optional rounded corners, fill, stroke,
/// and per-node opacity.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RectNode {
    pub id: NodeId,
    pub name: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    #[serde(default)]
    pub rotation_deg: f64,
    /// `None` = fill disabled. Pre-v4 scenes deserialize to `Some`.
    #[serde(default)]
    pub fill: Option<RgbaColor>,
    #[serde(default)]
    pub stroke: Option<StrokeSpec>,
    #[serde(default = "default_opacity")]
    pub opacity: f64,
    /// Corner radii in TL, TR, BR, BL order.
    #[serde(default)]
    pub corner_radii: [f64; 4],
    #[serde(default = "default_true")]
    pub visible: bool,
    #[serde(default)]
    pub locked: bool,
}

fn default_true() -> bool {
    true
}

impl RectNode {
    #[must_use]
    pub fn to_kurbo_rect(&self) -> Rect {
        Rect::new(self.x, self.y, self.x + self.width, self.y + self.height)
    }

    #[must_use]
    pub fn contains_point(&self, parent_x: f64, parent_y: f64) -> bool {
        let local_pt = self.local_affine().inverse() * Point::new(parent_x, parent_y);
        shape_hit_test(
            &rect_outline(self),
            self.fill.is_some(),
            self.stroke.as_ref(),
            self.opacity,
            local_pt,
        )
    }
}

pose_impl!(RectNode);

/// Ellipse (circle when `width == height`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct EllipseNode {
    pub id: NodeId,
    pub name: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    #[serde(default)]
    pub rotation_deg: f64,
    #[serde(default)]
    pub fill: Option<RgbaColor>,
    #[serde(default)]
    pub stroke: Option<StrokeSpec>,
    #[serde(default = "default_opacity")]
    pub opacity: f64,
    #[serde(default = "default_true")]
    pub visible: bool,
    #[serde(default)]
    pub locked: bool,
}

pose_impl!(EllipseNode);

/// Regular polygon inscribed in the pose box.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PolygonNode {
    pub id: NodeId,
    pub name: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    #[serde(default)]
    pub rotation_deg: f64,
    #[serde(default = "default_polygon_sides")]
    pub sides: u32,
    #[serde(default)]
    pub corner_radius: f64,
    #[serde(default)]
    pub fill: Option<RgbaColor>,
    #[serde(default)]
    pub stroke: Option<StrokeSpec>,
    #[serde(default = "default_opacity")]
    pub opacity: f64,
    #[serde(default = "default_true")]
    pub visible: bool,
    #[serde(default)]
    pub locked: bool,
}

pose_impl!(PolygonNode);

/// Star polygon alternating outer/inner vertices inscribed in the pose box.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct StarNode {
    pub id: NodeId,
    pub name: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    #[serde(default)]
    pub rotation_deg: f64,
    #[serde(default = "default_star_points")]
    pub points: u32,
    #[serde(default = "default_star_inner_ratio")]
    pub inner_ratio: f64,
    #[serde(default)]
    pub corner_radius: f64,
    #[serde(default)]
    pub fill: Option<RgbaColor>,
    #[serde(default)]
    pub stroke: Option<StrokeSpec>,
    #[serde(default = "default_opacity")]
    pub opacity: f64,
    #[serde(default = "default_true")]
    pub visible: bool,
    #[serde(default)]
    pub locked: bool,
}

pose_impl!(StarNode);

/// Validates polygon parameters (bounds are checked before any geometry
/// is constructed from them).
pub fn validate_polygon_params(sides: u32, corner_radius: f64) -> Result<(), CoreError> {
    if !(MIN_POLYGON_SIDES..=MAX_POLYGON_SIDES).contains(&sides) {
        return Err(invalid(format!(
            "polygon sides must be in {MIN_POLYGON_SIDES}..={MAX_POLYGON_SIDES}, got {sides}"
        )));
    }
    validate_corner_radius(corner_radius)
}

/// Validates star parameters.
pub fn validate_star_params(
    points: u32,
    inner_ratio: f64,
    corner_radius: f64,
) -> Result<(), CoreError> {
    if !(MIN_STAR_POINTS..=MAX_STAR_POINTS).contains(&points) {
        return Err(invalid(format!(
            "star points must be in {MIN_STAR_POINTS}..={MAX_STAR_POINTS}, got {points}"
        )));
    }
    if !inner_ratio.is_finite() || inner_ratio <= 0.0 || inner_ratio >= 1.0 {
        return Err(invalid(format!(
            "star inner ratio must be finite and in (0, 1), got {inner_ratio}"
        )));
    }
    validate_corner_radius(corner_radius)
}

fn clamp_radii(radii: [f64; 4], width: f64, height: f64) -> [f64; 4] {
    let max_r = (width.min(height) / 2.0).max(0.0);
    radii.map(|r| r.clamp(0.0, max_r))
}

/// Rounded-rectangle outline in local coordinates (0,0)-(width,height).
#[must_use]
pub fn rect_outline(rect: &RectNode) -> BezPath {
    let radii = clamp_radii(rect.corner_radii, rect.width, rect.height);
    RoundedRect::from_rect(rect.local_rect(), (radii[0], radii[1], radii[2], radii[3]))
        .to_path(OUTLINE_TOLERANCE)
}

/// Ellipse outline in local coordinates.
#[must_use]
pub fn ellipse_outline(ellipse: &EllipseNode) -> BezPath {
    Ellipse::from_rect(ellipse.local_rect()).to_path(OUTLINE_TOLERANCE)
}

fn rounded_polygon_path(vertices: &[Point], radius: f64) -> BezPath {
    let mut path = BezPath::new();
    let n = vertices.len();
    if n == 0 {
        return path;
    }
    if n == 1 {
        path.move_to(vertices[0]);
        path.close_path();
        return path;
    }
    let edge_len = |a: Point, b: Point| (b - a).hypot();
    if radius <= 0.0 || !radius.is_finite() {
        path.move_to(vertices[0]);
        for &v in &vertices[1..] {
            path.line_to(v);
        }
        path.close_path();
        return path;
    }
    // Per-vertex trim distance clamped by both adjacent edges; the
    // corner is a quadratic Bézier through the vertex. Deterministic
    // for convex and concave (star inner) vertices alike.
    let mut starts: Vec<Point> = Vec::with_capacity(n);
    let mut ends: Vec<Point> = Vec::with_capacity(n);
    for i in 0..n {
        let prev = vertices[(i + n - 1) % n];
        let cur = vertices[i];
        let next = vertices[(i + 1) % n];
        let len_prev = edge_len(prev, cur);
        let len_next = edge_len(cur, next);
        let trim = radius.min(len_prev / 2.0).min(len_next / 2.0);
        let from_prev = if len_prev > 0.0 {
            cur + (prev - cur) * (trim / len_prev)
        } else {
            cur
        };
        let to_next = if len_next > 0.0 {
            cur + (next - cur) * (trim / len_next)
        } else {
            cur
        };
        starts.push(from_prev);
        ends.push(to_next);
    }
    path.move_to(starts[0]);
    for i in 0..n {
        let next_i = (i + 1) % n;
        path.line_to(starts[i].clone());
        path.quad_to(vertices[i], ends[i].clone());
        // ends[i] connects straight to starts[next] along the edge:
        let _ = next_i;
    }
    path.close_path();
    path
}

fn inscribed_vertices(
    width: f64,
    height: f64,
    count: usize,
    inner_ratio: Option<f64>,
) -> Vec<Point> {
    let cx = width / 2.0;
    let cy = height / 2.0;
    let rx = width / 2.0;
    let ry = height / 2.0;
    let total = inner_ratio.map_or(count, |_| count * 2);
    let mut points = Vec::with_capacity(total);
    for i in 0..total {
        let angle =
            -std::f64::consts::FRAC_PI_2 + (2.0 * std::f64::consts::PI * i as f64) / total as f64;
        let scale = match inner_ratio {
            Some(ratio) if i % 2 == 1 => ratio,
            _ => 1.0,
        };
        points.push(Point::new(
            cx + angle.cos() * rx * scale,
            cy + angle.sin() * ry * scale,
        ));
    }
    points
}

/// Regular-polygon outline in local coordinates. Invalid side counts
/// are rejected by validation before this is called with user data;
/// defensively, fewer than 3 sides yields an empty path.
#[must_use]
pub fn polygon_outline(polygon: &PolygonNode) -> BezPath {
    if polygon.sides < MIN_POLYGON_SIDES {
        return BezPath::new();
    }
    let vertices = inscribed_vertices(polygon.width, polygon.height, polygon.sides as usize, None);
    rounded_polygon_path(&vertices, polygon.corner_radius)
}

/// Star outline in local coordinates.
#[must_use]
pub fn star_outline(star: &StarNode) -> BezPath {
    if star.points < MIN_STAR_POINTS
        || !star.inner_ratio.is_finite()
        || star.inner_ratio <= 0.0
        || star.inner_ratio >= 1.0
    {
        return BezPath::new();
    }
    let vertices = inscribed_vertices(
        star.width,
        star.height,
        star.points as usize,
        Some(star.inner_ratio),
    );
    rounded_polygon_path(&vertices, star.corner_radius)
}

/// Converts a validated spec to a kurbo stroke with pinned miter limit
/// and dash pattern (offset 0, pattern in authored order).
#[must_use]
pub fn kurbo_stroke(spec: &StrokeSpec) -> Stroke {
    let mut stroke = Stroke::new(spec.width)
        .with_caps(match spec.cap {
            StrokeCap::Butt => kurbo::Cap::Butt,
            StrokeCap::Round => kurbo::Cap::Round,
            StrokeCap::Square => kurbo::Cap::Square,
        })
        .with_join(match spec.join {
            StrokeJoin::Miter => kurbo::Join::Miter,
            StrokeJoin::Round => kurbo::Join::Round,
            StrokeJoin::Bevel => kurbo::Join::Bevel,
        })
        .with_miter_limit(STROKE_MITER_LIMIT);
    if !spec.dashes.is_empty() {
        stroke = stroke.with_dashes(0.0, spec.dashes.iter().copied());
    }
    stroke
}

/// Stroke-region hit test: point is inside the stroked outline of
/// `outline` under `spec` (dashes honored via kurbo stroke expansion).
#[must_use]
pub fn stroke_hit_test(outline: &BezPath, spec: &StrokeSpec, pt: Point) -> bool {
    let stroked = kurbo::stroke(
        outline.clone(),
        &kurbo_stroke(spec),
        &kurbo::StrokeOpts::default(),
        OUTLINE_TOLERANCE,
    );
    stroked.winding(pt) != 0
}

/// Parent-local pose values `(x, y, width, height, rotation_deg)` for
/// posed nodes (Rect/Frame/Group/Ellipse/Polygon/Star); `None` for Page.
#[must_use]
pub fn node_pose_values(node: &crate::model::Node) -> Option<(f64, f64, f64, f64, f64)> {
    use crate::model::Node;
    match node {
        Node::Rect(r) => Some((r.x, r.y, r.width, r.height, r.rotation_deg)),
        Node::Ellipse(e) => Some((e.x, e.y, e.width, e.height, e.rotation_deg)),
        Node::Polygon(p) => Some((p.x, p.y, p.width, p.height, p.rotation_deg)),
        Node::Star(s) => Some((s.x, s.y, s.width, s.height, s.rotation_deg)),
        Node::Frame(f) => Some((f.x, f.y, f.width, f.height, f.rotation_deg)),
        Node::Group(g) => Some((g.x, g.y, g.width, g.height, g.rotation_deg)),
        Node::Page(_) => None,
    }
}

impl crate::model::Node {
    /// Sets the fill of a fillable node (Rect/Ellipse/Polygon/Star/Frame);
    /// no-op for Page/Group.
    pub fn set_fill_option(&mut self, fill: Option<RgbaColor>) {
        use crate::model::Node;
        match self {
            Node::Rect(r) => r.fill = fill,
            Node::Ellipse(e) => e.fill = fill,
            Node::Polygon(p) => p.fill = fill,
            Node::Star(s) => s.fill = fill,
            Node::Frame(f) => f.fill = fill,
            Node::Page(_) | Node::Group(_) => {}
        }
    }

    /// Sets visibility on kinds that carry it; returns whether applied.
    pub fn set_visible(&mut self, visible: bool) -> bool {
        use crate::model::Node;
        match self {
            Node::Rect(r) => r.visible = visible,
            Node::Ellipse(e) => e.visible = visible,
            Node::Polygon(p) => p.visible = visible,
            Node::Star(s) => s.visible = visible,
            Node::Frame(f) => f.visible = visible,
            Node::Group(g) => g.visible = visible,
            Node::Page(_) => return false,
        }
        true
    }

    /// Sets locked on kinds that carry it; returns whether applied.
    pub fn set_locked(&mut self, locked: bool) -> bool {
        use crate::model::Node;
        match self {
            Node::Rect(r) => r.locked = locked,
            Node::Ellipse(e) => e.locked = locked,
            Node::Polygon(p) => p.locked = locked,
            Node::Star(s) => s.locked = locked,
            Node::Frame(f) => f.locked = locked,
            Node::Group(g) => g.locked = locked,
            Node::Page(_) => return false,
        }
        true
    }

    #[must_use]
    pub fn name_mut(&mut self) -> Option<&mut String> {
        use crate::model::Node;
        match self {
            Node::Page(p) => Some(&mut p.name),
            Node::Frame(f) => Some(&mut f.name),
            Node::Group(g) => Some(&mut g.name),
            Node::Rect(r) => Some(&mut r.name),
            Node::Ellipse(e) => Some(&mut e.name),
            Node::Polygon(p) => Some(&mut p.name),
            Node::Star(s) => Some(&mut s.name),
        }
    }

    pub fn set_id(&mut self, id: NodeId) {
        use crate::model::Node;
        match self {
            Node::Page(p) => p.id = id,
            Node::Frame(f) => f.id = id,
            Node::Group(g) => g.id = id,
            Node::Rect(r) => r.id = id,
            Node::Ellipse(e) => e.id = id,
            Node::Polygon(p) => p.id = id,
            Node::Star(s) => s.id = id,
        }
    }
}

/// Builds the leaf `LayerItemView` for a shape node (Rect/Ellipse/
/// Polygon/Star); `None` for container/page kinds.
#[must_use]
pub fn leaf_layer_item_view(
    node: &crate::model::Node,
    parent_id: NodeId,
    index_in_parent: usize,
    depth: usize,
    selected: bool,
    effectively_visible: bool,
    effectively_locked: bool,
) -> Option<crate::session::LayerItemView> {
    use crate::model::Node;
    let (id, name, kind, fill, x, y, width, height, rotation_deg, visible, locked) = match node {
        Node::Rect(r) => (
            r.id,
            &r.name,
            "rectangle",
            r.fill,
            r.x,
            r.y,
            r.width,
            r.height,
            r.rotation_deg,
            r.visible,
            r.locked,
        ),
        Node::Ellipse(e) => (
            e.id,
            &e.name,
            "ellipse",
            e.fill,
            e.x,
            e.y,
            e.width,
            e.height,
            e.rotation_deg,
            e.visible,
            e.locked,
        ),
        Node::Polygon(p) => (
            p.id,
            &p.name,
            "polygon",
            p.fill,
            p.x,
            p.y,
            p.width,
            p.height,
            p.rotation_deg,
            p.visible,
            p.locked,
        ),
        Node::Star(s) => (
            s.id,
            &s.name,
            "star",
            s.fill,
            s.x,
            s.y,
            s.width,
            s.height,
            s.rotation_deg,
            s.visible,
            s.locked,
        ),
        Node::Page(_) | Node::Frame(_) | Node::Group(_) => return None,
    };
    Some(crate::session::LayerItemView {
        id,
        parent_id,
        index_in_parent,
        name: name.clone(),
        kind: kind.to_string(),
        depth,
        has_children: false,
        child_count: 0,
        selected,
        visible,
        effectively_visible,
        locked,
        effectively_locked,
        fill,
        x,
        y,
        width,
        height,
        rotation_deg,
    })
}

/// Unified shape hit test in local coordinates.
/// Zero opacity never hits on canvas (selection remains available via
/// Layers/keyboard). Fill hits on the filled outline regardless of
/// fill alpha; stroke hits on the stroked outline (dashes honored).
#[must_use]
pub fn shape_hit_test(
    outline: &BezPath,
    has_fill: bool,
    stroke: Option<&StrokeSpec>,
    opacity: f64,
    pt: Point,
) -> bool {
    if opacity <= 0.0 {
        return false;
    }
    if has_fill && outline.winding(pt) != 0 {
        return true;
    }
    stroke.is_some_and(|spec| stroke_hit_test(outline, spec, pt))
}

impl Document {
    pub(crate) fn subtree_contains_visible_hit(
        &self,
        node_id: NodeId,
        parent_world: Affine,
        doc_pt: Point,
    ) -> bool {
        let Some(node) = self.nodes.get(&node_id) else {
            return false;
        };
        if !node.is_visible() {
            return false;
        }
        let world = parent_world * node.local_affine();
        match node {
            Node::Rect(r) => {
                let local_pt = world.inverse() * doc_pt;
                crate::shape::shape_hit_test(
                    &crate::shape::rect_outline(r),
                    r.fill.is_some(),
                    r.stroke.as_ref(),
                    r.opacity,
                    local_pt,
                )
            }
            Node::Ellipse(e) => {
                let local_pt = world.inverse() * doc_pt;
                crate::shape::shape_hit_test(
                    &crate::shape::ellipse_outline(e),
                    e.fill.is_some(),
                    e.stroke.as_ref(),
                    e.opacity,
                    local_pt,
                )
            }
            Node::Polygon(p) => {
                let local_pt = world.inverse() * doc_pt;
                crate::shape::shape_hit_test(
                    &crate::shape::polygon_outline(p),
                    p.fill.is_some(),
                    p.stroke.as_ref(),
                    p.opacity,
                    local_pt,
                )
            }
            Node::Star(st) => {
                let local_pt = world.inverse() * doc_pt;
                crate::shape::shape_hit_test(
                    &crate::shape::star_outline(st),
                    st.fill.is_some(),
                    st.stroke.as_ref(),
                    st.opacity,
                    local_pt,
                )
            }
            Node::Frame(f) => {
                let local_pt = world.inverse() * doc_pt;
                let in_frame = f.local_rect().contains(local_pt);
                if f.clip_content && !in_frame {
                    return false;
                }
                if f.fill.is_some() && in_frame {
                    return true;
                }
                f.children
                    .iter()
                    .rev()
                    .any(|&child_id| self.subtree_contains_visible_hit(child_id, world, doc_pt))
            }
            Node::Group(g) => g
                .children
                .iter()
                .rev()
                .any(|&child_id| self.subtree_contains_visible_hit(child_id, world, doc_pt)),
            Node::Page(_) => false,
        }
    }

    /// Top-to-bottom hit test returning the outermost eligible (`visible && !locked`) child in
    /// `scope_id` (`Page`, `Frame`, or `Group`).
    #[must_use]
    pub fn hit_test_scope(&self, scope_id: NodeId, doc_x: f64, doc_y: f64) -> Option<NodeId> {
        let scope_node = self.nodes.get(&scope_id)?;
        let scope_world = self.world_transform(scope_id).ok()?;
        let children = scope_node.children()?;
        let doc_pt = Point::new(doc_x, doc_y);

        if let Node::Frame(frame) = scope_node
            && frame.clip_content
            && !frame.local_rect().contains(scope_world.inverse() * doc_pt)
        {
            return None;
        }

        for &child_id in children.iter().rev() {
            let Some(child) = self.nodes.get(&child_id) else {
                continue;
            };
            if !child.is_visible() || child.is_locked() {
                continue;
            }
            let hit = match child {
                Node::Rect(_) | Node::Ellipse(_) | Node::Polygon(_) | Node::Star(_) => {
                    self.subtree_contains_visible_hit(child_id, scope_world, doc_pt)
                }
                Node::Frame(_) | Node::Group(_) => {
                    self.subtree_contains_visible_hit(child_id, scope_world, doc_pt)
                }
                Node::Page(_) => false,
            };
            if hit {
                return Some(child_id);
            }
        }
        None
    }

    /// Performs top-to-bottom hit testing on the specified `page_id` in page coordinates.
    #[must_use]
    pub fn hit_test_page(&self, page_id: NodeId, doc_x: f64, doc_y: f64) -> Option<NodeId> {
        self.hit_test_scope(page_id, doc_x, doc_y)
    }

    /// Samples the visible rendered surface color beneath `(doc_x, doc_y)` on `page_id`
    /// using local scene geometry and fills (pasteboard `#18181B`, page background, and visible
    /// clipped shapes/frames bottom-to-top).
    #[must_use]
    pub fn sample_surface_color_at(&self, page_id: NodeId, doc_x: f64, doc_y: f64) -> RgbaColor {
        const PASTEBOARD: RgbaColor = RgbaColor::rgb(24, 24, 27);
        let Ok(page) = self.page_node(page_id) else {
            return PASTEBOARD;
        };
        let doc_pt = Point::new(doc_x, doc_y);
        let mut color =
            if page.surface == PageSurface::Infinite || page.to_kurbo_rect().contains(doc_pt) {
                page.background.composite_over(PASTEBOARD)
            } else {
                PASTEBOARD
            };
        for &child_id in &page.children {
            self.composite_surface_color_at(child_id, Affine::IDENTITY, doc_pt, &mut color);
        }
        color
    }

    fn composite_surface_color_at(
        &self,
        node_id: NodeId,
        parent_world: Affine,
        doc_pt: Point,
        color: &mut RgbaColor,
    ) {
        let Some(node) = self.nodes.get(&node_id) else {
            return;
        };
        if !node.is_visible() {
            return;
        }
        let world = parent_world * node.local_affine();
        match node {
            Node::Rect(r) => {
                let local_pt = world.inverse() * doc_pt;
                if r.local_rect().contains(local_pt)
                    && let Some(fill) = r.fill
                {
                    let effective = RgbaColor::rgba(
                        fill.r,
                        fill.g,
                        fill.b,
                        crate::shape::effective_alpha(fill.a, r.opacity),
                    );
                    *color = effective.composite_over(*color);
                }
            }
            Node::Ellipse(e) => {
                let local_pt = world.inverse() * doc_pt;
                if crate::shape::shape_hit_test(
                    &crate::shape::ellipse_outline(e),
                    e.fill.is_some(),
                    e.stroke.as_ref(),
                    e.opacity,
                    local_pt,
                ) && let Some(fill) = e.fill
                {
                    let effective = RgbaColor::rgba(
                        fill.r,
                        fill.g,
                        fill.b,
                        crate::shape::effective_alpha(fill.a, e.opacity),
                    );
                    *color = effective.composite_over(*color);
                }
            }
            Node::Polygon(p) => {
                let local_pt = world.inverse() * doc_pt;
                if crate::shape::shape_hit_test(
                    &crate::shape::polygon_outline(p),
                    p.fill.is_some(),
                    p.stroke.as_ref(),
                    p.opacity,
                    local_pt,
                ) && let Some(fill) = p.fill
                {
                    let effective = RgbaColor::rgba(
                        fill.r,
                        fill.g,
                        fill.b,
                        crate::shape::effective_alpha(fill.a, p.opacity),
                    );
                    *color = effective.composite_over(*color);
                }
            }
            Node::Star(st) => {
                let local_pt = world.inverse() * doc_pt;
                if crate::shape::shape_hit_test(
                    &crate::shape::star_outline(st),
                    st.fill.is_some(),
                    st.stroke.as_ref(),
                    st.opacity,
                    local_pt,
                ) && let Some(fill) = st.fill
                {
                    let effective = RgbaColor::rgba(
                        fill.r,
                        fill.g,
                        fill.b,
                        crate::shape::effective_alpha(fill.a, st.opacity),
                    );
                    *color = effective.composite_over(*color);
                }
            }
            Node::Frame(f) => {
                let local_pt = world.inverse() * doc_pt;
                let in_frame = f.local_rect().contains(local_pt);
                if f.clip_content && !in_frame {
                    return;
                }
                if in_frame && let Some(fill) = f.fill {
                    *color = fill.composite_over(*color);
                }
                for &child_id in &f.children {
                    self.composite_surface_color_at(child_id, world, doc_pt, color);
                }
            }
            Node::Group(g) => {
                for &child_id in &g.children {
                    self.composite_surface_color_at(child_id, world, doc_pt, color);
                }
            }
            Node::Page(_) => {}
        }
    }
}
