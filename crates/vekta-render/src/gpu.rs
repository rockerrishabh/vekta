use vekta_core::{Document, NodeId};
use vello::wgpu;
use vello::wgpu::util::TextureBlitter;
use vello::{AaConfig, AaSupport, RenderParams, Renderer, RendererOptions, Scene};

use crate::scene::{PASTEBOARD_COLOR, RectPreview, Viewport, render_document_to_sink};

/// Vello GPU renderer managing an intermediate `Rgba8Unorm` compute target and
/// blitting onto a `wgpu::Surface` (WebGPU in WebView2 or native GPU surface).
pub struct GpuRenderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    renderer: Renderer,
    scene: Scene,
    target_texture: Option<(u32, u32, wgpu::Texture, wgpu::TextureView)>,
    blitter: Option<(wgpu::TextureFormat, TextureBlitter)>,
}

impl std::fmt::Debug for GpuRenderer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GpuRenderer").finish_non_exhaustive()
    }
}

impl GpuRenderer {
    /// Creates a `GpuRenderer` from an initialized `wgpu::Device` and `wgpu::Queue`.
    pub fn new(device: wgpu::Device, queue: wgpu::Queue) -> Result<Self, vello::Error> {
        let renderer = Renderer::new(
            &device,
            RendererOptions {
                use_cpu: false,
                antialiasing_support: AaSupport::area_only(),
                ..Default::default()
            },
        )?;
        Ok(Self {
            device,
            queue,
            renderer,
            scene: Scene::new(),
            target_texture: None,
            blitter: None,
        })
    }

    #[must_use]
    pub fn device(&self) -> &wgpu::Device {
        &self.device
    }

    #[must_use]
    pub fn queue(&self) -> &wgpu::Queue {
        &self.queue
    }

    fn ensure_target(&mut self, width: u32, height: u32) -> &wgpu::TextureView {
        let w = width.max(1);
        let h = height.max(1);
        let needs_recreate = match &self.target_texture {
            Some((tw, th, _, _)) => *tw != w || *th != h,
            None => true,
        };
        if needs_recreate {
            let texture = self.device.create_texture(&wgpu::TextureDescriptor {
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
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            self.target_texture = Some((w, h, texture, view));
        }
        &self.target_texture.as_ref().expect("target created").3
    }

    fn build_scene(
        &mut self,
        doc: &Document,
        selection: &[NodeId],
        preview: Option<RectPreview>,
        viewport: &Viewport,
    ) {
        self.scene.reset();
        render_document_to_sink(&mut self.scene, doc, selection, preview, viewport);
    }

    /// Renders the document into `surface_view` (`surface_format`) via Vello GPU compute
    /// and a `TextureBlitter` pass.
    pub fn render_to_surface_view(
        &mut self,
        doc: &Document,
        selection: &[NodeId],
        preview: Option<RectPreview>,
        viewport: &Viewport,
        surface_view: &wgpu::TextureView,
        surface_format: wgpu::TextureFormat,
    ) -> Result<(), vello::Error> {
        let w = viewport.width_px.max(1);
        let h = viewport.height_px.max(1);
        self.build_scene(doc, selection, preview, viewport);

        // Ensure target texture & blitter are ready before borrowing fields independently.
        let _ = self.ensure_target(w, h);
        let needs_blitter = match &self.blitter {
            Some((fmt, _)) => *fmt != surface_format,
            None => true,
        };
        if needs_blitter {
            self.blitter = Some((
                surface_format,
                TextureBlitter::new(&self.device, surface_format),
            ));
        }

        let target_view = &self.target_texture.as_ref().expect("target exists").3;
        let params = RenderParams {
            base_color: PASTEBOARD_COLOR,
            width: w,
            height: h,
            antialiasing_method: AaConfig::Area,
        };
        self.renderer.render_to_texture(
            &self.device,
            &self.queue,
            &self.scene,
            target_view,
            &params,
        )?;

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("vekta_surface_blit"),
            });
        let blitter = &self.blitter.as_ref().expect("blitter exists").1;
        blitter.copy(&self.device, &mut encoder, target_view, surface_view);
        self.queue.submit(Some(encoder.finish()));
        Ok(())
    }

    /// Renders offscreen on native targets and reads back straight RGBA8 pixels for
    /// cross-backend comparison tests and headless GPU verification.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn render_to_rgba_blocking(
        &mut self,
        doc: &Document,
        selection: &[NodeId],
        preview: Option<RectPreview>,
        viewport: &Viewport,
    ) -> Result<(u32, u32, Vec<u8>), vello::Error> {
        let w = viewport.width_px.max(1);
        let h = viewport.height_px.max(1);
        self.build_scene(doc, selection, preview, viewport);
        let _ = self.ensure_target(w, h);

        let (_, _, target_tex, target_view) = self.target_texture.as_ref().expect("target exists");
        let params = RenderParams {
            base_color: PASTEBOARD_COLOR,
            width: w,
            height: h,
            antialiasing_method: AaConfig::Area,
        };
        self.renderer.render_to_texture(
            &self.device,
            &self.queue,
            &self.scene,
            target_view,
            &params,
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

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("vekta_readback_copy"),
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
        rx.recv()
            .expect("map callback dropped")
            .map_err(vello::Error::from)?;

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
