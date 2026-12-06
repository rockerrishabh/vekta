use kurbo::{Affine, Point, Rect, Stroke};
use peniko::Color;
use vekta_core::{Document, Node, NodeId, RgbaColor};

/// Pasteboard background color behind pages in dark studio mode (`#18181B`).
pub const PASTEBOARD_COLOR: Color = Color::from_rgba8(24, 24, 27, 255);
/// Subtle drop shadow beneath the page artboard.
pub const PAGE_SHADOW_COLOR: Color = Color::from_rgba8(0, 0, 0, 96);
/// Subtle border around the page artboard.
pub const PAGE_BORDER_COLOR: Color = Color::from_rgba8(63, 63, 70, 255);
/// Selection outline and handle accent color (`#3B82F6`).
pub const SELECTION_ACCENT: Color = Color::from_rgba8(59, 130, 246, 255);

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
    /// Fits and centers a page inside a canvas of CSS dimensions `(css_w, css_h)`.
    pub fn fit_page(&mut self, page_w: f64, page_h: f64, css_w: f64, css_h: f64) {
        if css_w <= 0.0 || css_h <= 0.0 || page_w <= 0.0 || page_h <= 0.0 {
            return;
        }
        let padding = 64.0;
        let avail_w = (css_w - padding * 2.0).max(120.0);
        let avail_h = (css_h - padding * 2.0).max(120.0);
        let zoom = (avail_w / page_w).min(avail_h / page_h).clamp(0.1, 2.0);
        self.zoom = zoom;
        self.pan_x = (css_w - page_w * zoom) * 0.5;
        self.pan_y = (css_h - page_h * zoom) * 0.5;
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
}

/// Builds the complete editor scene using one shared code path for `vello_gpu` and `vello_cpu`.
pub fn render_document_to_sink<S: SceneSink>(
    sink: &mut S,
    doc: &Document,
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
    if let Ok(page) = doc.active_page_node() {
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

        // 3. Children bottom-to-top
        for &child_id in &page.children {
            if let Some(Node::Rect(rect)) = doc.nodes.get(&child_id) {
                sink.fill_rect(doc_xform, rect.fill.to_peniko(), rect.to_kurbo_rect());
            }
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
        if let Some(Node::Rect(rect)) = doc.nodes.get(&selected_id) {
            let r = rect.to_kurbo_rect();
            sink.stroke_rect(doc_xform, SELECTION_ACCENT, stroke_w, r);
            for (hx, hy) in [(r.x0, r.y0), (r.x1, r.y0), (r.x0, r.y1), (r.x1, r.y1)] {
                let handle = Rect::new(
                    hx - handle_half,
                    hy - handle_half,
                    hx + handle_half,
                    hy + handle_half,
                );
                sink.fill_rect(doc_xform, Color::WHITE, handle);
                sink.stroke_rect(doc_xform, SELECTION_ACCENT, 1.0 * inv_zoom, handle);
            }
        }
    }
}
