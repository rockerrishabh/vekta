//! Interactive Track A Step 2 demo: `wgpu` + `lyon` (4x MSAA, WebGPU + WebGL2 fallback,
//! live pan/zoom, `S1`/`S3`/`S4` scene toggle, real WGSL effects passes).

use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use lyon::math::point;
use lyon::path::Path;
use lyon::tessellation::{
    BuffersBuilder, FillOptions, FillTessellator, FillVertex, StrokeOptions, StrokeTessellator,
    StrokeVertex, VertexBuffers,
};
use spike_scenes::{
    Color, Effect, Fill, PathCmd, Scene, ShapeKind, s1_ui_dense, s3_vector_complex,
    s4_effects_parity,
};
use web_time::Instant;
use wgpu::util::DeviceExt;
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalPosition;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Window, WindowAttributes, WindowId};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Vertex {
    pos: [f32; 2],
    color: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct CameraUniform {
    resolution: [f32; 2],
    pan: [f32; 2],
    zoom: f32,
    _pad0: f32,
    _pad1: [f32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct EffectUniform {
    rect: [f32; 4],
    resolution: [f32; 2],
    pan: [f32; 2],
    zoom: f32,
    param0: f32,
    param1: f32,
    kind: u32,
}

struct CachedEffect {
    rect: [f32; 4],
    param0: f32,
    param1: f32,
    kind: u32,
    ubuf: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
}

struct CachedScene {
    name: String,
    node_count: usize,
    bg: [f32; 4],
    vbuf: wgpu::Buffer,
    ibuf: wgpu::Buffer,
    index_count: u32,
    effects: Vec<CachedEffect>,
}

struct GpuState {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    backend_label: String,
    sample_count: u32,
    msaa_view: Option<wgpu::TextureView>,
    snapshot_tex: wgpu::Texture,
    snapshot_view: wgpu::TextureView,
    cam_buf: wgpu::Buffer,
    geom_bg: wgpu::BindGroup,
    geom_pipeline: wgpu::RenderPipeline,
    fx_bgl: wgpu::BindGroupLayout,
    fx_pipeline: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
    scenes: Vec<CachedScene>,
    active_scene: usize,
    pan: [f32; 2],
    zoom: f32,
    dragging: bool,
    last_cursor: Option<PhysicalPosition<f64>>,
    frame_times: Vec<f64>,
    last_hud: Instant,
}

impl GpuState {
    async fn new(window: Arc<Window>) -> Self {
        let size = window.inner_size();
        let width = size.width.max(1);
        let height = size.height.max(1);

        let instance = wgpu::Instance::default();
        let surface = instance
            .create_surface(window.clone())
            .expect("create surface");
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(&surface),
                force_fallback_adapter: false,
                apply_limit_buckets: false,
            })
            .await
            .expect("no GPU adapter");
        let info = adapter.get_info();
        let backend_label = format!("{:?} ({})", info.backend, info.name);

        let limits = if cfg!(target_arch = "wasm32") && info.backend == wgpu::Backend::Gl {
            wgpu::Limits::downlevel_webgl2_defaults()
        } else {
            wgpu::Limits::default()
        };
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("spike-interactive-lyon"),
                required_features: wgpu::Features::empty(),
                required_limits: limits,
                ..Default::default()
            })
            .await
            .expect("request device");

        let caps = surface.get_capabilities(&adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| !f.is_srgb())
            .unwrap_or(caps.formats[0]);

        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            format,
            color_space: wgpu::SurfaceColorSpace::Auto,
            width,
            height,
            present_mode: wgpu::PresentMode::AutoNoVsync,
            desired_maximum_frame_latency: 2,
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![],
        };
        surface.configure(&device, &config);

        // Prefer 4x MSAA where supported by both adapter & surface format
        let flags = adapter.get_texture_format_features(format).flags;
        let sample_count = if flags.sample_count_supported(4) {
            4
        } else {
            1
        };
        let msaa_view =
            (sample_count > 1).then(|| create_msaa_view(&device, &config, sample_count));

        let (snapshot_tex, snapshot_view) = create_snapshot_tex(&device, &config);

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("shader.wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shader.wgsl").into()),
        });

        let cam_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("cam_buf"),
            contents: bytemuck::bytes_of(&CameraUniform {
                resolution: [width as f32, height as f32],
                pan: [0.0, 0.0],
                zoom: 1.0,
                _pad0: 0.0,
                _pad1: [0.0; 2],
            }),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let geom_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("geom_bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let geom_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("geom_bg"),
            layout: &geom_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: cam_buf.as_entire_binding(),
            }],
        });
        let geom_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("geom_pl"),
            bind_group_layouts: &[Some(&geom_bgl)],
            immediate_size: 0,
        });
        let geom_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("geom_pipeline"),
            layout: Some(&geom_pl),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_geom"),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Vertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x4],
                })],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_geom"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState {
                count: sample_count,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            multiview_mask: None,
            cache: None,
        });

        let fx_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fx_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let fx_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("fx_pl"),
            bind_group_layouts: &[Some(&fx_bgl)],
            immediate_size: 0,
        });
        let fx_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("fx_pipeline"),
            layout: Some(&fx_pl),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_effect"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_effect"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let raw_scenes = [s1_ui_dense(), s3_vector_complex(), s4_effects_parity()];
        let scenes = raw_scenes
            .iter()
            .map(|s| cache_scene(&device, &fx_bgl, &snapshot_view, &sampler, s))
            .collect();

        let zoom = (width as f32 / 1920.0).min(height as f32 / 1080.0).max(0.2);
        let pan = [
            (width as f32 - 1920.0 * zoom) * 0.5,
            (height as f32 - 1080.0 * zoom) * 0.5,
        ];

        Self {
            window,
            surface,
            device,
            queue,
            config,
            backend_label,
            sample_count,
            msaa_view,
            snapshot_tex,
            snapshot_view,
            cam_buf,
            geom_bg,
            geom_pipeline,
            fx_bgl,
            fx_pipeline,
            sampler,
            scenes,
            active_scene: 0,
            pan,
            zoom,
            dragging: false,
            last_cursor: None,
            frame_times: Vec::with_capacity(120),
            last_hud: Instant::now(),
        }
    }

    fn reset_camera(&mut self) {
        self.zoom = (self.config.width as f32 / 1920.0)
            .min(self.config.height as f32 / 1080.0)
            .max(0.2);
        self.pan = [
            (self.config.width as f32 - 1920.0 * self.zoom) * 0.5,
            (self.config.height as f32 - 1080.0 * self.zoom) * 0.5,
        ];
    }

    fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        self.config.width = width;
        self.config.height = height;
        self.surface.configure(&self.device, &self.config);
        if self.sample_count > 1 {
            self.msaa_view = Some(create_msaa_view(
                &self.device,
                &self.config,
                self.sample_count,
            ));
        }
        let (snap_tex, snap_view) = create_snapshot_tex(&self.device, &self.config);
        self.snapshot_tex = snap_tex;
        self.snapshot_view = snap_view;
        for scene in &mut self.scenes {
            for fx in &mut scene.effects {
                fx.bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("fx_bg"),
                    layout: &self.fx_bgl,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: fx.ubuf.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::TextureView(&self.snapshot_view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: wgpu::BindingResource::Sampler(&self.sampler),
                        },
                    ],
                });
            }
        }
    }

    fn render(&mut self) {
        let frame_start = Instant::now();
        let output = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(tex)
            | wgpu::CurrentSurfaceTexture::Suboptimal(tex) => tex,
            _ => return,
        };
        let target_view = output.texture.create_view(&Default::default());

        self.queue.write_buffer(
            &self.cam_buf,
            0,
            bytemuck::bytes_of(&CameraUniform {
                resolution: [self.config.width as f32, self.config.height as f32],
                pan: self.pan,
                zoom: self.zoom,
                _pad0: 0.0,
                _pad1: [0.0; 2],
            }),
        );

        let scene = &self.scenes[self.active_scene];
        for fx in &scene.effects {
            self.queue.write_buffer(
                &fx.ubuf,
                0,
                bytemuck::bytes_of(&EffectUniform {
                    rect: fx.rect,
                    resolution: [self.config.width as f32, self.config.height as f32],
                    pan: self.pan,
                    zoom: self.zoom,
                    param0: fx.param0,
                    param1: fx.param1,
                    kind: fx.kind,
                }),
            );
        }

        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let (view, resolve_target) = if let Some(msaa) = &self.msaa_view {
                (msaa, Some(&target_view))
            } else {
                (&target_view, None)
            };
            let mut rp = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("geom_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: f64::from(scene.bg[0]),
                            g: f64::from(scene.bg[1]),
                            b: f64::from(scene.bg[2]),
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if scene.index_count > 0 {
                rp.set_pipeline(&self.geom_pipeline);
                rp.set_bind_group(0, &self.geom_bg, &[]);
                rp.set_vertex_buffer(0, scene.vbuf.slice(..));
                rp.set_index_buffer(scene.ibuf.slice(..), wgpu::IndexFormat::Uint32);
                rp.draw_indexed(0..scene.index_count, 0, 0..1);
            }
        }

        if !scene.effects.is_empty() {
            encoder.copy_texture_to_texture(
                output.texture.as_image_copy(),
                self.snapshot_tex.as_image_copy(),
                wgpu::Extent3d {
                    width: self.config.width,
                    height: self.config.height,
                    depth_or_array_layers: 1,
                },
            );
            let mut rp = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("fx_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            rp.set_pipeline(&self.fx_pipeline);
            for fx in &scene.effects {
                rp.set_bind_group(0, &fx.bind_group, &[]);
                rp.draw(0..6, 0..1);
            }
        }

        self.queue.submit([encoder.finish()]);
        self.queue.present(output);

        let ms = frame_start.elapsed().as_secs_f64() * 1000.0;
        self.frame_times.push(ms);
        if self.frame_times.len() > 120 {
            self.frame_times.remove(0);
        }
        if self.last_hud.elapsed().as_millis() >= 250 {
            self.last_hud = Instant::now();
            let avg = self.frame_times.iter().sum::<f64>() / self.frame_times.len().max(1) as f64;
            let fps = if avg > 0.0 { 1000.0 / avg } else { 0.0 };
            let hud = format!(
                "Vekta Spike [lyon {}xMSAA] | {} | {} ({} nodes) | {:5.1} FPS ({:.2} ms) | zoom {:.2}x | keys: 1/2/3/R",
                self.sample_count,
                self.backend_label,
                scene.name,
                scene.node_count,
                fps,
                avg,
                self.zoom
            );
            self.window.set_title(&hud);
            update_web_hud(&hud);
        }
    }
}

fn create_msaa_view(
    device: &wgpu::Device,
    config: &wgpu::SurfaceConfiguration,
    sample_count: u32,
) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("msaa_color"),
            size: wgpu::Extent3d {
                width: config.width,
                height: config.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count,
            dimension: wgpu::TextureDimension::D2,
            format: config.format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        })
        .create_view(&Default::default())
}

fn create_snapshot_tex(
    device: &wgpu::Device,
    config: &wgpu::SurfaceConfiguration,
) -> (wgpu::Texture, wgpu::TextureView) {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("snapshot_tex"),
        size: wgpu::Extent3d {
            width: config.width,
            height: config.height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: config.format,
        usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let view = tex.create_view(&Default::default());
    (tex, view)
}

fn color_to_f32(c: Color, opacity: f32) -> [f32; 4] {
    let [r, g, b, a] = c.to_srgb_u8();
    [
        f32::from(r) / 255.0,
        f32::from(g) / 255.0,
        f32::from(b) / 255.0,
        (f32::from(a) / 255.0) * opacity,
    ]
}

fn build_lyon_path(shape: &ShapeKind) -> Option<Path> {
    let mut b = Path::builder();
    match shape {
        ShapeKind::RoundedRect { rect, radius, .. } => {
            let r = radius.min(rect.w * 0.5).min(rect.h * 0.5);
            let k = r * 0.552_284_8;
            let (x0, y0, x1, y1) = (rect.x, rect.y, rect.x + rect.w, rect.y + rect.h);
            b.begin(point(x0 + r, y0));
            b.line_to(point(x1 - r, y0));
            b.cubic_bezier_to(
                point(x1 - r + k, y0),
                point(x1, y0 + r - k),
                point(x1, y0 + r),
            );
            b.line_to(point(x1, y1 - r));
            b.cubic_bezier_to(
                point(x1, y1 - r + k),
                point(x1 - r + k, y1),
                point(x1 - r, y1),
            );
            b.line_to(point(x0 + r, y1));
            b.cubic_bezier_to(
                point(x0 + r - k, y1),
                point(x0, y1 - r + k),
                point(x0, y1 - r),
            );
            b.line_to(point(x0, y0 + r));
            b.cubic_bezier_to(
                point(x0, y0 + r - k),
                point(x0 + r - k, y0),
                point(x0 + r, y0),
            );
            b.close();
            Some(b.build())
        }
        ShapeKind::Ellipse { cx, cy, rx, ry } => {
            let k = 0.552_284_8;
            b.begin(point(*cx, cy - ry));
            b.cubic_bezier_to(
                point(cx + rx * k, cy - ry),
                point(cx + rx, cy - ry * k),
                point(cx + rx, *cy),
            );
            b.cubic_bezier_to(
                point(cx + rx, cy + ry * k),
                point(cx + rx * k, cy + ry),
                point(*cx, cy + ry),
            );
            b.cubic_bezier_to(
                point(cx - rx * k, cy + ry),
                point(cx - rx, cy + ry * k),
                point(cx - rx, *cy),
            );
            b.cubic_bezier_to(
                point(cx - rx, cy - ry * k),
                point(cx - rx * k, cy - ry),
                point(*cx, cy - ry),
            );
            b.close();
            Some(b.build())
        }
        ShapeKind::Path { commands } => {
            let mut started = false;
            for cmd in commands {
                match *cmd {
                    PathCmd::MoveTo(p) => {
                        b.begin(point(p.x, p.y));
                        started = true;
                    }
                    PathCmd::LineTo(p) if started => {
                        b.line_to(point(p.x, p.y));
                    }
                    PathCmd::CubicTo(c1, c2, p) if started => {
                        b.cubic_bezier_to(point(c1.x, c1.y), point(c2.x, c2.y), point(p.x, p.y));
                    }
                    PathCmd::Close if started => {
                        b.close();
                        started = false;
                    }
                    _ => {}
                }
            }
            if started {
                b.end(false);
            }
            Some(b.build())
        }
        ShapeKind::TextStub { .. } => None,
    }
}

fn cache_scene(
    device: &wgpu::Device,
    fx_bgl: &wgpu::BindGroupLayout,
    snapshot_view: &wgpu::TextureView,
    sampler: &wgpu::Sampler,
    scene: &Scene,
) -> CachedScene {
    let mut geometry: VertexBuffers<Vertex, u32> = VertexBuffers::new();
    let mut fill_tess = FillTessellator::new();
    let mut stroke_tess = StrokeTessellator::new();
    let mut effects = Vec::new();

    for node in &scene.nodes {
        let Some(path) = build_lyon_path(&node.shape) else {
            continue;
        };
        if let Some(fill) = &node.fill {
            let base = match fill {
                Fill::Solid(c) => *c,
                Fill::LinearGradient { stops, .. }
                | Fill::RadialGradient { stops, .. }
                | Fill::AngularGradient { stops, .. }
                | Fill::DiamondGradient { stops, .. } => stops
                    .first()
                    .map(|s| s.color)
                    .unwrap_or(Color::rgba(1.0, 1.0, 1.0, 1.0)),
                Fill::NoiseTexture { base, .. } => *base,
            };
            let color = color_to_f32(base, node.opacity);
            let _ = fill_tess.tessellate_path(
                &path,
                &FillOptions::default().with_tolerance(0.35),
                &mut BuffersBuilder::new(&mut geometry, |v: FillVertex<'_>| Vertex {
                    pos: v.position().to_array(),
                    color,
                }),
            );
            if let Fill::NoiseTexture { scale, density, .. } = fill
                && let ShapeKind::RoundedRect { rect, .. } = node.shape
            {
                effects.push(make_fx(
                    device,
                    fx_bgl,
                    snapshot_view,
                    sampler,
                    [rect.x, rect.y, rect.w, rect.h],
                    *scale,
                    *density,
                    2,
                ));
            }
        }
        if let Some(stroke) = &node.stroke {
            let color = color_to_f32(stroke.color, node.opacity);
            let _ = stroke_tess.tessellate_path(
                &path,
                &StrokeOptions::default()
                    .with_line_width(stroke.width)
                    .with_tolerance(0.35),
                &mut BuffersBuilder::new(&mut geometry, |v: StrokeVertex<'_, '_>| Vertex {
                    pos: v.position().to_array(),
                    color,
                }),
            );
        }
        if let ShapeKind::RoundedRect { rect, .. } = node.shape {
            for fx in &node.effects {
                match fx {
                    Effect::ProgressiveBlur {
                        start_radius,
                        end_radius,
                    } => effects.push(make_fx(
                        device,
                        fx_bgl,
                        snapshot_view,
                        sampler,
                        [rect.x, rect.y, rect.w, rect.h],
                        *start_radius,
                        *end_radius,
                        0,
                    )),
                    Effect::GlassRefraction { depth, frost } => effects.push(make_fx(
                        device,
                        fx_bgl,
                        snapshot_view,
                        sampler,
                        [rect.x, rect.y, rect.w, rect.h],
                        *depth,
                        *frost,
                        1,
                    )),
                    _ => {}
                }
            }
        }
    }

    let vbuf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("vbuf"),
        contents: bytemuck::cast_slice(&geometry.vertices),
        usage: wgpu::BufferUsages::VERTEX,
    });
    let ibuf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("ibuf"),
        contents: bytemuck::cast_slice(&geometry.indices),
        usage: wgpu::BufferUsages::INDEX,
    });
    CachedScene {
        name: scene.name.clone(),
        node_count: scene.nodes.len(),
        bg: color_to_f32(scene.background, 1.0),
        vbuf,
        ibuf,
        index_count: geometry.indices.len() as u32,
        effects,
    }
}

#[allow(clippy::too_many_arguments)]
fn make_fx(
    device: &wgpu::Device,
    fx_bgl: &wgpu::BindGroupLayout,
    snapshot_view: &wgpu::TextureView,
    sampler: &wgpu::Sampler,
    rect: [f32; 4],
    param0: f32,
    param1: f32,
    kind: u32,
) -> CachedEffect {
    let ubuf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("fx_ubuf"),
        contents: bytemuck::bytes_of(&EffectUniform {
            rect,
            resolution: [1920.0, 1080.0],
            pan: [0.0, 0.0],
            zoom: 1.0,
            param0,
            param1,
            kind,
        }),
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
    });
    let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("fx_bg"),
        layout: fx_bgl,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: ubuf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(snapshot_view),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
        ],
    });
    CachedEffect {
        rect,
        param0,
        param1,
        kind,
        ubuf,
        bind_group,
    }
}

#[cfg(target_arch = "wasm32")]
fn update_web_hud(text: &str) {
    if let Some(el) = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.get_element_by_id("hud"))
    {
        el.set_text_content(Some(text));
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn update_web_hud(_text: &str) {}

#[derive(Default)]
struct App {
    state: Option<GpuState>,
    #[cfg(target_arch = "wasm32")]
    pending: std::rc::Rc<std::cell::RefCell<Option<GpuState>>>,
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.state.is_some() {
            return;
        }
        let attrs = WindowAttributes::default().with_title("Vekta Spike [lyon] — loading...");
        #[cfg(target_arch = "wasm32")]
        let attrs = {
            use wasm_bindgen::JsCast;
            use winit::platform::web::WindowAttributesExtWebSys;
            let canvas = web_sys::window()
                .and_then(|w| w.document())
                .and_then(|d| d.get_element_by_id("vekta-canvas"))
                .and_then(|e| e.dyn_into::<web_sys::HtmlCanvasElement>().ok());
            attrs.with_canvas(canvas)
        };
        let window = Arc::new(event_loop.create_window(attrs).expect("create window"));

        #[cfg(not(target_arch = "wasm32"))]
        {
            self.state = Some(pollster::block_on(GpuState::new(window)));
        }
        #[cfg(target_arch = "wasm32")]
        {
            let slot = self.pending.clone();
            wasm_bindgen_futures::spawn_local(async move {
                let st = GpuState::new(window).await;
                st.window.request_redraw();
                *slot.borrow_mut() = Some(st);
            });
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        #[cfg(target_arch = "wasm32")]
        if self.state.is_none()
            && let Some(st) = self.pending.borrow_mut().take()
        {
            self.state = Some(st);
        }
        let Some(state) = &mut self.state else {
            return;
        };
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(sz) => state.resize(sz.width, sz.height),
            WindowEvent::MouseInput {
                button: MouseButton::Left | MouseButton::Middle,
                state: btn,
                ..
            } => {
                state.dragging = btn == ElementState::Pressed;
            }
            WindowEvent::CursorMoved { position, .. } => {
                if state.dragging
                    && let Some(prev) = state.last_cursor
                {
                    state.pan[0] += (position.x - prev.x) as f32;
                    state.pan[1] += (position.y - prev.y) as f32;
                }
                state.last_cursor = Some(position);
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let dy = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(p) => (p.y as f32) / 50.0,
                };
                let factor = (1.1_f32).powf(dy);
                let old_zoom = state.zoom;
                let new_zoom = (old_zoom * factor).clamp(0.1, 16.0);
                let cursor = state
                    .last_cursor
                    .map(|p| [p.x as f32, p.y as f32])
                    .unwrap_or([
                        state.config.width as f32 * 0.5,
                        state.config.height as f32 * 0.5,
                    ]);
                let ratio = new_zoom / old_zoom;
                state.pan[0] = cursor[0] - (cursor[0] - state.pan[0]) * ratio;
                state.pan[1] = cursor[1] - (cursor[1] - state.pan[1]) * ratio;
                state.zoom = new_zoom;
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                match event.physical_key {
                    PhysicalKey::Code(KeyCode::Digit1) => state.active_scene = 0,
                    PhysicalKey::Code(KeyCode::Digit2) => state.active_scene = 1,
                    PhysicalKey::Code(KeyCode::Digit3) => state.active_scene = 2,
                    PhysicalKey::Code(KeyCode::KeyR) => state.reset_camera(),
                    _ => {}
                }
            }
            WindowEvent::RedrawRequested => {
                state.render();
                state.window.request_redraw();
            }
            _ => {}
        }
    }
}

fn main() {
    let event_loop = EventLoop::new().expect("create event loop");
    let mut app = App::default();
    let _ = event_loop.run_app(&mut app);
}
