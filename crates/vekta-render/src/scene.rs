use kurbo::{Affine, BezPath, Line, Point, Rect, Shape, Stroke};
use peniko::Color;
use vekta_core::math::transformed_aabb;
use vekta_core::{Document, GuideAxis, Node, NodeId, PageSurface, RgbaColor, SnapGuideLine};

/// Pasteboard background color behind pages in dark studio mode (`#18181B`).
pub const PASTEBOARD_COLOR: Color = Color::from_rgba8(24, 24, 27, 255);
/// Subtle drop shadow beneath the page artboard.
pub const PAGE_SHADOW_COLOR: Color = Color::from_rgba8(0, 0, 0, 96);
/// Subtle border around the page artboard.
pub const PAGE_BORDER_COLOR: Color = Color::from_rgba8(63, 63, 70, 255);
/// Subtle border around frames.
pub const FRAME_BORDER_COLOR: Color = Color::from_rgba8(113, 113, 122, 180);
/// Selection outline and handle accent color (`#3B82F6`).
pub const SELECTION_ACCENT: Color = Color::from_rgba8(59, 130, 246, 255);
/// Persistent guide line color (`#06B6D4`).
pub const GUIDE_COLOR: Color = Color::from_rgba8(6, 182, 212, 215);
/// Active / snapped alignment guide color (`#F43F5E`).
pub const SNAP_GUIDE_COLOR: Color = Color::from_rgba8(244, 63, 94, 240);
/// Entered container scope outline color.
pub const SCOPE_OUTLINE_COLOR: Color = Color::from_rgba8(148, 163, 184, 150);

/// Minimum supported viewport zoom factor (2%).
pub const MIN_ZOOM: f64 = 0.02;
/// Maximum supported viewport zoom factor (6400%).
pub const MAX_ZOOM: f64 = 64.0;

const ZOOM_STEPS: &[f64] = &[
    0.02, 0.03, 0.05, 0.08, 0.1, 0.125, 0.15, 0.2, 0.25, 0.33, 0.5, 0.67, 0.75, 1.0, 1.25, 1.5,
    2.0, 3.0, 4.0, 6.0, 8.0, 12.0, 16.0, 24.0, 32.0, 48.0, 64.0,
];

/// Serializable camera pose for a page (`pan` in CSS pixels, `zoom` multiplier).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraState {
    pub pan_x: f64,
    pub pan_y: f64,
    pub zoom: f64,
}

impl Default for CameraState {
    fn default() -> Self {
        Self {
            pan_x: 40.0,
            pan_y: 40.0,
            zoom: 1.0,
        }
    }
}

/// Camera / viewport transform between document coordinates and canvas pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Viewport {
    pub pan_x: f64,
    pub pan_y: f64,
    pub zoom: f64,
    pub dpr: f64,
    pub width_px: u32,
    pub height_px: u32,
}

impl Default for Viewport {
    fn default() -> Self {
        Self {
            pan_x: 40.0,
            pan_y: 40.0,
            zoom: 1.0,
            dpr: 1.0,
            width_px: 1280,
            height_px: 800,
        }
    }
}

impl Viewport {
    /// Returns the current camera pose (`pan_x`, `pan_y`, `zoom`) independent of `dpr`.
    #[must_use]
    pub fn camera(&self) -> CameraState {
        CameraState {
            pan_x: self.pan_x,
            pan_y: self.pan_y,
            zoom: self.zoom,
        }
    }

    /// Restores a previously saved camera pose (`pan_x`, `pan_y`, `zoom`), clamping invalid zoom.
    pub fn set_camera(&mut self, camera: CameraState) {
        if camera.pan_x.is_finite() && camera.pan_y.is_finite() && camera.zoom.is_finite() {
            self.pan_x = camera.pan_x;
            self.pan_y = camera.pan_y;
            self.zoom = camera.zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        }
    }

    /// Current canvas size in CSS pixels derived from backing pixels and `dpr`.
    #[must_use]
    pub fn css_size(&self) -> (f64, f64) {
        let safe_dpr = self.dpr.clamp(1.0, 4.0);
        (
            f64::from(self.width_px) / safe_dpr,
            f64::from(self.height_px) / safe_dpr,
        )
    }

    /// Fits and centers an arbitrary document-space rectangle inside `(css_w, css_h)`.
    pub fn fit_rect(&mut self, rect: Rect, css_w: f64, css_h: f64, max_zoom: f64) {
        let w = rect.width();
        let h = rect.height();
        if !css_w.is_finite()
            || !css_h.is_finite()
            || css_w <= 0.0
            || css_h <= 0.0
            || !w.is_finite()
            || !h.is_finite()
            || w <= 0.0
            || h <= 0.0
        {
            return;
        }
        let padding = 64.0;
        let avail_w = (css_w - padding * 2.0).max(120.0);
        let avail_h = (css_h - padding * 2.0).max(120.0);
        let cap = max_zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        let zoom = (avail_w / w).min(avail_h / h).clamp(MIN_ZOOM, cap);
        let center = rect.center();
        self.zoom = zoom;
        self.pan_x = css_w * 0.5 - center.x * zoom;
        self.pan_y = css_h * 0.5 - center.y * zoom;
    }

    /// Fits and centers a page inside a canvas of CSS dimensions `(css_w, css_h)`.
    pub fn fit_page(&mut self, page_w: f64, page_h: f64, css_w: f64, css_h: f64) {
        self.fit_rect(Rect::new(0.0, 0.0, page_w, page_h), css_w, css_h, 2.0);
    }

    /// Pans the camera by `(dx_css, dy_css)` CSS pixels without affecting `dpr`.
    pub fn pan_by_css(&mut self, dx_css: f64, dy_css: f64) {
        if dx_css.is_finite() && dy_css.is_finite() {
            self.pan_x += dx_css;
            self.pan_y += dy_css;
        }
    }

    /// Zooms to `new_zoom` while keeping the document point under `(css_x, css_y)` stationary.
    pub fn zoom_at_css(&mut self, css_x: f64, css_y: f64, new_zoom: f64) {
        if !css_x.is_finite() || !css_y.is_finite() || !new_zoom.is_finite() || new_zoom <= 0.0 {
            return;
        }
        let target_zoom = new_zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        let anchor_doc = self.screen_css_to_doc(css_x, css_y);
        self.zoom = target_zoom;
        self.pan_x = css_x - anchor_doc.x * target_zoom;
        self.pan_y = css_y - anchor_doc.y * target_zoom;
    }

    /// Multiplies the current zoom by `factor` around `(css_x, css_y)` CSS pixels.
    pub fn zoom_by_factor_at_css(&mut self, css_x: f64, css_y: f64, factor: f64) {
        if factor.is_finite() && factor > 0.0 {
            self.zoom_at_css(css_x, css_y, self.zoom * factor);
        }
    }

    /// Steps zoom in (`direction > 0`) or out (`direction < 0`) along preset stops around canvas center.
    pub fn zoom_step_around_center(&mut self, direction: i32) {
        if direction == 0 {
            return;
        }
        let next_zoom = if direction > 0 {
            ZOOM_STEPS
                .iter()
                .copied()
                .find(|&z| z > self.zoom * 1.005)
                .unwrap_or(MAX_ZOOM)
        } else {
            ZOOM_STEPS
                .iter()
                .rev()
                .copied()
                .find(|&z| z < self.zoom * 0.995)
                .unwrap_or(MIN_ZOOM)
        };
        let (css_w, css_h) = self.css_size();
        self.zoom_at_css(css_w * 0.5, css_h * 0.5, next_zoom);
    }

    /// Resets zoom to 100% (`1.0`) centered on the current viewport center.
    pub fn zoom_100_around_center(&mut self) {
        let (css_w, css_h) = self.css_size();
        self.zoom_at_css(css_w * 0.5, css_h * 0.5, 1.0);
    }

    /// Converts canvas-relative CSS pixel coordinates into document coordinates.
    #[must_use]
    pub fn screen_css_to_doc(&self, sx: f64, sy: f64) -> Point {
        Point::new((sx - self.pan_x) / self.zoom, (sy - self.pan_y) / self.zoom)
    }

    /// Affine transform mapping document coordinates into physical pixel coordinates.
    #[must_use]
    pub fn doc_to_pixel_affine(&self) -> Affine {
        Affine::scale(self.dpr)
            * Affine::translate((self.pan_x, self.pan_y))
            * Affine::scale(self.zoom)
    }
}

/// Optional live preview rectangle shown during creation or drag interactions before commit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RectPreview {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub fill: RgbaColor,
}

/// Interactive canvas overlays rendered identically on both `vello_gpu` and `vello_cpu`.
#[derive(Debug, Clone, PartialEq)]
pub struct RenderOverlays {
    pub preview: Option<RectPreview>,
    pub marquee: Option<Rect>,
    pub guides_visible: bool,
    pub active_guide_id: Option<NodeId>,
    pub guide_preview: Option<(GuideAxis, f64)>,
    pub snap_lines: Vec<SnapGuideLine>,
    pub editing_scope: Option<NodeId>,
    pub proportional_handles_only: bool,
}

impl Default for RenderOverlays {
    fn default() -> Self {
        Self {
            preview: None,
            marquee: None,
            guides_visible: true,
            active_guide_id: None,
            guide_preview: None,
            snap_lines: Vec::new(),
            editing_scope: None,
            proportional_handles_only: false,
        }
    }
}

/// Backend-agnostic 2D drawing sink implemented by both `vello_gpu::Scene` and `vello_cpu::RenderContext`.
pub trait SceneSink {
    fn fill_path(&mut self, transform: Affine, color: Color, path: &BezPath);
    fn stroke_path(&mut self, transform: Affine, color: Color, stroke: &Stroke, path: &BezPath);
    fn fill_rect(&mut self, transform: Affine, color: Color, rect: Rect);
    fn stroke_rect(&mut self, transform: Affine, color: Color, width: f64, rect: Rect);
    fn stroke_line(&mut self, transform: Affine, color: Color, width: f64, p0: Point, p1: Point);
    fn push_clip_rect(&mut self, transform: Affine, rect: Rect);
    fn pop_clip(&mut self);
}

impl SceneSink for vello_gpu::Scene {
    fn fill_path(&mut self, transform: Affine, color: Color, path: &BezPath) {
        self.set_transform(transform);
        self.set_paint(color);
        vello_gpu::Scene::fill_path(self, path);
    }

    fn stroke_path(&mut self, transform: Affine, color: Color, stroke: &Stroke, path: &BezPath) {
        self.set_transform(transform);
        self.set_paint(color);
        self.set_stroke(stroke.clone());
        vello_gpu::Scene::stroke_path(self, path);
    }

    fn fill_rect(&mut self, transform: Affine, color: Color, rect: Rect) {
        self.set_transform(transform);
        self.set_paint(color);
        vello_gpu::Scene::fill_rect(self, &rect);
    }

    fn stroke_rect(&mut self, transform: Affine, color: Color, width: f64, rect: Rect) {
        self.set_transform(transform);
        self.set_paint(color);
        self.set_stroke(Stroke::new(width));
        vello_gpu::Scene::stroke_rect(self, &rect);
    }

    fn stroke_line(&mut self, transform: Affine, color: Color, width: f64, p0: Point, p1: Point) {
        let path: BezPath = Line::new(p0, p1).to_path(0.1);
        self.set_transform(transform);
        self.set_paint(color);
        self.set_stroke(Stroke::new(width));
        vello_gpu::Scene::stroke_path(self, &path);
    }

    fn push_clip_rect(&mut self, transform: Affine, rect: Rect) {
        let path: BezPath = rect.to_path(0.1);
        self.set_transform(transform);
        vello_gpu::Scene::push_clip_layer(self, &path);
    }

    fn pop_clip(&mut self) {
        vello_gpu::Scene::pop_layer(self);
    }
}

impl SceneSink for vello_cpu::RenderContext {
    fn fill_path(&mut self, transform: Affine, color: Color, path: &BezPath) {
        self.set_transform(transform);
        self.set_paint(color);
        vello_cpu::RenderContext::fill_path(self, path);
    }

    fn stroke_path(&mut self, transform: Affine, color: Color, stroke: &Stroke, path: &BezPath) {
        self.set_transform(transform);
        self.set_paint(color);
        self.set_stroke(stroke.clone());
        vello_cpu::RenderContext::stroke_path(self, path);
    }

    fn fill_rect(&mut self, transform: Affine, color: Color, rect: Rect) {
        self.set_transform(transform);
        self.set_paint(color);
        vello_cpu::RenderContext::fill_rect(self, &rect);
    }

    fn stroke_rect(&mut self, transform: Affine, color: Color, width: f64, rect: Rect) {
        self.set_transform(transform);
        self.set_paint(color);
        self.set_stroke(Stroke::new(width));
        vello_cpu::RenderContext::stroke_rect(self, &rect);
    }

    fn stroke_line(&mut self, transform: Affine, color: Color, width: f64, p0: Point, p1: Point) {
        let path: BezPath = Line::new(p0, p1).to_path(0.1);
        self.set_transform(transform);
        self.set_paint(color);
        self.set_stroke(Stroke::new(width));
        vello_cpu::RenderContext::stroke_path(self, &path);
    }

    fn push_clip_rect(&mut self, transform: Affine, rect: Rect) {
        let path: BezPath = rect.to_path(0.1);
        self.set_transform(transform);
        vello_cpu::RenderContext::push_clip_layer(self, &path);
    }

    fn pop_clip(&mut self) {
        vello_cpu::RenderContext::pop_layer(self);
    }
}

fn effective_paint(color: RgbaColor, opacity: f64) -> Color {
    RgbaColor::rgba(
        color.r,
        color.g,
        color.b,
        vekta_core::shape::effective_alpha(color.a, opacity),
    )
    .to_peniko()
}

/// Paints one shape node from its authoritative core outline: fill
/// (when present) then stroke (when present), each with node opacity
/// applied to its own alpha sequentially. Zero opacity paints nothing
/// (selection remains available via Layers/keyboard).
fn paint_shape<S: SceneSink>(
    sink: &mut S,
    xform: Affine,
    outline: &BezPath,
    fill: Option<RgbaColor>,
    stroke: Option<&vekta_core::StrokeSpec>,
    opacity: f64,
) {
    if opacity <= 0.0 {
        return;
    }
    if let Some(fill) = fill {
        sink.fill_path(xform, effective_paint(fill, opacity), outline);
    }
    if let Some(spec) = stroke {
        sink.stroke_path(
            xform,
            effective_paint(spec.color, opacity),
            &vekta_core::shape::kurbo_stroke(spec),
            outline,
        );
    }
}

fn render_node_tree<S: SceneSink>(
    sink: &mut S,
    doc: &Document,
    node_id: NodeId,
    parent_world: Affine,
    doc_xform: Affine,
    inv_zoom: f64,
) {
    let Some(node) = doc.nodes.get(&node_id) else {
        return;
    };
    if !node.is_visible() {
        return;
    }

    let node_world = parent_world * node.local_affine();
    let xform = doc_xform * node_world;

    match node {
        Node::Rect(rect) => {
            paint_shape(
                sink,
                xform,
                &vekta_core::shape::rect_outline(rect),
                rect.fill,
                rect.stroke.as_ref(),
                rect.opacity,
            );
        }
        Node::Ellipse(e) => {
            paint_shape(
                sink,
                xform,
                &vekta_core::shape::ellipse_outline(e),
                e.fill,
                e.stroke.as_ref(),
                e.opacity,
            );
        }
        Node::Polygon(p) => {
            paint_shape(
                sink,
                xform,
                &vekta_core::shape::polygon_outline(p),
                p.fill,
                p.stroke.as_ref(),
                p.opacity,
            );
        }
        Node::Star(s) => {
            paint_shape(
                sink,
                xform,
                &vekta_core::shape::star_outline(s),
                s.fill,
                s.stroke.as_ref(),
                s.opacity,
            );
        }
        Node::Frame(frame) => {
            let local_rect = frame.local_rect();
            if let Some(fill) = frame.fill {
                sink.fill_rect(xform, fill.to_peniko(), local_rect);
            }
            if frame.clip_content {
                sink.push_clip_rect(xform, local_rect);
            }
            for &child_id in &frame.children {
                render_node_tree(sink, doc, child_id, node_world, doc_xform, inv_zoom);
            }
            if frame.clip_content {
                sink.pop_clip();
            }
            sink.stroke_rect(xform, FRAME_BORDER_COLOR, 1.0 * inv_zoom, local_rect);
        }
        Node::Group(group) => {
            for &child_id in &group.children {
                render_node_tree(sink, doc, child_id, node_world, doc_xform, inv_zoom);
            }
        }
        Node::Page(_) => {}
    }
}

/// Builds the complete editor scene using one shared code path for `vello_gpu` and `vello_cpu`.
pub fn render_document_to_sink<S: SceneSink>(
    sink: &mut S,
    doc: &Document,
    active_page: NodeId,
    selection: &[NodeId],
    preview: Option<RectPreview>,
    viewport: &Viewport,
) {
    let overlays = RenderOverlays {
        preview,
        ..Default::default()
    };
    render_document_to_sink_with_overlays(sink, doc, active_page, selection, &overlays, viewport);
}

/// Builds the complete editor scene including guides, snap lines, marquee, and 8-handle OBB controls.
pub fn render_document_to_sink_with_overlays<S: SceneSink>(
    sink: &mut S,
    doc: &Document,
    active_page: NodeId,
    selection: &[NodeId],
    overlays: &RenderOverlays,
    viewport: &Viewport,
) {
    // 1. Fill full canvas pasteboard
    let full_canvas = Rect::new(
        0.0,
        0.0,
        f64::from(viewport.width_px),
        f64::from(viewport.height_px),
    );
    sink.fill_rect(Affine::IDENTITY, PASTEBOARD_COLOR, full_canvas);

    let doc_xform = viewport.doc_to_pixel_affine();
    let inv_zoom = 1.0 / viewport.zoom.max(0.01);
    let (css_w, css_h) = viewport.css_size();
    let view_min = viewport.screen_css_to_doc(0.0, 0.0);
    let view_max = viewport.screen_css_to_doc(css_w, css_h);

    // 2. Active page artboard & children
    if let Ok(page) = doc.page_node(active_page) {
        if page.surface == PageSurface::Infinite {
            // Continuous canvas: the page background covers the whole
            // visible viewport (in doc coordinates); no finite board,
            // shadow, or border is drawn.
            let view_rect = Rect::new(view_min.x, view_min.y, view_max.x, view_max.y);
            sink.fill_rect(doc_xform, page.background.to_peniko(), view_rect);
        } else {
            let page_rect = page.to_kurbo_rect();
            let shadow_offset = 6.0 * inv_zoom;
            let shadow_rect = Rect::new(
                page_rect.x0 + shadow_offset,
                page_rect.y0 + shadow_offset,
                page_rect.x1 + shadow_offset,
                page_rect.y1 + shadow_offset,
            );
            sink.fill_rect(doc_xform, PAGE_SHADOW_COLOR, shadow_rect);
            sink.fill_rect(doc_xform, page.background.to_peniko(), page_rect);
            sink.stroke_rect(doc_xform, PAGE_BORDER_COLOR, 1.0 * inv_zoom, page_rect);
        }

        // 3. Children bottom-to-top (including rotated, nested, and clipped nodes)
        for &child_id in &page.children {
            render_node_tree(sink, doc, child_id, Affine::IDENTITY, doc_xform, inv_zoom);
        }

        // 4. Persistent user guides (spanning visible viewport)
        if overlays.guides_visible {
            let line_w = 1.0 * inv_zoom;
            for guide in &page.guides {
                if overlays.active_guide_id == Some(guide.id) && overlays.guide_preview.is_some() {
                    continue;
                }
                match guide.axis {
                    GuideAxis::Vertical => {
                        sink.stroke_line(
                            doc_xform,
                            GUIDE_COLOR,
                            line_w,
                            Point::new(guide.position, view_min.y),
                            Point::new(guide.position, view_max.y),
                        );
                    }
                    GuideAxis::Horizontal => {
                        sink.stroke_line(
                            doc_xform,
                            GUIDE_COLOR,
                            line_w,
                            Point::new(view_min.x, guide.position),
                            Point::new(view_max.x, guide.position),
                        );
                    }
                }
            }
        }
    }

    // Active live guide drag / creation preview
    if let Some((axis, pos)) = overlays.guide_preview {
        let line_w = 1.25 * inv_zoom;
        match axis {
            GuideAxis::Vertical => {
                sink.stroke_line(
                    doc_xform,
                    GUIDE_COLOR,
                    line_w,
                    Point::new(pos, view_min.y),
                    Point::new(pos, view_max.y),
                );
            }
            GuideAxis::Horizontal => {
                sink.stroke_line(
                    doc_xform,
                    GUIDE_COLOR,
                    line_w,
                    Point::new(view_min.x, pos),
                    Point::new(view_max.x, pos),
                );
            }
        }
    }

    // Highlight entered container scope when inside a Frame or Group
    if let Some(scope_id) = overlays.editing_scope
        && scope_id != active_page
        && let Some(scope_node) = doc.nodes.get(&scope_id)
        && let Ok(world) = doc.world_transform(scope_id)
    {
        let (sw, sh) = scope_node.size();
        sink.stroke_rect(
            doc_xform * world,
            SCOPE_OUTLINE_COLOR,
            1.0 * inv_zoom,
            Rect::new(0.0, 0.0, sw, sh),
        );
    }

    // 5. Optional live creation preview
    if let Some(p) = overlays.preview {
        let preview_rect = Rect::new(p.x, p.y, p.x + p.width, p.y + p.height);
        let fill = Color::from_rgba8(p.fill.r, p.fill.g, p.fill.b, 140);
        sink.fill_rect(doc_xform, fill, preview_rect);
        sink.stroke_rect(doc_xform, SELECTION_ACCENT, 1.5 * inv_zoom, preview_rect);
    }

    // 6. Active snap guide lines during drag
    for line in &overlays.snap_lines {
        let width = 1.0 * inv_zoom;
        match line.axis {
            GuideAxis::Vertical => {
                sink.stroke_line(
                    doc_xform,
                    SNAP_GUIDE_COLOR,
                    width,
                    Point::new(line.position, line.start),
                    Point::new(line.position, line.end),
                );
            }
            GuideAxis::Horizontal => {
                sink.stroke_line(
                    doc_xform,
                    SNAP_GUIDE_COLOR,
                    width,
                    Point::new(line.start, line.position),
                    Point::new(line.end, line.position),
                );
            }
        }
    }

    // 7. Crisp OBB / selection outlines and 4- or 8-handle squares
    let visible_selected: Vec<NodeId> = doc
        .dedup_selected_roots(selection)
        .into_iter()
        .filter(|&id| {
            !matches!(doc.nodes.get(&id), Some(Node::Page(_)) | None)
                && doc.parent_page_of(id) == Some(active_page)
                && doc.is_effectively_visible(id)
        })
        .collect();

    let handle_half = 3.5 * inv_zoom;
    let stroke_w = 1.5 * inv_zoom;

    if visible_selected.len() == 1 {
        let selected_id = visible_selected[0];
        if let Some(node) = doc.nodes.get(&selected_id)
            && let Ok(world) = doc.world_transform(selected_id)
        {
            let (w, h) = node.size();
            let r = Rect::new(0.0, 0.0, w, h);
            sink.stroke_rect(doc_xform * world, SELECTION_ACCENT, stroke_w, r);
            if !doc.is_effectively_locked(selected_id) {
                draw_box_handles(
                    sink,
                    doc_xform,
                    world,
                    0.0,
                    0.0,
                    w,
                    h,
                    handle_half,
                    inv_zoom,
                    overlays.proportional_handles_only,
                );
            }
        }
    } else if visible_selected.len() > 1 {
        let mut union: Option<Rect> = None;
        let mut all_locked = true;
        for &id in &visible_selected {
            if !doc.is_effectively_locked(id) {
                all_locked = false;
            }
            if let Some(node) = doc.nodes.get(&id)
                && let Ok(world) = doc.world_transform(id)
            {
                let (w, h) = node.size();
                sink.stroke_rect(
                    doc_xform * world,
                    Color::from_rgba8(59, 130, 246, 115),
                    1.0 * inv_zoom,
                    Rect::new(0.0, 0.0, w, h),
                );
                let aabb = transformed_aabb(world, w, h);
                union = Some(match union {
                    Some(acc) => acc.union(aabb),
                    None => aabb,
                });
            }
        }
        if let Some(u) = union {
            sink.stroke_rect(doc_xform, SELECTION_ACCENT, stroke_w, u);
            if !all_locked {
                draw_box_handles(
                    sink,
                    doc_xform,
                    Affine::IDENTITY,
                    u.x0,
                    u.y0,
                    u.width(),
                    u.height(),
                    handle_half,
                    inv_zoom,
                    overlays.proportional_handles_only,
                );
            }
        }
    }

    // 8. Marquee drag rectangle on top
    if let Some(m) = overlays.marquee {
        let norm = m.abs();
        sink.fill_rect(doc_xform, Color::from_rgba8(59, 130, 246, 28), norm);
        sink.stroke_rect(doc_xform, SELECTION_ACCENT, 1.0 * inv_zoom, norm);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_box_handles<S: SceneSink>(
    sink: &mut S,
    doc_xform: Affine,
    world: Affine,
    x0: f64,
    y0: f64,
    w: f64,
    h: f64,
    handle_half: f64,
    inv_zoom: f64,
    corners_only: bool,
) {
    let corners = [(x0, y0), (x0 + w, y0), (x0 + w, y0 + h), (x0, y0 + h)];
    let edges = [
        (x0 + w * 0.5, y0),
        (x0 + w, y0 + h * 0.5),
        (x0 + w * 0.5, y0 + h),
        (x0, y0 + h * 0.5),
    ];
    let mut points = Vec::with_capacity(8);
    points.extend_from_slice(&corners);
    if !corners_only {
        points.extend_from_slice(&edges);
    }

    for (lx, ly) in points {
        let pt = world * Point::new(lx, ly);
        let handle = Rect::new(
            pt.x - handle_half,
            pt.y - handle_half,
            pt.x + handle_half,
            pt.y + handle_half,
        );
        sink.fill_rect(doc_xform, Color::WHITE, handle);
        sink.stroke_rect(doc_xform, SELECTION_ACCENT, 1.0 * inv_zoom, handle);
    }
}
