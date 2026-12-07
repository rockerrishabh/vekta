use kurbo::{Affine, BezPath, Point, Rect, Shape, Stroke};
use peniko::Color;
use vekta_core::{Document, Node, NodeId, RgbaColor};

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

/// Backend-agnostic 2D drawing sink implemented by both `vello_gpu::Scene` and `vello_cpu::RenderContext`.
pub trait SceneSink {
    fn fill_rect(&mut self, transform: Affine, color: Color, rect: Rect);
    fn stroke_rect(&mut self, transform: Affine, color: Color, width: f64, rect: Rect);
    fn push_clip_rect(&mut self, transform: Affine, rect: Rect);
    fn pop_clip(&mut self);
}

impl SceneSink for vello_gpu::Scene {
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

    fn push_clip_rect(&mut self, transform: Affine, rect: Rect) {
        let path: BezPath = rect.to_path(0.1);
        self.set_transform(transform);
        vello_cpu::RenderContext::push_clip_layer(self, &path);
    }

    fn pop_clip(&mut self) {
        vello_cpu::RenderContext::pop_layer(self);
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
            sink.fill_rect(xform, rect.fill.to_peniko(), rect.local_rect());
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

    // 2. Active page artboard
    if let Ok(page) = doc.page_node(active_page) {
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

        // 3. Children bottom-to-top (including rotated, nested, and clipped nodes)
        for &child_id in &page.children {
            render_node_tree(sink, doc, child_id, Affine::IDENTITY, doc_xform, inv_zoom);
        }
    }

    // 4. Optional live creation preview
    if let Some(p) = preview {
        let preview_rect = Rect::new(p.x, p.y, p.x + p.width, p.y + p.height);
        let fill = Color::from_rgba8(p.fill.r, p.fill.g, p.fill.b, 140);
        sink.fill_rect(doc_xform, fill, preview_rect);
        sink.stroke_rect(doc_xform, SELECTION_ACCENT, 1.5 * inv_zoom, preview_rect);
    }

    // 5. Crisp selection outline and corner handles
    let handle_half = 3.5 * inv_zoom;
    let stroke_w = 1.5 * inv_zoom;
    for &selected_id in selection {
        let Some(node) = doc.nodes.get(&selected_id) else {
            continue;
        };
        if matches!(node, Node::Page(_)) || doc.parent_page_of(selected_id) != Some(active_page) {
            continue;
        }
        let Ok(world) = doc.world_transform(selected_id) else {
            continue;
        };
        let (w, h) = node.size();
        let r = Rect::new(0.0, 0.0, w, h);
        sink.stroke_rect(doc_xform * world, SELECTION_ACCENT, stroke_w, r);
        for (lx, ly) in [(0.0, 0.0), (w, 0.0), (0.0, h), (w, h)] {
            let corner = world * Point::new(lx, ly);
            let handle = Rect::new(
                corner.x - handle_half,
                corner.y - handle_half,
                corner.x + handle_half,
                corner.y + handle_half,
            );
            sink.fill_rect(doc_xform, Color::WHITE, handle);
            sink.stroke_rect(doc_xform, SELECTION_ACCENT, 1.0 * inv_zoom, handle);
        }
    }
}
