//! Rendering engine owning Vekta's `wgpu 30` / `vello 0.12.1` pipelines and
//! `vello_cpu 0.5.0` fallback (`ADR-0002`, `ADR-0003`).
//!
//! Zero `egui` types are allowed in this crate.

pub use wgpu;

use vekta_color::Color;
use vekta_core::{Document, NodeId, NodeKind, Rect, TextAlign, TextResizeMode};
use vekta_text::{TextAlignment, TextEngine, TextLayoutRequest};
use vekta_vector::{
    Vec2, VectorNetwork, arrow_path, ellipse_arc_path, line_path, polygon_path, squircle_rect_path,
    star_path,
};

fn map_text_align(align: TextAlign) -> TextAlignment {
    match align {
        TextAlign::Left => TextAlignment::Left,
        TextAlign::Center => TextAlignment::Center,
        TextAlign::Right => TextAlignment::Right,
        TextAlign::Justified => TextAlignment::Justified,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct TextCacheKey {
    content: String,
    font_family: String,
    font_size_bits: u32,
    font_weight_bits: u32,
    italic: bool,
    line_height_bits: Option<u32>,
    letter_spacing_bits: u32,
    align: u8,
    resize_mode: u8,
    layout_width_bits: Option<u32>,
}

struct CachedGlyphRun {
    font_blob: vekta_text::parley::fontique::Blob<u8>,
    font_index: u32,
    font_size: f32,
    coords: Vec<i16>,
    skew_x: Option<f64>,
    glyphs: Vec<(u32, f32, f32)>,
}

struct TextLayoutCache {
    engine: TextEngine,
    entries: std::collections::HashMap<TextCacheKey, Vec<CachedGlyphRun>>,
}

impl TextLayoutCache {
    const MAX_ENTRIES: usize = 256;

    fn new() -> Self {
        Self {
            engine: TextEngine::new(),
            entries: std::collections::HashMap::new(),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn get_or_shape(
        &mut self,
        content: &str,
        font_family: &str,
        font_size: f32,
        font_weight: f32,
        italic: bool,
        line_height: Option<f32>,
        letter_spacing: f32,
        align: TextAlign,
        resize_mode: TextResizeMode,
        box_width: f32,
    ) -> &[CachedGlyphRun] {
        let layout_width = match resize_mode {
            TextResizeMode::AutoWidth => match align {
                TextAlign::Center | TextAlign::Right => Some(box_width),
                TextAlign::Left | TextAlign::Justified => None,
            },
            TextResizeMode::AutoHeight | TextResizeMode::Fixed => Some(box_width),
        };
        let align_tag = match align {
            TextAlign::Left => 0,
            TextAlign::Center => 1,
            TextAlign::Right => 2,
            TextAlign::Justified => 3,
        };
        let mode_tag = match resize_mode {
            TextResizeMode::AutoWidth => 0,
            TextResizeMode::AutoHeight => 1,
            TextResizeMode::Fixed => 2,
        };
        let key = TextCacheKey {
            content: content.to_owned(),
            font_family: font_family.to_owned(),
            font_size_bits: font_size.to_bits(),
            font_weight_bits: font_weight.to_bits(),
            italic,
            line_height_bits: line_height.map(f32::to_bits),
            letter_spacing_bits: letter_spacing.to_bits(),
            align: align_tag,
            resize_mode: mode_tag,
            layout_width_bits: layout_width.map(f32::to_bits),
        };

        if !self.entries.contains_key(&key) {
            if self.entries.len() >= Self::MAX_ENTRIES {
                self.entries.clear();
            }
            let max_width = match resize_mode {
                TextResizeMode::AutoWidth => None,
                TextResizeMode::AutoHeight | TextResizeMode::Fixed => Some(box_width),
            };
            let req = TextLayoutRequest {
                text: content,
                font_family,
                font_size,
                font_weight,
                italic,
                line_height,
                letter_spacing,
                align: map_text_align(align),
                max_width,
            };
            let layout = self.engine.layout_text(&req);
            let mut runs = Vec::new();
            for line in layout.lines() {
                let mut line_shift_x = 0.0_f32;
                if matches!(resize_mode, TextResizeMode::AutoWidth)
                    && matches!(align, TextAlign::Center | TextAlign::Right)
                {
                    let mut min_x = f32::INFINITY;
                    let mut max_x = f32::NEG_INFINITY;
                    for item in line.items() {
                        if let vekta_text::parley::PositionedLayoutItem::GlyphRun(gr) = item {
                            let start = gr.offset();
                            min_x = min_x.min(start);
                            max_x = max_x.max(start + gr.advance());
                        }
                    }
                    if min_x.is_finite() && max_x >= min_x {
                        let line_w = max_x - min_x;
                        line_shift_x = match align {
                            TextAlign::Center => (box_width - line_w) * 0.5 - min_x,
                            TextAlign::Right => (box_width - line_w) - min_x,
                            _ => 0.0,
                        };
                    }
                }
                for item in line.items() {
                    if let vekta_text::parley::PositionedLayoutItem::GlyphRun(glyph_run) = item {
                        let run = glyph_run.run();
                        let mut run_x = glyph_run.offset() + line_shift_x;
                        let run_y = glyph_run.baseline();
                        let glyphs: Vec<(u32, f32, f32)> = glyph_run
                            .glyphs()
                            .map(|g| {
                                let x = run_x + g.x;
                                let y = run_y - g.y;
                                run_x += g.advance;
                                (g.id, x, y)
                            })
                            .collect();
                        let coords: Vec<i16> = run
                            .normalized_coords()
                            .iter()
                            .map(|c| c.to_bits())
                            .collect();
                        let skew_x = run
                            .synthesis()
                            .skew()
                            .map(|skew| -f64::from(skew).to_radians().tan());
                        runs.push(CachedGlyphRun {
                            font_blob: run.font().data.clone(),
                            font_index: run.font().index,
                            font_size: run.font_size(),
                            coords,
                            skew_x,
                            glyphs,
                        });
                    }
                }
            }
            self.entries.insert(key.clone(), runs);
        }

        self.entries.get(&key).map(Vec::as_slice).unwrap_or(&[])
    }
}

/// Viewport pan/zoom camera mapping canvas world coordinates to screen pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    /// Horizontal pan offset in screen pixels.
    pub pan_x: f32,
    /// Vertical pan offset in screen pixels.
    pub pan_y: f32,
    /// Zoom scale (`1.0` = 100%).
    pub zoom: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            pan_x: 0.0,
            pan_y: 0.0,
            zoom: 1.0,
        }
    }
}

impl Camera {
    /// Convert screen pixel coordinates `(sx, sy)` relative to viewport origin to canvas space.
    pub fn screen_to_world(self, sx: f32, sy: f32) -> (f32, f32) {
        ((sx - self.pan_x) / self.zoom, (sy - self.pan_y) / self.zoom)
    }

    /// Convert canvas coordinates `(wx, wy)` to screen pixel coordinates relative to viewport.
    pub fn world_to_screen(self, wx: f32, wy: f32) -> (f32, f32) {
        (wx * self.zoom + self.pan_x, wy * self.zoom + self.pan_y)
    }

    /// Zoom toward a screen focal point while keeping the world point beneath it stationary.
    pub fn zoom_at(&mut self, sx: f32, sy: f32, factor: f32) {
        let old = self.zoom;
        let next = (old * factor).clamp(0.1, 16.0);
        let ratio = next / old;
        self.pan_x = sx - (sx - self.pan_x) * ratio;
        self.pan_y = sy - (sy - self.pan_y) * ratio;
        self.zoom = next;
    }
}

/// Live Pen tool preview overlay rendered in canvas world space.
#[derive(Debug, Clone)]
pub struct PenPreview {
    /// In-progress vector network (vertices in world coordinates).
    pub network: VectorNetwork,
    /// Optional hovered cursor position in world coordinates for rubber-band preview.
    pub cursor: Option<(f32, f32)>,
    /// Outgoing tangent handle leaving the most recently placed vertex.
    pub pending_out_tangent: Vec2,
    /// Whether the cursor is snapped to vertex `0` to close the loop.
    pub snap_close: bool,
}

/// Optional interactive overlays rendered on top of the document scene.
#[derive(Debug, Clone, Default)]
pub struct RenderOverlays {
    /// Currently selected node IDs.
    pub selected: Vec<NodeId>,
    /// Live drag-creation preview rectangle in world coordinates.
    pub draft_rect: Option<Rect>,
    /// Live drag-creation preview line/arrow endpoints `(start, end)` in world coordinates.
    pub draft_line: Option<((f32, f32), (f32, f32))>,
    /// Live marquee drag-selection rectangle in world coordinates.
    pub marquee_rect: Option<Rect>,
    /// Live Pen tool vector network preview in world coordinates.
    pub pen_preview: Option<PenPreview>,
    /// Text node currently being edited inline (its canvas glyphs are hidden to avoid ghosting).
    pub editing_text: Option<NodeId>,
}

fn handle_positions(r: Rect) -> [(f32, f32); 8] {
    let r = r.normalized();
    let cx = r.x + r.w * 0.5;
    let cy = r.y + r.h * 0.5;
    [
        (r.x, r.y),
        (cx, r.y),
        (r.x + r.w, r.y),
        (r.x + r.w, cy),
        (r.x + r.w, r.y + r.h),
        (cx, r.y + r.h),
        (r.x, r.y + r.h),
        (r.x, cy),
    ]
}

/// Unified raster rendering backend trait (`ADR-0003`).
///
/// The GPU path (`VelloGpuRenderer`) is embedded inside `vekta-ui` via
/// zero-copy `egui-wgpu` native texture handles (`register_native_texture` /
/// `update_egui_texture_from_wgpu_texture`), fulfilling `ADR-0002`.
pub trait RenderBackend {
    /// Human-readable backend name shown in editor chrome and diagnostics.
    fn name(&self) -> &'static str;

    /// Render the active document page into tightly packed premultiplied RGBA8 pixels.
    fn render_rgba8(
        &mut self,
        doc: &Document,
        camera: Camera,
        overlays: &RenderOverlays,
        width: u32,
        height: u32,
    ) -> Vec<u8>;
}

/// Platform-agnostic software fallback renderer (`vello_cpu 0.5.0`).
///
/// Used automatically on WebGL2-only browsers, headless CLI exports, and
/// non-compute GPUs.
pub struct VelloCpuRenderer {
    resources: vello_cpu::Resources,
    text_cache: TextLayoutCache,
}

impl RenderBackend for VelloCpuRenderer {
    fn name(&self) -> &'static str {
        "vello_cpu"
    }

    fn render_rgba8(
        &mut self,
        doc: &Document,
        camera: Camera,
        overlays: &RenderOverlays,
        width: u32,
        height: u32,
    ) -> Vec<u8> {
        Self::render_rgba8(self, doc, camera, overlays, width, height)
    }
}

/// Output raster format for headless region exports (`ADR-0005`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ExportFormat {
    /// Lossless straight-alpha PNG preserving transparency.
    #[default]
    Png,
    /// Lossy RGB JPEG flattened onto the active page background (`quality`: `1..=100`).
    Jpg {
        /// JPEG quality (`1..=100`, default `90`).
        quality: u8,
    },
    /// Lossless straight-alpha WebP preserving transparency.
    WebP,
}

/// Render a world-space document region to straight-alpha PNG bytes at `scale`
/// (e.g., `1.0`, `2.0`, `3.0`).
pub fn render_region_to_png(doc: &Document, region: Rect, scale: f32) -> Result<Vec<u8>, String> {
    render_region_to_bytes(doc, region, scale, ExportFormat::Png)
}

/// Render a world-space document region to PNG, JPG, or lossless WebP bytes.
pub fn render_region_to_bytes(
    doc: &Document,
    region: Rect,
    scale: f32,
    format: ExportFormat,
) -> Result<Vec<u8>, String> {
    let mut renderer = VelloCpuRenderer::new();
    renderer.render_region_to_bytes(doc, region, scale, format)
}

/// Render a quick-look thumbnail PNG of the active page fitted within `max_dim × max_dim`.
pub fn render_preview_png(doc: &Document, max_dim: u32) -> Result<Vec<u8>, String> {
    let max_dim = max_dim.clamp(16, 2048);
    let bounds = active_page_bounds(doc).unwrap_or(Rect::new(0.0, 0.0, 800.0, 600.0));
    let b = bounds.normalized();
    let pad = 24.0;
    let region = Rect::new(b.x - pad, b.y - pad, b.w + pad * 2.0, b.h + pad * 2.0);
    let scale = (max_dim as f32 / region.w.max(region.h).max(1.0)).clamp(0.05, 4.0);
    render_region_to_png(doc, region, scale)
}

fn active_page_bounds(doc: &Document) -> Option<Rect> {
    let mut union: Option<Rect> = None;
    for &id in doc.active_roots() {
        if let Some(n) = doc.nodes.get(id)
            && n.visible
        {
            union = Some(match union {
                None => n.bounds.normalized(),
                Some(acc) => acc.union(n.bounds.normalized()),
            });
        }
    }
    union
}

impl Default for VelloCpuRenderer {
    fn default() -> Self {
        Self::new()
    }
}

impl VelloCpuRenderer {
    /// Create a new CPU fallback renderer.
    pub fn new() -> Self {
        Self {
            resources: vello_cpu::Resources::new(),
            text_cache: TextLayoutCache::new(),
        }
    }

    /// Render a world-space document region directly into straight-alpha PNG bytes.
    pub fn render_region_to_png(
        &mut self,
        doc: &Document,
        region: Rect,
        scale: f32,
    ) -> Result<Vec<u8>, String> {
        self.render_region_to_bytes(doc, region, scale, ExportFormat::Png)
    }

    /// Render a world-space document region directly into PNG, JPG, or WebP bytes.
    pub fn render_region_to_bytes(
        &mut self,
        doc: &Document,
        region: Rect,
        scale: f32,
        format: ExportFormat,
    ) -> Result<Vec<u8>, String> {
        if !scale.is_finite() || scale <= 0.0 {
            return Err(format!("invalid export scale: {scale}"));
        }
        let r = region.normalized();
        if !r.x.is_finite() || !r.y.is_finite() || !r.w.is_finite() || !r.h.is_finite() {
            return Err("export region must be finite".to_string());
        }
        if r.w <= 0.0 || r.h <= 0.0 {
            return Err("export region must have positive width and height".to_string());
        }
        let width_f = (r.w * scale).round();
        let height_f = (r.h * scale).round();
        if width_f > 8192.0 || height_f > 8192.0 {
            return Err(format!(
                "export dimensions {width_f}x{height_f} exceed maximum 8192x8192"
            ));
        }
        let width = width_f.max(1.0) as u32;
        let height = height_f.max(1.0) as u32;
        let xform = vello_cpu::kurbo::Affine::scale(f64::from(scale))
            * vello_cpu::kurbo::Affine::translate((-f64::from(r.x), -f64::from(r.y)));
        let mut rgba = self.render_rgba8_with_xform(
            doc,
            xform,
            1.0 / f64::from(scale),
            &RenderOverlays::default(),
            width,
            height,
        );
        unpremultiply_rgba8(&mut rgba);
        match format {
            ExportFormat::Png => encode_png_rgba8(&rgba, width, height),
            ExportFormat::Jpg { quality } => {
                let bg = doc
                    .active_page
                    .and_then(|p| doc.pages.get(p))
                    .map(|p| p.background)
                    .unwrap_or_else(|| Color::from_srgb_u8(28, 29, 34, 255));
                encode_jpg_rgba8(&rgba, width, height, bg, quality)
            }
            ExportFormat::WebP => encode_webp_rgba8(&rgba, width, height),
        }
    }

    /// Render the active page into tightly packed premultiplied RGBA8 bytes.
    pub fn render_rgba8(
        &mut self,
        doc: &Document,
        camera: Camera,
        overlays: &RenderOverlays,
        width: u32,
        height: u32,
    ) -> Vec<u8> {
        use vello_cpu::kurbo::Affine;
        let xform = Affine::translate((f64::from(camera.pan_x), f64::from(camera.pan_y)))
            * Affine::scale(f64::from(camera.zoom));
        self.render_rgba8_with_xform(
            doc,
            xform,
            1.0 / f64::from(camera.zoom),
            overlays,
            width,
            height,
        )
    }

    fn render_rgba8_with_xform(
        &mut self,
        doc: &Document,
        xform: vello_cpu::kurbo::Affine,
        inv_zoom: f64,
        overlays: &RenderOverlays,
        width: u32,
        height: u32,
    ) -> Vec<u8> {
        use vello_cpu::color::AlphaColor;
        use vello_cpu::kurbo::{BezPath, Circle, Rect as KRect, Stroke};
        use vello_cpu::{Pixmap, RenderContext};

        let w = width.clamp(1, u16::MAX as u32) as u16;
        let h = height.clamp(1, u16::MAX as u32) as u16;
        let mut ctx = RenderContext::new(w, h);

        let bg = doc
            .active_page
            .and_then(|p| doc.pages.get(p))
            .map(|p| p.background)
            .unwrap_or_else(|| Color::from_srgb_u8(28, 29, 34, 255));
        ctx.set_paint(vc_color(bg, 1.0));
        ctx.fill_rect(&KRect::new(0.0, 0.0, f64::from(w), f64::from(h)));

        ctx.set_transform(xform);

        let mut visited = std::collections::HashSet::new();
        for &id in doc.active_roots() {
            render_node_cpu(
                &mut ctx,
                &mut self.resources,
                &mut self.text_cache,
                doc,
                id,
                xform,
                overlays.editing_text,
                &mut visited,
            );
        }
        ctx.set_transform(xform);

        // Draw individual selection outlines unclipped on top of the scene.
        for &id in &overlays.selected {
            if let Some(node) = doc.nodes.get(id)
                && node.visible
            {
                let b = node.bounds.normalized();
                let krect = KRect::new(
                    f64::from(b.x),
                    f64::from(b.y),
                    f64::from(b.x + b.w),
                    f64::from(b.y + b.h),
                );
                ctx.set_paint(AlphaColor::from_rgba8(99, 102, 241, 200));
                ctx.set_stroke(Stroke::new(1.5 * inv_zoom));
                ctx.stroke_rect(&krect);
            }
        }

        // Unified selection box + 8 corner/edge resize handles
        if let Some(sel_bounds) = doc.selection_bounds(&overlays.selected) {
            let sr = KRect::new(
                f64::from(sel_bounds.x),
                f64::from(sel_bounds.y),
                f64::from(sel_bounds.x + sel_bounds.w),
                f64::from(sel_bounds.y + sel_bounds.h),
            );
            ctx.set_paint(AlphaColor::from_rgba8(99, 102, 241, 255));
            ctx.set_stroke(Stroke::new(1.5 * inv_zoom));
            ctx.stroke_rect(&sr);

            let hs = 4.0 * inv_zoom;
            for (hx, hy) in handle_positions(sel_bounds) {
                let hr = KRect::new(
                    f64::from(hx) - hs,
                    f64::from(hy) - hs,
                    f64::from(hx) + hs,
                    f64::from(hy) + hs,
                );
                ctx.set_paint(AlphaColor::from_rgba8(255, 255, 255, 255));
                ctx.fill_rect(&hr);
                ctx.set_paint(AlphaColor::from_rgba8(99, 102, 241, 255));
                ctx.set_stroke(Stroke::new(1.5 * inv_zoom));
                ctx.stroke_rect(&hr);
            }
        }

        if let Some(marquee) = overlays.marquee_rect {
            let m = marquee.normalized();
            let mr = KRect::new(
                f64::from(m.x),
                f64::from(m.y),
                f64::from(m.x + m.w),
                f64::from(m.y + m.h),
            );
            ctx.set_paint(AlphaColor::from_rgba8(59, 130, 246, 40));
            ctx.fill_rect(&mr);
            ctx.set_paint(AlphaColor::from_rgba8(96, 165, 250, 255));
            ctx.set_stroke(Stroke::new(1.25 * inv_zoom));
            ctx.stroke_rect(&mr);
        }

        if let Some(((sx, sy), (ex, ey))) = overlays.draft_line {
            let mut lp = BezPath::new();
            lp.move_to((f64::from(sx), f64::from(sy)));
            lp.line_to((f64::from(ex), f64::from(ey)));
            ctx.set_paint(AlphaColor::from_rgba8(129, 140, 248, 255));
            ctx.set_stroke(Stroke::new(2.0 * inv_zoom));
            ctx.stroke_path(&lp);
        }

        if let Some(draft) = overlays.draft_rect {
            let dr = KRect::new(
                f64::from(draft.x),
                f64::from(draft.y),
                f64::from(draft.x + draft.w),
                f64::from(draft.y + draft.h),
            );
            ctx.set_paint(AlphaColor::from_rgba8(99, 102, 241, 48));
            ctx.fill_rect(&dr);
            ctx.set_paint(AlphaColor::from_rgba8(129, 140, 248, 255));
            ctx.set_stroke(Stroke::new(1.5 * inv_zoom));
            ctx.stroke_rect(&dr);
        }

        if let Some(pen) = &overlays.pen_preview {
            let path = pen.network.to_bez_path();
            if !pen.network.segments.is_empty() {
                ctx.set_paint(AlphaColor::from_rgba8(129, 140, 248, 255));
                ctx.set_stroke(Stroke::new(2.0 * inv_zoom));
                ctx.stroke_path(&path);
            }
            if let Some(last) = pen.network.vertices.last() {
                let target = if pen.snap_close {
                    pen.network.vertices.first().map(|v| (v.pos.x, v.pos.y))
                } else {
                    pen.cursor
                };
                if let Some((tx, ty)) = target {
                    let mut preview = BezPath::new();
                    preview.move_to(last.pos.to_kurbo());
                    let t = pen.pending_out_tangent;
                    if t.x.abs() > f32::EPSILON || t.y.abs() > f32::EPSILON {
                        let c1 = (f64::from(last.pos.x + t.x), f64::from(last.pos.y + t.y));
                        preview.curve_to(
                            c1,
                            (f64::from(tx), f64::from(ty)),
                            (f64::from(tx), f64::from(ty)),
                        );
                    } else {
                        preview.line_to((f64::from(tx), f64::from(ty)));
                    }
                    ctx.set_paint(AlphaColor::from_rgba8(165, 180, 252, 210));
                    ctx.set_stroke(Stroke::new(1.5 * inv_zoom));
                    ctx.stroke_path(&preview);
                }

                let t = pen.pending_out_tangent;
                if t.x.abs() > f32::EPSILON || t.y.abs() > f32::EPSILON {
                    let out = (f64::from(last.pos.x + t.x), f64::from(last.pos.y + t.y));
                    let opp = (f64::from(last.pos.x - t.x), f64::from(last.pos.y - t.y));
                    let mut hline = BezPath::new();
                    hline.move_to(opp);
                    hline.line_to(out);
                    ctx.set_paint(AlphaColor::from_rgba8(148, 163, 184, 220));
                    ctx.set_stroke(Stroke::new(1.0 * inv_zoom));
                    ctx.stroke_path(&hline);
                    for pt in [out, opp] {
                        let dot = circle_to_path(Circle::new(pt, 3.0 * inv_zoom));
                        ctx.set_paint(AlphaColor::from_rgba8(129, 140, 248, 255));
                        ctx.fill_path(&dot);
                    }
                }
            }

            let vs = 3.5 * inv_zoom;
            for (idx, v) in pen.network.vertices.iter().enumerate() {
                let vr = KRect::new(
                    f64::from(v.pos.x) - vs,
                    f64::from(v.pos.y) - vs,
                    f64::from(v.pos.x) + vs,
                    f64::from(v.pos.y) + vs,
                );
                if idx == 0 && pen.snap_close {
                    let ring = circle_to_path(Circle::new(v.pos.to_kurbo(), 8.0 * inv_zoom));
                    ctx.set_paint(AlphaColor::from_rgba8(99, 102, 241, 255));
                    ctx.set_stroke(Stroke::new(2.0 * inv_zoom));
                    ctx.stroke_path(&ring);
                }
                ctx.set_paint(AlphaColor::from_rgba8(255, 255, 255, 255));
                ctx.fill_rect(&vr);
                ctx.set_paint(AlphaColor::from_rgba8(99, 102, 241, 255));
                ctx.set_stroke(Stroke::new(1.5 * inv_zoom));
                ctx.stroke_rect(&vr);
            }
        }

        let mut target = Pixmap::new(w, h);
        ctx.flush();
        ctx.render(&mut target, &mut self.resources);
        target
            .data()
            .iter()
            .flat_map(|p| [p.r, p.g, p.b, p.a])
            .collect()
    }
}

/// Compute-centric primary GPU renderer (`vello 0.12.1` on `wgpu 30`).
///
/// Owns its own `wgpu` renderer pipeline and outputs to a `STORAGE_BINDING`
/// `Rgba8Unorm` texture suitable for zero-copy embedding inside `vekta-ui`.
pub struct VelloGpuRenderer {
    renderer: vello::Renderer,
    text_cache: TextLayoutCache,
    texture: Option<wgpu::Texture>,
    view: Option<wgpu::TextureView>,
    size: (u32, u32),
}

impl VelloGpuRenderer {
    /// Initialize a Vello compute renderer on an existing `wgpu 30` device.
    pub fn new(device: &wgpu::Device) -> Result<Self, String> {
        let renderer = vello::Renderer::new(
            device,
            vello::RendererOptions {
                use_cpu: false,
                antialiasing_support: vello::AaSupport::area_only(),
                num_init_threads: std::num::NonZeroUsize::new(1),
                ..Default::default()
            },
        )
        .map_err(|e| format!("vello init failed: {e}"))?;
        Ok(Self {
            renderer,
            text_cache: TextLayoutCache::new(),
            texture: None,
            view: None,
            size: (0, 0),
        })
    }

    /// Render the active document page into the owned GPU texture, returning its view
    /// and whether the backing texture was newly created/resized.
    pub fn render_to_texture(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        doc: &Document,
        camera: Camera,
        overlays: &RenderOverlays,
        size: (u32, u32),
    ) -> Result<(&wgpu::TextureView, bool), String> {
        use vello::kurbo::{Affine, BezPath, Circle, Rect as KRect, Stroke};
        use vello::peniko::{Color as PColor, Fill as PFill};

        let w = size.0.max(1);
        let h = size.1.max(1);
        let mut recreated = false;
        if self.size != (w, h) || self.view.is_none() {
            let tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("vekta_vello_target"),
                size: wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::STORAGE_BINDING
                    | wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            self.view = Some(tex.create_view(&Default::default()));
            self.texture = Some(tex);
            self.size = (w, h);
            recreated = true;
        }

        let mut scene = vello::Scene::new();
        let inv_zoom = 1.0 / f64::from(camera.zoom);
        let xform = Affine::translate((f64::from(camera.pan_x), f64::from(camera.pan_y)))
            * Affine::scale(f64::from(camera.zoom));

        let mut visited = std::collections::HashSet::new();
        for &id in doc.active_roots() {
            render_node_gpu(
                &mut scene,
                &mut self.text_cache,
                doc,
                id,
                xform,
                overlays.editing_text,
                &mut visited,
            );
        }

        // Draw individual selection outlines unclipped on top of the scene.
        for &id in &overlays.selected {
            if let Some(node) = doc.nodes.get(id)
                && node.visible
            {
                let b = node.bounds.normalized();
                let krect = KRect::new(
                    f64::from(b.x),
                    f64::from(b.y),
                    f64::from(b.x + b.w),
                    f64::from(b.y + b.h),
                );
                scene.stroke(
                    &Stroke::new(1.5 * inv_zoom),
                    xform,
                    PColor::from_rgba8(99, 102, 241, 200),
                    None,
                    &krect,
                );
            }
        }

        // Unified selection box + 8 corner/edge resize handles
        if let Some(sel_bounds) = doc.selection_bounds(&overlays.selected) {
            let sr = KRect::new(
                f64::from(sel_bounds.x),
                f64::from(sel_bounds.y),
                f64::from(sel_bounds.x + sel_bounds.w),
                f64::from(sel_bounds.y + sel_bounds.h),
            );
            scene.stroke(
                &Stroke::new(1.5 * inv_zoom),
                xform,
                PColor::from_rgba8(99, 102, 241, 255),
                None,
                &sr,
            );
            let hs = 4.0 * inv_zoom;
            for (hx, hy) in handle_positions(sel_bounds) {
                let hr = KRect::new(
                    f64::from(hx) - hs,
                    f64::from(hy) - hs,
                    f64::from(hx) + hs,
                    f64::from(hy) + hs,
                );
                scene.fill(
                    PFill::NonZero,
                    xform,
                    PColor::from_rgba8(255, 255, 255, 255),
                    None,
                    &hr,
                );
                scene.stroke(
                    &Stroke::new(1.5 * inv_zoom),
                    xform,
                    PColor::from_rgba8(99, 102, 241, 255),
                    None,
                    &hr,
                );
            }
        }

        if let Some(marquee) = overlays.marquee_rect {
            let m = marquee.normalized();
            let mr = KRect::new(
                f64::from(m.x),
                f64::from(m.y),
                f64::from(m.x + m.w),
                f64::from(m.y + m.h),
            );
            scene.fill(
                PFill::NonZero,
                xform,
                PColor::from_rgba8(59, 130, 246, 40),
                None,
                &mr,
            );
            scene.stroke(
                &Stroke::new(1.25 * inv_zoom),
                xform,
                PColor::from_rgba8(96, 165, 250, 255),
                None,
                &mr,
            );
        }

        if let Some(((sx, sy), (ex, ey))) = overlays.draft_line {
            let mut lp = BezPath::new();
            lp.move_to((f64::from(sx), f64::from(sy)));
            lp.line_to((f64::from(ex), f64::from(ey)));
            scene.stroke(
                &Stroke::new(2.0 * inv_zoom),
                xform,
                PColor::from_rgba8(129, 140, 248, 255),
                None,
                &lp,
            );
        }

        if let Some(draft) = overlays.draft_rect {
            let dr = KRect::new(
                f64::from(draft.x),
                f64::from(draft.y),
                f64::from(draft.x + draft.w),
                f64::from(draft.y + draft.h),
            );
            scene.fill(
                PFill::NonZero,
                xform,
                PColor::from_rgba8(99, 102, 241, 48),
                None,
                &dr,
            );
            scene.stroke(
                &Stroke::new(1.5 * inv_zoom),
                xform,
                PColor::from_rgba8(129, 140, 248, 255),
                None,
                &dr,
            );
        }

        if let Some(pen) = &overlays.pen_preview {
            let path = pen.network.to_bez_path();
            if !pen.network.segments.is_empty() {
                scene.stroke(
                    &Stroke::new(2.0 * inv_zoom),
                    xform,
                    PColor::from_rgba8(129, 140, 248, 255),
                    None,
                    &path,
                );
            }
            if let Some(last) = pen.network.vertices.last() {
                let target = if pen.snap_close {
                    pen.network.vertices.first().map(|v| (v.pos.x, v.pos.y))
                } else {
                    pen.cursor
                };
                if let Some((tx, ty)) = target {
                    let mut preview = BezPath::new();
                    preview.move_to(last.pos.to_kurbo());
                    let t = pen.pending_out_tangent;
                    if t.x.abs() > f32::EPSILON || t.y.abs() > f32::EPSILON {
                        let c1 = (f64::from(last.pos.x + t.x), f64::from(last.pos.y + t.y));
                        preview.curve_to(
                            c1,
                            (f64::from(tx), f64::from(ty)),
                            (f64::from(tx), f64::from(ty)),
                        );
                    } else {
                        preview.line_to((f64::from(tx), f64::from(ty)));
                    }
                    scene.stroke(
                        &Stroke::new(1.5 * inv_zoom),
                        xform,
                        PColor::from_rgba8(165, 180, 252, 210),
                        None,
                        &preview,
                    );
                }
                let t = pen.pending_out_tangent;
                if t.x.abs() > f32::EPSILON || t.y.abs() > f32::EPSILON {
                    let out = (f64::from(last.pos.x + t.x), f64::from(last.pos.y + t.y));
                    let opp = (f64::from(last.pos.x - t.x), f64::from(last.pos.y - t.y));
                    let mut hline = BezPath::new();
                    hline.move_to(opp);
                    hline.line_to(out);
                    scene.stroke(
                        &Stroke::new(1.0 * inv_zoom),
                        xform,
                        PColor::from_rgba8(148, 163, 184, 220),
                        None,
                        &hline,
                    );
                    for pt in [out, opp] {
                        let dot = Circle::new(pt, 3.0 * inv_zoom);
                        scene.fill(
                            PFill::NonZero,
                            xform,
                            PColor::from_rgba8(129, 140, 248, 255),
                            None,
                            &dot,
                        );
                    }
                }
            }
            let vs = 3.5 * inv_zoom;
            for (idx, v) in pen.network.vertices.iter().enumerate() {
                let vr = KRect::new(
                    f64::from(v.pos.x) - vs,
                    f64::from(v.pos.y) - vs,
                    f64::from(v.pos.x) + vs,
                    f64::from(v.pos.y) + vs,
                );
                if idx == 0 && pen.snap_close {
                    let ring = Circle::new(v.pos.to_kurbo(), 8.0 * inv_zoom);
                    scene.stroke(
                        &Stroke::new(2.0 * inv_zoom),
                        xform,
                        PColor::from_rgba8(99, 102, 241, 255),
                        None,
                        &ring,
                    );
                }
                scene.fill(
                    PFill::NonZero,
                    xform,
                    PColor::from_rgba8(255, 255, 255, 255),
                    None,
                    &vr,
                );
                scene.stroke(
                    &Stroke::new(1.5 * inv_zoom),
                    xform,
                    PColor::from_rgba8(99, 102, 241, 255),
                    None,
                    &vr,
                );
            }
        }

        let bg = doc
            .active_page
            .and_then(|p| doc.pages.get(p))
            .map(|p| p.background)
            .unwrap_or_else(|| Color::from_srgb_u8(28, 29, 34, 255));
        let view = self.view.as_ref().expect("view created");
        self.renderer
            .render_to_texture(
                device,
                queue,
                &scene,
                view,
                &vello::RenderParams {
                    base_color: v_color(bg, 1.0),
                    width: w,
                    height: h,
                    antialiasing_method: vello::AaConfig::Area,
                },
            )
            .map_err(|e| format!("vello render failed: {e}"))?;
        Ok((view, recreated))
    }
}

#[allow(clippy::too_many_arguments)]
fn render_node_cpu(
    ctx: &mut vello_cpu::RenderContext,
    resources: &mut vello_cpu::Resources,
    text_cache: &mut TextLayoutCache,
    doc: &Document,
    id: NodeId,
    base_xform: vello_cpu::kurbo::Affine,
    editing_text: Option<NodeId>,
    visited: &mut std::collections::HashSet<NodeId>,
) {
    use vello_cpu::kurbo::{Affine, BezPath, Rect as KRect, Stroke};

    if !visited.insert(id) {
        return;
    }
    let Some(node) = doc.nodes.get(id) else {
        return;
    };
    if !node.visible {
        return;
    }
    let b = node.bounds.normalized();
    let krect = KRect::new(
        f64::from(b.x),
        f64::from(b.y),
        f64::from(b.x + b.w),
        f64::from(b.y + b.h),
    );
    match &node.kind {
        NodeKind::Frame { clip_content } => {
            if let Some(fill) = node.fill {
                ctx.set_paint(vc_color(fill, node.opacity));
                ctx.fill_rect(&krect);
            }
            if !node.children.is_empty() {
                if *clip_content {
                    let mut clip = BezPath::new();
                    clip.move_to((krect.x0, krect.y0));
                    clip.line_to((krect.x1, krect.y0));
                    clip.line_to((krect.x1, krect.y1));
                    clip.line_to((krect.x0, krect.y1));
                    clip.close_path();
                    ctx.push_clip_layer(&clip);
                }
                for &child in &node.children {
                    render_node_cpu(
                        ctx,
                        resources,
                        text_cache,
                        doc,
                        child,
                        base_xform,
                        editing_text,
                        visited,
                    );
                }
                if *clip_content {
                    ctx.pop_layer();
                }
            }
            if let Some((sc, sw)) = node.stroke {
                ctx.set_paint(vc_color(sc, node.opacity));
                ctx.set_stroke(Stroke::new(f64::from(sw)));
                ctx.stroke_rect(&krect);
            }
        }
        NodeKind::Group => {
            for &child in &node.children {
                render_node_cpu(
                    ctx,
                    resources,
                    text_cache,
                    doc,
                    child,
                    base_xform,
                    editing_text,
                    visited,
                );
            }
        }
        NodeKind::Rect {
            corner_radius,
            corner_smoothing,
        } => {
            let mut path = squircle_rect_path(b.w, b.h, *corner_radius, *corner_smoothing);
            path.apply_affine(Affine::translate((f64::from(b.x), f64::from(b.y))));
            if let Some(fill) = node.fill {
                ctx.set_paint(vc_color(fill, node.opacity));
                ctx.fill_path(&path);
            }
            if let Some((sc, sw)) = node.stroke {
                ctx.set_paint(vc_color(sc, node.opacity));
                ctx.set_stroke(Stroke::new(f64::from(sw)));
                ctx.stroke_path(&path);
            }
        }
        NodeKind::Ellipse {
            start_angle,
            sweep_angle,
            inner_ratio,
        } => {
            let mut path = ellipse_arc_path(b.w, b.h, *start_angle, *sweep_angle, *inner_ratio);
            path.apply_affine(Affine::translate((f64::from(b.x), f64::from(b.y))));
            if let Some(fill) = node.fill {
                ctx.set_paint(vc_color(fill, node.opacity));
                ctx.fill_path(&path);
            }
            if let Some((sc, sw)) = node.stroke {
                ctx.set_paint(vc_color(sc, node.opacity));
                ctx.set_stroke(Stroke::new(f64::from(sw)));
                ctx.stroke_path(&path);
            }
        }
        NodeKind::Polygon {
            sides,
            corner_radius,
        } => {
            let mut path = polygon_path(b.w, b.h, *sides, *corner_radius);
            path.apply_affine(Affine::translate((f64::from(b.x), f64::from(b.y))));
            if let Some(fill) = node.fill {
                ctx.set_paint(vc_color(fill, node.opacity));
                ctx.fill_path(&path);
            }
            if let Some((sc, sw)) = node.stroke {
                ctx.set_paint(vc_color(sc, node.opacity));
                ctx.set_stroke(Stroke::new(f64::from(sw)));
                ctx.stroke_path(&path);
            }
        }
        NodeKind::Star {
            points,
            inner_ratio,
            corner_radius,
        } => {
            let mut path = star_path(b.w, b.h, *points, *inner_ratio, *corner_radius);
            path.apply_affine(Affine::translate((f64::from(b.x), f64::from(b.y))));
            if let Some(fill) = node.fill {
                ctx.set_paint(vc_color(fill, node.opacity));
                ctx.fill_path(&path);
            }
            if let Some((sc, sw)) = node.stroke {
                ctx.set_paint(vc_color(sc, node.opacity));
                ctx.set_stroke(Stroke::new(f64::from(sw)));
                ctx.stroke_path(&path);
            }
        }
        NodeKind::Line { flip_x, flip_y } => {
            let mut path = line_path(b.w, b.h, *flip_x, *flip_y);
            path.apply_affine(Affine::translate((f64::from(b.x), f64::from(b.y))));
            if let Some((sc, sw)) = node.stroke {
                ctx.set_paint(vc_color(sc, node.opacity));
                ctx.set_stroke(Stroke::new(f64::from(sw)));
                ctx.stroke_path(&path);
            }
        }
        NodeKind::Arrow { flip_x, flip_y } => {
            let sw = node.stroke.map(|(_, w)| w).unwrap_or(2.0);
            let mut path = arrow_path(b.w, b.h, *flip_x, *flip_y, (sw * 5.0).max(10.0));
            path.apply_affine(Affine::translate((f64::from(b.x), f64::from(b.y))));
            if let Some((sc, sw)) = node.stroke {
                ctx.set_paint(vc_color(sc, node.opacity));
                ctx.set_stroke(Stroke::new(f64::from(sw)));
                ctx.stroke_path(&path);
            }
        }
        NodeKind::Vector { network } => {
            let path = scaled_vector_path_cpu(network, b);
            if let Some(fill) = node.fill {
                ctx.set_paint(vc_color(fill, node.opacity));
                ctx.fill_path(&path);
            }
            if let Some((sc, sw)) = node.stroke {
                ctx.set_paint(vc_color(sc, node.opacity));
                ctx.set_stroke(Stroke::new(f64::from(sw)));
                ctx.stroke_path(&path);
            }
        }
        NodeKind::Text {
            content,
            font_family,
            font_size,
            font_weight,
            italic,
            line_height,
            letter_spacing,
            align,
            resize_mode,
        } => {
            if editing_text == Some(id) {
                return;
            }
            let Some(fill) = node.fill else {
                return;
            };
            if content.is_empty() {
                return;
            }
            let runs = text_cache.get_or_shape(
                content,
                font_family,
                *font_size,
                *font_weight,
                *italic,
                *line_height,
                *letter_spacing,
                *align,
                *resize_mode,
                b.w,
            );
            let clip_fixed = matches!(resize_mode, TextResizeMode::Fixed);
            if clip_fixed {
                let mut clip = BezPath::new();
                clip.move_to((krect.x0, krect.y0));
                clip.line_to((krect.x1, krect.y0));
                clip.line_to((krect.x1, krect.y1));
                clip.line_to((krect.x0, krect.y1));
                clip.close_path();
                ctx.push_clip_layer(&clip);
            }
            ctx.set_paint(vc_color(fill, node.opacity));
            ctx.set_transform(base_xform * Affine::translate((f64::from(b.x), f64::from(b.y))));
            for run in runs {
                let font_data =
                    vello_cpu::peniko::FontData::new(run.font_blob.clone(), run.font_index);
                let mut builder = ctx
                    .glyph_run(resources, &font_data)
                    .font_size(run.font_size)
                    .hint(false)
                    .normalized_coords(&run.coords);
                if let Some(skew_x) = run.skew_x {
                    builder = builder.glyph_transform(Affine::skew(skew_x, 0.0));
                }
                let glyphs = run
                    .glyphs
                    .iter()
                    .copied()
                    .map(|(id, x, y)| vello_cpu::Glyph { id, x, y });
                let _ = builder.fill_glyphs(glyphs);
            }
            ctx.set_transform(base_xform);
            if clip_fixed {
                ctx.pop_layer();
            }
        }
    }
}

fn render_node_gpu(
    scene: &mut vello::Scene,
    text_cache: &mut TextLayoutCache,
    doc: &Document,
    id: NodeId,
    xform: vello::kurbo::Affine,
    editing_text: Option<NodeId>,
    visited: &mut std::collections::HashSet<NodeId>,
) {
    use vello::kurbo::{Affine, Rect as KRect, Stroke};
    use vello::peniko::Fill as PFill;

    if !visited.insert(id) {
        return;
    }
    let Some(node) = doc.nodes.get(id) else {
        return;
    };
    if !node.visible {
        return;
    }
    let b = node.bounds.normalized();
    let krect = KRect::new(
        f64::from(b.x),
        f64::from(b.y),
        f64::from(b.x + b.w),
        f64::from(b.y + b.h),
    );
    match &node.kind {
        NodeKind::Frame { clip_content } => {
            if let Some(fill) = node.fill {
                scene.fill(
                    PFill::NonZero,
                    xform,
                    v_color(fill, node.opacity),
                    None,
                    &krect,
                );
            }
            if !node.children.is_empty() {
                if *clip_content {
                    scene.push_clip_layer(PFill::NonZero, xform, &krect);
                }
                for &child in &node.children {
                    render_node_gpu(scene, text_cache, doc, child, xform, editing_text, visited);
                }
                if *clip_content {
                    scene.pop_layer();
                }
            }
            if let Some((sc, sw)) = node.stroke {
                scene.stroke(
                    &Stroke::new(f64::from(sw)),
                    xform,
                    v_color(sc, node.opacity),
                    None,
                    &krect,
                );
            }
        }
        NodeKind::Group => {
            for &child in &node.children {
                render_node_gpu(scene, text_cache, doc, child, xform, editing_text, visited);
            }
        }
        NodeKind::Rect {
            corner_radius,
            corner_smoothing,
        } => {
            let mut path = squircle_rect_path(b.w, b.h, *corner_radius, *corner_smoothing);
            path.apply_affine(Affine::translate((f64::from(b.x), f64::from(b.y))));
            if let Some(fill) = node.fill {
                scene.fill(
                    PFill::NonZero,
                    xform,
                    v_color(fill, node.opacity),
                    None,
                    &path,
                );
            }
            if let Some((sc, sw)) = node.stroke {
                scene.stroke(
                    &Stroke::new(f64::from(sw)),
                    xform,
                    v_color(sc, node.opacity),
                    None,
                    &path,
                );
            }
        }
        NodeKind::Ellipse {
            start_angle,
            sweep_angle,
            inner_ratio,
        } => {
            let mut path = ellipse_arc_path(b.w, b.h, *start_angle, *sweep_angle, *inner_ratio);
            path.apply_affine(Affine::translate((f64::from(b.x), f64::from(b.y))));
            if let Some(fill) = node.fill {
                scene.fill(
                    PFill::NonZero,
                    xform,
                    v_color(fill, node.opacity),
                    None,
                    &path,
                );
            }
            if let Some((sc, sw)) = node.stroke {
                scene.stroke(
                    &Stroke::new(f64::from(sw)),
                    xform,
                    v_color(sc, node.opacity),
                    None,
                    &path,
                );
            }
        }
        NodeKind::Polygon {
            sides,
            corner_radius,
        } => {
            let mut path = polygon_path(b.w, b.h, *sides, *corner_radius);
            path.apply_affine(Affine::translate((f64::from(b.x), f64::from(b.y))));
            if let Some(fill) = node.fill {
                scene.fill(
                    PFill::NonZero,
                    xform,
                    v_color(fill, node.opacity),
                    None,
                    &path,
                );
            }
            if let Some((sc, sw)) = node.stroke {
                scene.stroke(
                    &Stroke::new(f64::from(sw)),
                    xform,
                    v_color(sc, node.opacity),
                    None,
                    &path,
                );
            }
        }
        NodeKind::Star {
            points,
            inner_ratio,
            corner_radius,
        } => {
            let mut path = star_path(b.w, b.h, *points, *inner_ratio, *corner_radius);
            path.apply_affine(Affine::translate((f64::from(b.x), f64::from(b.y))));
            if let Some(fill) = node.fill {
                scene.fill(
                    PFill::NonZero,
                    xform,
                    v_color(fill, node.opacity),
                    None,
                    &path,
                );
            }
            if let Some((sc, sw)) = node.stroke {
                scene.stroke(
                    &Stroke::new(f64::from(sw)),
                    xform,
                    v_color(sc, node.opacity),
                    None,
                    &path,
                );
            }
        }
        NodeKind::Line { flip_x, flip_y } => {
            let mut path = line_path(b.w, b.h, *flip_x, *flip_y);
            path.apply_affine(Affine::translate((f64::from(b.x), f64::from(b.y))));
            if let Some((sc, sw)) = node.stroke {
                scene.stroke(
                    &Stroke::new(f64::from(sw)),
                    xform,
                    v_color(sc, node.opacity),
                    None,
                    &path,
                );
            }
        }
        NodeKind::Arrow { flip_x, flip_y } => {
            let sw = node.stroke.map(|(_, w)| w).unwrap_or(2.0);
            let mut path = arrow_path(b.w, b.h, *flip_x, *flip_y, (sw * 5.0).max(10.0));
            path.apply_affine(Affine::translate((f64::from(b.x), f64::from(b.y))));
            if let Some((sc, sw)) = node.stroke {
                scene.stroke(
                    &Stroke::new(f64::from(sw)),
                    xform,
                    v_color(sc, node.opacity),
                    None,
                    &path,
                );
            }
        }
        NodeKind::Vector { network } => {
            let path = scaled_vector_path_gpu(network, b);
            if let Some(fill) = node.fill {
                scene.fill(
                    PFill::NonZero,
                    xform,
                    v_color(fill, node.opacity),
                    None,
                    &path,
                );
            }
            if let Some((sc, sw)) = node.stroke {
                scene.stroke(
                    &Stroke::new(f64::from(sw)),
                    xform,
                    v_color(sc, node.opacity),
                    None,
                    &path,
                );
            }
        }
        NodeKind::Text {
            content,
            font_family,
            font_size,
            font_weight,
            italic,
            line_height,
            letter_spacing,
            align,
            resize_mode,
        } => {
            if editing_text == Some(id) {
                return;
            }
            let Some(fill) = node.fill else {
                return;
            };
            if content.is_empty() {
                return;
            }
            let runs = text_cache.get_or_shape(
                content,
                font_family,
                *font_size,
                *font_weight,
                *italic,
                *line_height,
                *letter_spacing,
                *align,
                *resize_mode,
                b.w,
            );
            let clip_fixed = matches!(resize_mode, TextResizeMode::Fixed);
            if clip_fixed {
                scene.push_clip_layer(PFill::NonZero, xform, &krect);
            }
            let text_xform = xform * Affine::translate((f64::from(b.x), f64::from(b.y)));
            let brush = v_color(fill, node.opacity);
            for run in runs {
                let font_data = vello::peniko::FontData::new(run.font_blob.clone(), run.font_index);
                let glyphs = run
                    .glyphs
                    .iter()
                    .copied()
                    .map(|(id, x, y)| vello::Glyph { id, x, y });
                let glyph_xform = run.skew_x.map(|skew_x| Affine::skew(skew_x, 0.0));
                scene
                    .draw_glyphs(&font_data)
                    .font_size(run.font_size)
                    .transform(text_xform)
                    .glyph_transform(glyph_xform)
                    .normalized_coords(&run.coords)
                    .brush(brush)
                    .draw(PFill::NonZero, glyphs);
            }
            if clip_fixed {
                scene.pop_layer();
            }
        }
    }
}

fn scaled_vector_path_cpu(network: &VectorNetwork, bounds: Rect) -> vello_cpu::kurbo::BezPath {
    use vello_cpu::kurbo::Affine;
    let mut path = network.to_bez_path();
    let b = bounds.normalized();
    if let Some((min, max)) = network.bounds() {
        let nw = max.x - min.x;
        let nh = max.y - min.y;
        let sx = if nw > f32::EPSILON {
            f64::from(b.w / nw)
        } else {
            1.0
        };
        let sy = if nh > f32::EPSILON {
            f64::from(b.h / nh)
        } else {
            1.0
        };
        let affine = Affine::translate((f64::from(b.x), f64::from(b.y)))
            * Affine::scale_non_uniform(sx, sy)
            * Affine::translate((-f64::from(min.x), -f64::from(min.y)));
        path.apply_affine(affine);
    } else {
        path.apply_affine(Affine::translate((f64::from(b.x), f64::from(b.y))));
    }
    path
}

fn scaled_vector_path_gpu(network: &VectorNetwork, bounds: Rect) -> vello::kurbo::BezPath {
    use vello::kurbo::Affine;
    let mut path = network.to_bez_path();
    let b = bounds.normalized();
    if let Some((min, max)) = network.bounds() {
        let nw = max.x - min.x;
        let nh = max.y - min.y;
        let sx = if nw > f32::EPSILON {
            f64::from(b.w / nw)
        } else {
            1.0
        };
        let sy = if nh > f32::EPSILON {
            f64::from(b.h / nh)
        } else {
            1.0
        };
        let affine = Affine::translate((f64::from(b.x), f64::from(b.y)))
            * Affine::scale_non_uniform(sx, sy)
            * Affine::translate((-f64::from(min.x), -f64::from(min.y)));
        path.apply_affine(affine);
    } else {
        path.apply_affine(Affine::translate((f64::from(b.x), f64::from(b.y))));
    }
    path
}

fn unpremultiply_rgba8(rgba: &mut [u8]) {
    for px in rgba.as_chunks_mut::<4>().0 {
        let a = px[3];
        if a > 0 && a < 255 {
            let af = u16::from(a);
            px[0] = ((u16::from(px[0]) * 255 + af / 2) / af).min(255) as u8;
            px[1] = ((u16::from(px[1]) * 255 + af / 2) / af).min(255) as u8;
            px[2] = ((u16::from(px[2]) * 255 + af / 2) / af).min(255) as u8;
        }
    }
}

fn encode_png_rgba8(rgba: &[u8], width: u32, height: u32) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder
            .write_header()
            .map_err(|e| format!("png header error: {e}"))?;
        writer
            .write_image_data(rgba)
            .map_err(|e| format!("png encode error: {e}"))?;
    }
    Ok(out)
}

fn encode_jpg_rgba8(
    rgba: &[u8],
    width: u32,
    height: u32,
    bg: Color,
    quality: u8,
) -> Result<Vec<u8>, String> {
    let w = u16::try_from(width).map_err(|_| format!("jpeg width {width} exceeds u16::MAX"))?;
    let h = u16::try_from(height).map_err(|_| format!("jpeg height {height} exceeds u16::MAX"))?;
    let [br, bg_g, bb, _] = bg.to_srgb_u8();
    let mut rgb = Vec::with_capacity((width * height * 3) as usize);
    for px in rgba.as_chunks::<4>().0 {
        let a = f32::from(px[3]) / 255.0;
        let inv = 1.0 - a;
        rgb.push((f32::from(px[0]) * a + f32::from(br) * inv).round() as u8);
        rgb.push((f32::from(px[1]) * a + f32::from(bg_g) * inv).round() as u8);
        rgb.push((f32::from(px[2]) * a + f32::from(bb) * inv).round() as u8);
    }
    let mut out = Vec::new();
    let encoder = jpeg_encoder::Encoder::new(&mut out, quality.clamp(1, 100));
    encoder
        .encode(&rgb, w, h, jpeg_encoder::ColorType::Rgb)
        .map_err(|e| format!("jpeg encode error: {e}"))?;
    Ok(out)
}

fn encode_webp_rgba8(rgba: &[u8], width: u32, height: u32) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let encoder = image_webp::WebPEncoder::new(&mut out);
    encoder
        .encode(rgba, width, height, image_webp::ColorType::Rgba8)
        .map_err(|e| format!("webp encode error: {e}"))?;
    Ok(out)
}

fn vc_color(c: Color, opacity: f32) -> vello_cpu::color::AlphaColor<vello_cpu::color::Srgb> {
    let [r, g, b, a] = c.to_srgb_u8();
    vello_cpu::color::AlphaColor::from_rgba8(r, g, b, (f32::from(a) * opacity).round() as u8)
}

fn v_color(c: Color, opacity: f32) -> vello::peniko::Color {
    let [r, g, b, a] = c.to_srgb_u8();
    vello::peniko::Color::from_rgba8(r, g, b, (f32::from(a) * opacity).round() as u8)
}

fn circle_to_path(c: vello_cpu::kurbo::Circle) -> vello_cpu::kurbo::BezPath {
    use vello_cpu::kurbo::Shape;
    c.to_path(0.25)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_fallback_renders_starter_frame() {
        let doc = Document::starter();
        let mut renderer = VelloCpuRenderer::new();
        let rgba =
            renderer.render_rgba8(&doc, Camera::default(), &RenderOverlays::default(), 64, 64);
        assert_eq!(rgba.len(), 64 * 64 * 4);
    }

    #[test]
    fn cpu_fallback_renders_selection_handles_marquee_and_pen_preview() {
        let doc = Document::starter();
        let mut renderer = VelloCpuRenderer::new();
        let mut net = VectorNetwork::default();
        net.vertices.push(vekta_vector::VectorVertex {
            pos: Vec2::new(10.0, 10.0),
            corner_radius: 0.0,
            mirroring: vekta_vector::HandleMirroring::None,
        });
        net.vertices.push(vekta_vector::VectorVertex {
            pos: Vec2::new(50.0, 40.0),
            corner_radius: 0.0,
            mirroring: vekta_vector::HandleMirroring::None,
        });
        net.segments.push(vekta_vector::VectorSegment {
            start: 0,
            end: 1,
            tangent_start: Vec2::new(0.0, 0.0),
            tangent_end: Vec2::new(0.0, 0.0),
        });
        let frame_id = doc.active_roots()[0];
        let overlays = RenderOverlays {
            selected: doc.nodes[frame_id].children[0..2].to_vec(),
            draft_rect: None,
            draft_line: Some(((10.0, 10.0), (90.0, 50.0))),
            marquee_rect: Some(Rect::new(20.0, 20.0, 80.0, 60.0)),
            pen_preview: Some(PenPreview {
                network: net,
                cursor: Some((12.0, 12.0)),
                pending_out_tangent: Vec2::new(10.0, -5.0),
                snap_close: true,
            }),
            editing_text: None,
        };
        let rgba = renderer.render_rgba8(&doc, Camera::default(), &overlays, 128, 128);
        assert_eq!(rgba.len(), 128 * 128 * 4);
    }

    #[test]
    fn scaled_vector_path_matches_resized_bounds() {
        let net = VectorNetwork::rectangle(40.0, 20.0);
        let resized = Rect::new(100.0, 50.0, 120.0, 80.0);
        let path_cpu = scaled_vector_path_cpu(&net, resized);
        let path_gpu = scaled_vector_path_gpu(&net, resized);
        {
            use vello_cpu::kurbo::Shape;
            let bb = path_cpu.bounding_box();
            assert!((bb.x0 - 100.0).abs() < 1e-3);
            assert!((bb.y0 - 50.0).abs() < 1e-3);
            assert!((bb.x1 - 220.0).abs() < 1e-3);
            assert!((bb.y1 - 130.0).abs() < 1e-3);
        }
        {
            use vello::kurbo::Shape;
            let bb = path_gpu.bounding_box();
            assert!((bb.x0 - 100.0).abs() < 1e-3);
            assert!((bb.y0 - 50.0).abs() < 1e-3);
            assert!((bb.x1 - 220.0).abs() < 1e-3);
            assert!((bb.y1 - 130.0).abs() < 1e-3);
        }
    }

    #[test]
    fn frame_clip_content_clips_overflowing_child() {
        let mut doc = Document::new("Clip Test");
        let page = doc.active_page.expect("page");
        doc.pages[page].background = Color::from_srgb_u8(0, 0, 0, 255);
        let frame_id = doc.insert_root_node(
            page,
            vekta_core::Node {
                name: "Frame".into(),
                kind: NodeKind::Frame { clip_content: true },
                bounds: Rect::new(0.0, 0.0, 32.0, 64.0),
                fill: Some(Color::from_srgb_u8(20, 20, 20, 255)),
                stroke: None,
                opacity: 1.0,
                visible: true,
                locked: false,
                parent: None,
                children: Vec::new(),
            },
        );
        doc.insert_child_node(
            frame_id,
            vekta_core::Node {
                name: "Overflow".into(),
                kind: NodeKind::Rect {
                    corner_radius: 0.0,
                    corner_smoothing: 0.0,
                },
                bounds: Rect::new(16.0, 0.0, 40.0, 64.0),
                fill: Some(Color::from_srgb_u8(255, 0, 0, 255)),
                stroke: None,
                opacity: 1.0,
                visible: true,
                locked: false,
                parent: Some(frame_id),
                children: Vec::new(),
            },
        );
        let mut renderer = VelloCpuRenderer::new();
        let clipped =
            renderer.render_rgba8(&doc, Camera::default(), &RenderOverlays::default(), 64, 64);
        // Pixel at (48, 32) is outside Frame width=32 -> must remain black background.
        let idx = (32 * 64 + 48) * 4;
        assert_eq!(
            clipped[idx], 0,
            "expected clipped pixel red channel to be 0"
        );

        doc.nodes[frame_id].kind = NodeKind::Frame {
            clip_content: false,
        };
        let unclipped =
            renderer.render_rgba8(&doc, Camera::default(), &RenderOverlays::default(), 64, 64);
        assert!(
            unclipped[idx] > 200,
            "expected unclipped child red pixel at (48, 32)"
        );
    }

    #[test]
    fn render_region_to_png_produces_valid_png_with_expected_dimensions() {
        let doc = Document::starter();
        let frame_bounds = doc.nodes[doc.active_roots()[0]].bounds;
        assert!(render_region_to_png(&doc, frame_bounds, 0.0).is_err());
        assert!(render_region_to_png(&doc, frame_bounds, f32::NAN).is_err());

        let region = Rect::new(frame_bounds.x, frame_bounds.y, 120.0, 80.0);
        let bytes = render_region_to_png(&doc, region, 2.0).expect("encode png");
        assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"));

        let decoder = png::Decoder::new(std::io::Cursor::new(&bytes));
        let reader = decoder.read_info().expect("read png header");
        assert_eq!(reader.info().width, 240);
        assert_eq!(reader.info().height, 160);
        assert_eq!(reader.info().color_type, png::ColorType::Rgba);

        let mut backend = VelloCpuRenderer::new();
        assert_eq!(RenderBackend::name(&backend), "vello_cpu");
        let px = RenderBackend::render_rgba8(
            &mut backend,
            &doc,
            Camera::default(),
            &RenderOverlays::default(),
            16,
            16,
        );
        assert_eq!(px.len(), 16 * 16 * 4);
    }

    #[test]
    fn cpu_renderer_draws_text_node_pixels() {
        let mut doc = Document::new("Text Render");
        let page = doc.active_page.expect("page");
        let mut renderer = VelloCpuRenderer::new();
        let blank =
            renderer.render_rgba8(&doc, Camera::default(), &RenderOverlays::default(), 200, 80);

        doc.insert_root_node(
            page,
            vekta_core::Node {
                name: "Greeting".into(),
                kind: NodeKind::Text {
                    content: "Hello Vekta".into(),
                    font_family: "Inter".into(),
                    font_size: 28.0,
                    font_weight: 700.0,
                    italic: false,
                    line_height: None,
                    letter_spacing: 0.0,
                    align: TextAlign::Left,
                    resize_mode: TextResizeMode::AutoWidth,
                },
                bounds: Rect::new(10.0, 12.0, 180.0, 48.0),
                fill: Some(Color::from_srgb_u8(255, 255, 255, 255)),
                stroke: None,
                opacity: 1.0,
                visible: true,
                locked: false,
                parent: None,
                children: Vec::new(),
            },
        );
        let drawn =
            renderer.render_rgba8(&doc, Camera::default(), &RenderOverlays::default(), 200, 80);
        assert_ne!(blank, drawn, "text node must draw non-background pixels");

        // Second render reuses cached glyph runs with identical pixels.
        let cached =
            renderer.render_rgba8(&doc, Camera::default(), &RenderOverlays::default(), 200, 80);
        assert_eq!(drawn, cached);
        assert_eq!(renderer.text_cache.entries.len(), 1);

        // Hiding the node while editing inline matches the blank background.
        let text_id = doc.active_roots()[0];
        let hidden = renderer.render_rgba8(
            &doc,
            Camera::default(),
            &RenderOverlays {
                editing_text: Some(text_id),
                ..RenderOverlays::default()
            },
            200,
            80,
        );
        assert_eq!(blank, hidden);
    }

    #[test]
    fn autowidth_center_and_right_alignment_shift_glyphs_within_box() {
        let mut cache = TextLayoutCache::new();
        let left_x = cache.get_or_shape(
            "Hi",
            "Inter",
            20.0,
            400.0,
            false,
            None,
            0.0,
            TextAlign::Left,
            TextResizeMode::AutoWidth,
            240.0,
        )[0]
        .glyphs[0]
            .1;
        let center_x = cache.get_or_shape(
            "Hi",
            "Inter",
            20.0,
            400.0,
            false,
            None,
            0.0,
            TextAlign::Center,
            TextResizeMode::AutoWidth,
            240.0,
        )[0]
        .glyphs[0]
            .1;
        let right_x = cache.get_or_shape(
            "Hi",
            "Inter",
            20.0,
            400.0,
            false,
            None,
            0.0,
            TextAlign::Right,
            TextResizeMode::AutoWidth,
            240.0,
        )[0]
        .glyphs[0]
            .1;
        assert!(
            center_x > left_x + 40.0,
            "center_x={center_x}, left_x={left_x}"
        );
        assert!(
            right_x > center_x + 40.0,
            "right_x={right_x}, center_x={center_x}"
        );
    }

    #[test]
    fn raster_export_supports_jpg_webp_and_preview_png() {
        let doc = Document::starter();
        let region = Rect::new(140.0, 90.0, 120.0, 80.0);

        let jpg = render_region_to_bytes(&doc, region, 1.0, ExportFormat::Jpg { quality: 90 })
            .expect("encode jpg");
        assert!(jpg.starts_with(&[0xFF, 0xD8, 0xFF]));

        let webp =
            render_region_to_bytes(&doc, region, 1.0, ExportFormat::WebP).expect("encode webp");
        assert!(webp.starts_with(b"RIFF") && &webp[8..12] == b"WEBP");

        let preview = render_preview_png(&doc, 256).expect("preview png");
        assert!(preview.starts_with(b"\x89PNG\r\n\x1a\n"));
        let reader = png::Decoder::new(std::io::Cursor::new(&preview))
            .read_info()
            .expect("preview header");
        assert!(reader.info().width <= 256 && reader.info().height <= 256);
    }
}
