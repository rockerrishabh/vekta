use peniko::ImageAlphaType;
use vekta_core::{Document, NodeId};
use vello_cpu::{
    Level, Pixmap, RasterizerSettings, RenderContext, RenderMode, RenderSettings, Resources,
};

use crate::scene::{RectPreview, RenderOverlays, Viewport, render_document_to_sink_with_overlays};

/// Reusable `vello_cpu` renderer for GPU-less headless tests and runtime CPU fallback.
pub struct CpuRenderer {
    ctx: RenderContext,
    resources: Resources,
    width: u16,
    height: u16,
}

impl std::fmt::Debug for CpuRenderer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CpuRenderer")
            .field("width", &self.width)
            .field("height", &self.height)
            .finish()
    }
}

impl CpuRenderer {
    /// Creates a CPU renderer sized to `width x height` physical pixels.
    #[must_use]
    pub fn new(width: u32, height: u32) -> Self {
        let w = width.clamp(1, u32::from(u16::MAX)) as u16;
        let h = height.clamp(1, u32::from(u16::MAX)) as u16;
        let settings = RenderSettings {
            level: Level::new(),
            num_threads: 0,
        };
        Self {
            ctx: RenderContext::new_with(w, h, settings),
            resources: Resources::new(),
            width: w,
            height: h,
        }
    }

    /// Resizes internal CPU render context if backing dimensions changed.
    pub fn ensure_size(&mut self, width: u32, height: u32) {
        let w = width.clamp(1, u32::from(u16::MAX)) as u16;
        let h = height.clamp(1, u32::from(u16::MAX)) as u16;
        if w != self.width || h != self.height {
            let settings = RenderSettings {
                level: Level::new(),
                num_threads: 0,
            };
            self.ctx = RenderContext::new_with(w, h, settings);
            self.width = w;
            self.height = h;
        }
    }

    /// Renders `doc` into straight (unpremultiplied) RGBA8 bytes suitable for Canvas2D
    /// `ImageData` and headless image assertions.
    pub fn render_rgba(
        &mut self,
        doc: &Document,
        active_page: NodeId,
        selection: &[NodeId],
        preview: Option<RectPreview>,
        viewport: &Viewport,
    ) -> (u32, u32, Vec<u8>) {
        let overlays = RenderOverlays {
            preview,
            ..Default::default()
        };
        self.render_rgba_with_overlays(doc, active_page, selection, &overlays, viewport)
    }

    /// Renders `doc` with interactive overlays into straight (unpremultiplied) RGBA8 bytes.
    pub fn render_rgba_with_overlays(
        &mut self,
        doc: &Document,
        active_page: NodeId,
        selection: &[NodeId],
        overlays: &RenderOverlays,
        viewport: &Viewport,
    ) -> (u32, u32, Vec<u8>) {
        self.ensure_size(viewport.width_px, viewport.height_px);
        self.ctx.reset();
        render_document_to_sink_with_overlays(
            &mut self.ctx,
            doc,
            active_page,
            selection,
            overlays,
            viewport,
        );
        self.ctx.flush();

        let mut pixmap = Pixmap::new(self.width, self.height);
        let raster_settings = RasterizerSettings {
            render_mode: RenderMode::OptimizeSpeed,
            ..Default::default()
        };
        self.ctx
            .render_with(&mut pixmap, &mut self.resources, raster_settings);

        let rgba = pixmap.take_rgba8(ImageAlphaType::Alpha);
        (u32::from(self.width), u32::from(self.height), rgba)
    }
}
