//! Interactive Track A Step 2 demo: compute-centric `vello` 0.12.1 (WebGPU only,
//! live pan/zoom, `S1`/`S3`/`S4` scene toggle, blit to swapchain).

use std::sync::Arc;

use spike_scenes::{
    Color, Fill, PathCmd, Scene, ShapeKind, s1_ui_dense, s3_vector_complex, s4_effects_parity,
};
use vello::kurbo::{Affine, BezPath, Ellipse, RoundedRect, Stroke as KStroke};
use vello::peniko::{Color as PColor, Fill as PFill};
use vello::{AaConfig, AaSupport, RenderParams, Renderer, RendererOptions, Scene as VScene};
use web_time::Instant;
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalPosition;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Window, WindowAttributes, WindowId};

const BLIT_WGSL: &str = r#"
@group(0) @binding(0) var u_tex: texture_2d<f32>;
@group(0) @binding(1) var u_samp: sampler;

struct Out { @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32> };

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> Out {
    var pts = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    let p = pts[vid];
    var o: Out;
    o.pos = vec4<f32>(p, 0.0, 1.0);
    o.uv = vec2<f32>((p.x + 1.0) * 0.5, (1.0 - p.y) * 0.5);
    return o;
}

@fragment
fn fs_main(in: Out) -> @location(0) vec4<f32> {
    return textureSample(u_tex, u_samp, in.uv);
}
"#;

struct BuiltScene {
    name: String,
    node_count: usize,
    bg: PColor,
    scene: VScene,
}

struct GpuState {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    backend_label: String,
    renderer: Renderer,
    render_tex: wgpu::Texture,
    render_view: wgpu::TextureView,
    blit_bgl: wgpu::BindGroupLayout,
    blit_bg: wgpu::BindGroup,
    blit_pipeline: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
    scenes: Vec<BuiltScene>,
    active_scene: usize,
    pan: [f64; 2],
    zoom: f64,
    dragging: bool,
    last_cursor: Option<PhysicalPosition<f64>>,
    frame_times: Vec<f64>,
    last_hud: Instant,
}

impl GpuState {
    async fn new(window: Arc<Window>) -> Result<Self, String> {
        let size = window.inner_size();
        let width = size.width.max(1);
        let height = size.height.max(1);

        let instance = wgpu::Instance::default();
        let surface = instance
            .create_surface(window.clone())
            .map_err(|e| format!("surface error: {e}"))?;
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(&surface),
                force_fallback_adapter: false,
                apply_limit_buckets: false,
            })
            .await
            .map_err(|e| format!("no GPU adapter: {e}"))?;
        let info = adapter.get_info();
        if info.backend == wgpu::Backend::Gl {
            return Err(format!(
                "vello compute requires WebGPU/Vulkan/DX12/Metal (got WebGL2/Gl on {})",
                info.name
            ));
        }
        let backend_label = format!("{:?} ({})", info.backend, info.name);

        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("spike-interactive-vello"),
                required_features: wgpu::Features::empty(),
                ..Default::default()
            })
            .await
            .map_err(|e| format!("request device failed: {e}"))?;

        let caps = surface.get_capabilities(&adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| !f.is_srgb())
            .unwrap_or(caps.formats[0]);
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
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

        let renderer = Renderer::new(
            &device,
            RendererOptions {
                use_cpu: false,
                antialiasing_support: AaSupport::area_only(),
                num_init_threads: std::num::NonZeroUsize::new(1),
                ..Default::default()
            },
        )
        .map_err(|e| format!("vello renderer init failed: {e}"))?;

        let (render_tex, render_view) = create_render_tex(&device, width, height);
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("blit.wgsl"),
            source: wgpu::ShaderSource::Wgsl(BLIT_WGSL.into()),
        });
        let blit_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("blit_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor::default());
        let blit_bg = make_blit_bg(&device, &blit_bgl, &render_view, &sampler);
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("blit_pl"),
            bind_group_layouts: &[Some(&blit_bgl)],
            immediate_size: 0,
        });
        let blit_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("blit_pipeline"),
            layout: Some(&pl),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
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

        let scenes = [s1_ui_dense(), s3_vector_complex(), s4_effects_parity()]
            .iter()
            .map(encode_scene)
            .collect();

        let zoom = (f64::from(width) / 1920.0)
            .min(f64::from(height) / 1080.0)
            .max(0.2);
        let pan = [
            (f64::from(width) - 1920.0 * zoom) * 0.5,
            (f64::from(height) - 1080.0 * zoom) * 0.5,
        ];

        Ok(Self {
            window,
            surface,
            device,
            queue,
            config,
            backend_label,
            renderer,
            render_tex,
            render_view,
            blit_bgl,
            blit_bg,
            blit_pipeline,
            sampler,
            scenes,
            active_scene: 0,
            pan,
            zoom,
            dragging: false,
            last_cursor: None,
            frame_times: Vec::with_capacity(120),
            last_hud: Instant::now(),
        })
    }

    fn reset_camera(&mut self) {
        self.zoom = (f64::from(self.config.width) / 1920.0)
            .min(f64::from(self.config.height) / 1080.0)
            .max(0.2);
        self.pan = [
            (f64::from(self.config.width) - 1920.0 * self.zoom) * 0.5,
            (f64::from(self.config.height) - 1080.0 * self.zoom) * 0.5,
        ];
    }

    fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        self.config.width = width;
        self.config.height = height;
        self.surface.configure(&self.device, &self.config);
        let (tex, view) = create_render_tex(&self.device, width, height);
        self.render_tex = tex;
        self.render_view = view;
        self.blit_bg = make_blit_bg(
            &self.device,
            &self.blit_bgl,
            &self.render_view,
            &self.sampler,
        );
    }

    fn render(&mut self) {
        let frame_start = Instant::now();
        let output = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(tex)
            | wgpu::CurrentSurfaceTexture::Suboptimal(tex) => tex,
            _ => return,
        };
        let dst_view = output.texture.create_view(&Default::default());

        let active = &self.scenes[self.active_scene];
        let mut frame_scene = VScene::new();
        let transform = Affine::translate((self.pan[0], self.pan[1])) * Affine::scale(self.zoom);
        frame_scene.append(&active.scene, Some(transform));

        let params = RenderParams {
            base_color: active.bg,
            width: self.config.width,
            height: self.config.height,
            antialiasing_method: AaConfig::Area,
        };
        let _ = self.renderer.render_to_texture(
            &self.device,
            &self.queue,
            &frame_scene,
            &self.render_view,
            &params,
        );

        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let mut rp = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("blit_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &dst_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            rp.set_pipeline(&self.blit_pipeline);
            rp.set_bind_group(0, &self.blit_bg, &[]);
            rp.draw(0..3, 0..1);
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
                "Vekta Spike [vello compute] | {} | {} ({} nodes) | {:5.1} FPS ({:.2} ms) | zoom {:.2}x | keys: 1/2/3/R",
                self.backend_label, active.name, active.node_count, fps, avg, self.zoom
            );
            self.window.set_title(&hud);
            update_web_hud(&hud);
        }
    }
}

fn create_render_tex(
    device: &wgpu::Device,
    width: u32,
    height: u32,
) -> (wgpu::Texture, wgpu::TextureView) {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("vello_tex"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let view = tex.create_view(&Default::default());
    (tex, view)
}

fn make_blit_bg(
    device: &wgpu::Device,
    bgl: &wgpu::BindGroupLayout,
    view: &wgpu::TextureView,
    sampler: &wgpu::Sampler,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("blit_bg"),
        layout: bgl,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
        ],
    })
}

fn v_color(c: Color, opacity: f32) -> PColor {
    let [r, g, b, a] = c.to_srgb_u8();
    PColor::from_rgba8(r, g, b, (f32::from(a) * opacity).round() as u8)
}

fn encode_scene(scene: &Scene) -> BuiltScene {
    let mut vs = VScene::new();
    for node in &scene.nodes {
        let solid = node.fill.as_ref().map(|fill| match fill {
            Fill::Solid(c) => *c,
            Fill::LinearGradient { stops, .. }
            | Fill::RadialGradient { stops, .. }
            | Fill::AngularGradient { stops, .. }
            | Fill::DiamondGradient { stops, .. } => stops
                .first()
                .map(|s| s.color)
                .unwrap_or(Color::rgba(1.0, 1.0, 1.0, 1.0)),
            Fill::NoiseTexture { base, .. } => *base,
        });
        match &node.shape {
            ShapeKind::RoundedRect { rect, radius, .. } => {
                let rr = RoundedRect::new(
                    f64::from(rect.x),
                    f64::from(rect.y),
                    f64::from(rect.x + rect.w),
                    f64::from(rect.y + rect.h),
                    f64::from(*radius),
                );
                if let Some(c) = solid {
                    vs.fill(
                        PFill::NonZero,
                        Affine::IDENTITY,
                        v_color(c, node.opacity),
                        None,
                        &rr,
                    );
                }
                if let Some(s) = &node.stroke {
                    vs.stroke(
                        &KStroke::new(f64::from(s.width)),
                        Affine::IDENTITY,
                        v_color(s.color, node.opacity),
                        None,
                        &rr,
                    );
                }
            }
            ShapeKind::Ellipse { cx, cy, rx, ry } => {
                let el = Ellipse::new(
                    (f64::from(*cx), f64::from(*cy)),
                    (f64::from(*rx), f64::from(*ry)),
                    0.0,
                );
                if let Some(c) = solid {
                    vs.fill(
                        PFill::NonZero,
                        Affine::IDENTITY,
                        v_color(c, node.opacity),
                        None,
                        &el,
                    );
                }
                if let Some(s) = &node.stroke {
                    vs.stroke(
                        &KStroke::new(f64::from(s.width)),
                        Affine::IDENTITY,
                        v_color(s.color, node.opacity),
                        None,
                        &el,
                    );
                }
            }
            ShapeKind::Path { commands } => {
                let mut p = BezPath::new();
                for cmd in commands {
                    match *cmd {
                        PathCmd::MoveTo(pt) => p.move_to((f64::from(pt.x), f64::from(pt.y))),
                        PathCmd::LineTo(pt) => p.line_to((f64::from(pt.x), f64::from(pt.y))),
                        PathCmd::CubicTo(c1, c2, pt) => p.curve_to(
                            (f64::from(c1.x), f64::from(c1.y)),
                            (f64::from(c2.x), f64::from(c2.y)),
                            (f64::from(pt.x), f64::from(pt.y)),
                        ),
                        PathCmd::Close => p.close_path(),
                    }
                }
                if let Some(c) = solid {
                    vs.fill(
                        PFill::NonZero,
                        Affine::IDENTITY,
                        v_color(c, node.opacity),
                        None,
                        &p,
                    );
                }
                if let Some(s) = &node.stroke {
                    vs.stroke(
                        &KStroke::new(f64::from(s.width)),
                        Affine::IDENTITY,
                        v_color(s.color, node.opacity),
                        None,
                        &p,
                    );
                }
            }
            ShapeKind::TextStub { .. } => {}
        }
    }
    BuiltScene {
        name: scene.name.clone(),
        node_count: scene.nodes.len(),
        bg: v_color(scene.background, 1.0),
        scene: vs,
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
        let attrs = WindowAttributes::default().with_title("Vekta Spike [vello] — loading...");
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
            match pollster::block_on(GpuState::new(window)) {
                Ok(st) => self.state = Some(st),
                Err(msg) => panic!("{msg}"),
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            let slot = self.pending.clone();
            wasm_bindgen_futures::spawn_local(async move {
                match GpuState::new(window).await {
                    Ok(st) => {
                        st.window.request_redraw();
                        *slot.borrow_mut() = Some(st);
                    }
                    Err(msg) => update_web_hud(&format!("Unsupported: {msg}")),
                }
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
            } => state.dragging = btn == ElementState::Pressed,
            WindowEvent::CursorMoved { position, .. } => {
                if state.dragging
                    && let Some(prev) = state.last_cursor
                {
                    state.pan[0] += position.x - prev.x;
                    state.pan[1] += position.y - prev.y;
                }
                state.last_cursor = Some(position);
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let dy = match delta {
                    MouseScrollDelta::LineDelta(_, y) => f64::from(y),
                    MouseScrollDelta::PixelDelta(p) => p.y / 50.0,
                };
                let old_zoom = state.zoom;
                let new_zoom = (old_zoom * 1.1_f64.powf(dy)).clamp(0.1, 16.0);
                let cursor = state.last_cursor.map(|p| [p.x, p.y]).unwrap_or([
                    f64::from(state.config.width) * 0.5,
                    f64::from(state.config.height) * 0.5,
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
