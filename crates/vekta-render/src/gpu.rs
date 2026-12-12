use thiserror::Error;
use vekta_core::{Document, NodeId};
use vello_gpu::{
    RenderError, RenderOptions, RenderTarget, RenderTargetConfig, Renderer, ResetOptions,
    Resources, Scene, TextureBindings,
};

use crate::scene::{RectPreview, RenderOverlays, Viewport, render_document_to_sink_with_overlays};

/// Error returned by the `vello_gpu` renderer or GPU buffer readback.
#[derive(Debug, Error)]
pub enum GpuRenderError {
    #[error(transparent)]
    Render(#[from] RenderError),

    #[cfg(not(target_arch = "wasm32"))]
    #[error("failed to map GPU readback staging buffer: {0}")]
    BufferMap(#[from] wgpu::BufferAsyncError),
}

struct PipelineTarget {
    format: wgpu::TextureFormat,
    renderer: Renderer,
    resources: Resources,
}

/// Vello GPU (`vello_gpu`) sparse-strips renderer targeting a `wgpu` surface view or
/// offscreen `RENDER_ATTACHMENT` texture.
pub struct GpuRenderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    scene: Scene,
    pipeline: Option<PipelineTarget>,
    torn_down: bool,
    #[cfg(not(target_arch = "wasm32"))]
    readback_target: Option<(u32, u32, wgpu::Texture, wgpu::TextureView)>,
}

impl std::fmt::Debug for GpuRenderer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GpuRenderer").finish_non_exhaustive()
    }
}

impl GpuRenderer {
    /// Creates a `GpuRenderer` from an initialized `wgpu::Device` and `wgpu::Queue`.
    #[must_use]
    pub fn new(device: wgpu::Device, queue: wgpu::Queue) -> Self {
        Self {
            device,
            queue,
            scene: Scene::new(1, 1),
            pipeline: None,
            torn_down: false,
            #[cfg(not(target_arch = "wasm32"))]
            readback_target: None,
        }
    }

    #[must_use]
    pub fn device(&self) -> &wgpu::Device {
        &self.device
    }

    #[must_use]
    pub fn queue(&self) -> &wgpu::Queue {
        &self.queue
    }

    /// Deterministic teardown: drops the vello pipeline/resources owned
    /// by this renderer and destroys the WebGPU device so its GPU
    /// allocations are released immediately instead of lingering until
    /// the browser reclaims the unreferenced device. Idempotent —
    /// repeated calls (and later drops) are no-ops.
    pub fn teardown(&mut self) {
        if self.torn_down {
            return;
        }
        self.torn_down = true;
        self.pipeline = None;
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.readback_target = None;
        }
        self.device.destroy();
    }

    #[must_use]
    pub fn is_torn_down(&self) -> bool {
        self.torn_down
    }

    fn ensure_pipeline(
        &mut self,
        surface_format: wgpu::TextureFormat,
        width: u16,
        height: u16,
    ) -> &mut PipelineTarget {
        let needs_recreate = match &self.pipeline {
            Some(existing) => existing.format != surface_format,
            None => true,
        };
        if needs_recreate {
            let (renderer, resources) = Renderer::new(
                &self.device,
                &self.queue,
                &RenderTargetConfig {
                    format: surface_format,
                    width,
                    height,
                },
            );
            self.pipeline = Some(PipelineTarget {
                format: surface_format,
                renderer,
                resources,
            });
        }
        self.pipeline.as_mut().expect("pipeline initialized")
    }

    fn build_scene(
        &mut self,
        doc: &Document,
        active_page: NodeId,
        selection: &[NodeId],
        overlays: &RenderOverlays,
        viewport: &Viewport,
    ) -> (u16, u16) {
        let w = viewport.width_px.clamp(1, u32::from(u16::MAX)) as u16;
        let h = viewport.height_px.clamp(1, u32::from(u16::MAX)) as u16;
        self.scene.reset_with(ResetOptions {
            size: Some((w, h)),
            shrink: false,
        });
        render_document_to_sink_with_overlays(
            &mut self.scene,
            doc,
            active_page,
            selection,
            overlays,
            viewport,
        );
        (w, h)
    }

    /// Renders the document directly into `surface_view` (`surface_format`) via `vello_gpu`.
    #[allow(clippy::too_many_arguments)]
    pub fn render_to_surface_view(
        &mut self,
        doc: &Document,
        active_page: NodeId,
        selection: &[NodeId],
        preview: Option<RectPreview>,
        viewport: &Viewport,
        surface_view: &wgpu::TextureView,
        surface_format: wgpu::TextureFormat,
    ) -> Result<(), GpuRenderError> {
        let overlays = RenderOverlays {
            preview,
            ..Default::default()
        };
        self.render_to_surface_view_with_overlays(
            doc,
            active_page,
            selection,
            &overlays,
            viewport,
            surface_view,
            surface_format,
        )
    }

    /// Renders the document and interactive overlays directly into `surface_view` via `vello_gpu`.
    #[allow(clippy::too_many_arguments)]
    pub fn render_to_surface_view_with_overlays(
        &mut self,
        doc: &Document,
        active_page: NodeId,
        selection: &[NodeId],
        overlays: &RenderOverlays,
        viewport: &Viewport,
        surface_view: &wgpu::TextureView,
        surface_format: wgpu::TextureFormat,
    ) -> Result<(), GpuRenderError> {
        if self.torn_down {
            return Ok(());
        }
        let (w, h) = self.build_scene(doc, active_page, selection, overlays, viewport);
        let _ = self.ensure_pipeline(surface_format, w, h);
        let target = self.pipeline.as_mut().expect("pipeline initialized");

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("vekta_vello_gpu_render"),
            });
        target.renderer.render(
            &self.scene,
            &mut target.resources,
            &mut encoder,
            RenderTarget {
                view: surface_view,
                depth_view: None,
            },
            &TextureBindings::new(),
            RenderOptions::default(),
        )?;
        self.queue.submit(Some(encoder.finish()));
        Ok(())
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn ensure_readback_target(&mut self, width: u32, height: u32) -> &wgpu::TextureView {
        let w = width.max(1);
        let h = height.max(1);
        let needs_recreate = match &self.readback_target {
            Some((tw, th, _, _)) => *tw != w || *th != h,
            None => true,
        };
        if needs_recreate {
            let texture = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("vekta_vello_gpu_readback_target"),
                size: wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            self.readback_target = Some((w, h, texture, view));
        }
        &self.readback_target.as_ref().expect("target created").3
    }

    /// Renders offscreen on native targets and reads back straight RGBA8 pixels for
    /// cross-backend comparison tests and headless GPU verification.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn render_to_rgba_blocking(
        &mut self,
        doc: &Document,
        active_page: NodeId,
        selection: &[NodeId],
        preview: Option<RectPreview>,
        viewport: &Viewport,
    ) -> Result<(u32, u32, Vec<u8>), GpuRenderError> {
        if self.torn_down {
            return Ok((1, 1, vec![0, 0, 0, 0]));
        }
        let overlays = RenderOverlays {
            preview,
            ..Default::default()
        };
        let (w_u16, h_u16) = self.build_scene(doc, active_page, selection, &overlays, viewport);
        let w = u32::from(w_u16);
        let h = u32::from(h_u16);

        let _ = self.ensure_pipeline(wgpu::TextureFormat::Rgba8Unorm, w_u16, h_u16);
        let _ = self.ensure_readback_target(w, h);
        let target = self.pipeline.as_mut().expect("pipeline initialized");
        let (_, _, target_tex, target_view) = self.readback_target.as_ref().expect("target exists");

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("vekta_vello_gpu_readback_render"),
            });
        target.renderer.render(
            &self.scene,
            &mut target.resources,
            &mut encoder,
            RenderTarget {
                view: target_view,
                depth_view: None,
            },
            &TextureBindings::new(),
            RenderOptions::default(),
        )?;

        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let unpadded_bytes_per_row = w * 4;
        let padded_bytes_per_row = unpadded_bytes_per_row.div_ceil(align) * align;
        let buf_size = u64::from(padded_bytes_per_row) * u64::from(h);

        let staging = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("vekta_readback_staging"),
            size: buf_size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: target_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &staging,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_bytes_per_row),
                    rows_per_image: Some(h),
                },
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit(Some(encoder.finish()));

        let slice = staging.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        rx.recv().expect("map callback dropped")?;

        let mapped = slice.get_mapped_range().expect("mapped staging range");
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for row in 0..h as usize {
            let start = row * padded_bytes_per_row as usize;
            let end = start + unpadded_bytes_per_row as usize;
            rgba.extend_from_slice(&mapped[start..end]);
        }
        drop(mapped);
        staging.unmap();
        Ok((w, h, rgba))
    }
}
