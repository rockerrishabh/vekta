//! Phase 0 Track A GPU spike: `wgpu` + `lyon` tessellation + real WebGL2-compatible
//! WGSL passes for `ProgressiveBlur`, `GlassRefraction`, and `NoiseTexture`.

use std::fs::{self, File};
use std::io::BufWriter;
use std::path::PathBuf;
use std::time::Instant;

use bytemuck::{Pod, Zeroable};
use lyon::math::point;
use lyon::path::Path;
use lyon::tessellation::{
    BuffersBuilder, FillOptions, FillTessellator, FillVertex, StrokeOptions, StrokeTessellator,
    StrokeVertex, VertexBuffers,
};
use spike_scenes::{BenchmarkReport, Color, Effect, Fill, PathCmd, Scene, ShapeKind, all_scenes};
use wgpu::util::DeviceExt;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Vertex {
    pos: [f32; 2],
    color: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct SceneUniform {
    resolution: [f32; 2],
    _pad: [f32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct EffectUniform {
    rect: [f32; 4],
    resolution: [f32; 2],
    param0: f32,
    param1: f32,
    kind: u32,
    _pad0: u32,
    _pad1: u32,
    _pad2: u32,
}

struct EffectDraw {
    uniform: EffectUniform,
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
    let mut builder = Path::builder();
    match shape {
        ShapeKind::RoundedRect { rect, radius, .. } => {
            let r = radius.min(rect.w * 0.5).min(rect.h * 0.5);
            let k = r * 0.552_284_8;
            let (x0, y0, x1, y1) = (rect.x, rect.y, rect.x + rect.w, rect.y + rect.h);
            builder.begin(point(x0 + r, y0));
            builder.line_to(point(x1 - r, y0));
            builder.cubic_bezier_to(
                point(x1 - r + k, y0),
                point(x1, y0 + r - k),
                point(x1, y0 + r),
            );
            builder.line_to(point(x1, y1 - r));
            builder.cubic_bezier_to(
                point(x1, y1 - r + k),
                point(x1 - r + k, y1),
                point(x1 - r, y1),
            );
            builder.line_to(point(x0 + r, y1));
            builder.cubic_bezier_to(
                point(x0 + r - k, y1),
                point(x0, y1 - r + k),
                point(x0, y1 - r),
            );
            builder.line_to(point(x0, y0 + r));
            builder.cubic_bezier_to(
                point(x0, y0 + r - k),
                point(x0 + r - k, y0),
                point(x0 + r, y0),
            );
            builder.close();
            Some(builder.build())
        }
        ShapeKind::Ellipse { cx, cy, rx, ry } => {
            let k = 0.552_284_8;
            builder.begin(point(*cx, cy - ry));
            builder.cubic_bezier_to(
                point(cx + rx * k, cy - ry),
                point(cx + rx, cy - ry * k),
                point(cx + rx, *cy),
            );
            builder.cubic_bezier_to(
                point(cx + rx, cy + ry * k),
                point(cx + rx * k, cy + ry),
                point(*cx, cy + ry),
            );
            builder.cubic_bezier_to(
                point(cx - rx * k, cy + ry),
                point(cx - rx, cy + ry * k),
                point(cx - rx, *cy),
            );
            builder.cubic_bezier_to(
                point(cx - rx, cy - ry * k),
                point(cx - rx * k, cy - ry),
                point(*cx, cy - ry),
            );
            builder.close();
            Some(builder.build())
        }
        ShapeKind::Path { commands } => {
            let mut started = false;
            for cmd in commands {
                match *cmd {
                    PathCmd::MoveTo(p) => {
                        builder.begin(point(p.x, p.y));
                        started = true;
                    }
                    PathCmd::LineTo(p) if started => {
                        builder.line_to(point(p.x, p.y));
                    }
                    PathCmd::CubicTo(c1, c2, p) if started => {
                        builder.cubic_bezier_to(
                            point(c1.x, c1.y),
                            point(c2.x, c2.y),
                            point(p.x, p.y),
                        );
                    }
                    PathCmd::Close if started => {
                        builder.close();
                        started = false;
                    }
                    _ => {}
                }
            }
            if started {
                builder.end(false);
            }
            Some(builder.build())
        }
        ShapeKind::TextStub { .. } => None,
    }
}

fn tessellate_scene(scene: &Scene) -> (VertexBuffers<Vertex, u32>, Vec<EffectDraw>) {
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
                &mut BuffersBuilder::new(&mut geometry, |vertex: FillVertex<'_>| Vertex {
                    pos: vertex.position().to_array(),
                    color,
                }),
            );

            if let Fill::NoiseTexture { scale, density, .. } = fill
                && let ShapeKind::RoundedRect { rect, .. } = node.shape
            {
                effects.push(EffectDraw {
                    uniform: EffectUniform {
                        rect: [rect.x, rect.y, rect.w, rect.h],
                        resolution: [scene.width as f32, scene.height as f32],
                        param0: *scale,
                        param1: *density,
                        kind: 2,
                        _pad0: 0,
                        _pad1: 0,
                        _pad2: 0,
                    },
                });
            }
        }

        if let Some(stroke) = &node.stroke {
            let color = color_to_f32(stroke.color, node.opacity);
            let _ = stroke_tess.tessellate_path(
                &path,
                &StrokeOptions::default()
                    .with_line_width(stroke.width)
                    .with_tolerance(0.35),
                &mut BuffersBuilder::new(&mut geometry, |vertex: StrokeVertex<'_, '_>| Vertex {
                    pos: vertex.position().to_array(),
                    color,
                }),
            );
        }

        if let ShapeKind::RoundedRect { rect, .. } = node.shape {
            for fx in &node.effects {
                let entry = match fx {
                    Effect::ProgressiveBlur {
                        start_radius,
                        end_radius,
                    } => Some((0u32, *start_radius, *end_radius)),
                    Effect::GlassRefraction { depth, frost } => Some((1u32, *depth, *frost)),
                    _ => None,
                };
                if let Some((kind, p0, p1)) = entry {
                    effects.push(EffectDraw {
                        uniform: EffectUniform {
                            rect: [rect.x, rect.y, rect.w, rect.h],
                            resolution: [scene.width as f32, scene.height as f32],
                            param0: p0,
                            param1: p1,
                            kind,
                            _pad0: 0,
                            _pad1: 0,
                            _pad2: 0,
                        },
                    });
                }
            }
        }
    }

    (geometry, effects)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let iterations: usize = args
        .windows(2)
        .find(|w| w[0] == "--iterations")
        .and_then(|w| w[1].parse().ok())
        .unwrap_or(10);
    let out_dir: Option<PathBuf> = args
        .windows(2)
        .find(|w| w[0] == "--out")
        .map(|w| PathBuf::from(&w[1]));
    if let Some(dir) = &out_dir {
        fs::create_dir_all(dir).expect("create output dir");
    }

    let instance = wgpu::Instance::default();
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        force_fallback_adapter: false,
        compatible_surface: None,
        ..Default::default()
    }))
    .expect("no GPU adapter found");
    let info = adapter.get_info();
    println!(
        "Adapter: {} ({:?}, backend={:?})",
        info.name, info.device_type, info.backend
    );

    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("spike-wgpu-lyon"),
        required_features: wgpu::Features::empty(),
        ..Default::default()
    }))
    .expect("request device");

    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("effects.wgsl"),
        source: wgpu::ShaderSource::Wgsl(include_str!("effects.wgsl").into()),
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
    let geom_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("geom_pl"),
        bind_group_layouts: &[Some(&geom_bgl)],
        immediate_size: 0,
    });
    let format = wgpu::TextureFormat::Rgba8Unorm;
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
        multisample: wgpu::MultisampleState::default(),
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

    let mut reports = Vec::new();
    for scene in all_scenes() {
        let tess_start = Instant::now();
        let (geom, fx_draws) = tessellate_scene(&scene);
        let tess_ms = tess_start.elapsed().as_secs_f64() * 1000.0;

        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("target"),
            size: wgpu::Extent3d {
                width: scene.width,
                height: scene.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let snapshot_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("snapshot_tex"),
            size: wgpu::Extent3d {
                width: scene.width,
                height: scene.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let target_view = target.create_view(&Default::default());
        let snapshot_view = snapshot_tex.create_view(&Default::default());

        let vbuf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("vbuf"),
            contents: bytemuck::cast_slice(&geom.vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let ibuf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("ibuf"),
            contents: bytemuck::cast_slice(&geom.indices),
            usage: wgpu::BufferUsages::INDEX,
        });
        let ubuf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("ubuf"),
            contents: bytemuck::bytes_of(&SceneUniform {
                resolution: [scene.width as f32, scene.height as f32],
                _pad: [0.0; 2],
            }),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let geom_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("geom_bg"),
            layout: &geom_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: ubuf.as_entire_binding(),
            }],
        });

        let fx_bgs: Vec<_> = fx_draws
            .iter()
            .map(|fx| {
                let buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("fx_ubuf"),
                    contents: bytemuck::bytes_of(&fx.uniform),
                    usage: wgpu::BufferUsages::UNIFORM,
                });
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("fx_bg"),
                    layout: &fx_bgl,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: buf.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::TextureView(&snapshot_view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: wgpu::BindingResource::Sampler(&sampler),
                        },
                    ],
                })
            })
            .collect();

        let bg = color_to_f32(scene.background, 1.0);
        let mut samples = Vec::with_capacity(iterations);
        for _ in 0..iterations {
            let t0 = Instant::now();
            let mut encoder = device.create_command_encoder(&Default::default());
            {
                let mut rp = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("geom_pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &target_view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color {
                                r: f64::from(bg[0]),
                                g: f64::from(bg[1]),
                                b: f64::from(bg[2]),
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
                if !geom.indices.is_empty() {
                    rp.set_pipeline(&geom_pipeline);
                    rp.set_bind_group(0, &geom_bg, &[]);
                    rp.set_vertex_buffer(0, vbuf.slice(..));
                    rp.set_index_buffer(ibuf.slice(..), wgpu::IndexFormat::Uint32);
                    rp.draw_indexed(0..geom.indices.len() as u32, 0, 0..1);
                }
            }

            if !fx_bgs.is_empty() {
                encoder.copy_texture_to_texture(
                    target.as_image_copy(),
                    snapshot_tex.as_image_copy(),
                    wgpu::Extent3d {
                        width: scene.width,
                        height: scene.height,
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
                rp.set_pipeline(&fx_pipeline);
                for bg_fx in &fx_bgs {
                    rp.set_bind_group(0, bg_fx, &[]);
                    rp.draw(0..6, 0..1);
                }
            }

            queue.submit([encoder.finish()]);
            let _ = device.poll(wgpu::PollType::wait_indefinitely());
            samples.push(t0.elapsed().as_secs_f64() * 1000.0);
        }

        if let Some(dir) = &out_dir {
            save_texture_png(
                &device,
                &queue,
                &target,
                scene.width,
                scene.height,
                &dir.join(format!("wgpu_lyon_{}.png", scene.name)),
            );
        }

        let report = BenchmarkReport::from_samples(
            "wgpu-lyon",
            &scene,
            samples,
            format!(
                "One-time CPU tess={tess_ms:.2}ms, verts={}, indices={}, wgsl_fx_passes={}. WebGL2-safe (no compute).",
                geom.vertices.len(),
                geom.indices.len(),
                fx_bgs.len()
            ),
        );
        println!(
            "[wgpu-lyon] {:<20} nodes={:<6} avg={:>7.2}ms p50={:>7.2}ms p95={:>7.2}ms fps={:>7.1}  (tess={tess_ms:.1}ms, fx={})",
            report.scene,
            report.node_count,
            report.frame_ms_avg,
            report.frame_ms_p50,
            report.frame_ms_p95,
            report.fps_avg,
            fx_bgs.len()
        );
        reports.push(report);
    }

    if let Some(dir) = &out_dir {
        let json = serde_json::to_string_pretty(&reports).expect("serialize");
        fs::write(dir.join("wgpu_lyon_benchmark_report.json"), json).expect("write json");
    }
}

fn save_texture_png(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    width: u32,
    height: u32,
    path: &std::path::Path,
) {
    let bytes_per_row = (width * 4).next_multiple_of(256);
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("readback"),
        size: u64::from(bytes_per_row) * u64::from(height),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &readback,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(bytes_per_row),
                rows_per_image: None,
            },
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    queue.submit([encoder.finish()]);
    readback.slice(..).map_async(wgpu::MapMode::Read, |r| {
        r.expect("map readback");
    });
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    let data = readback.slice(..).get_mapped_range().expect("mapped range");
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    for row in data.chunks_exact(bytes_per_row as usize) {
        pixels.extend_from_slice(&row[..(width * 4) as usize]);
    }
    drop(data);
    readback.unmap();

    let file = File::create(path).expect("create png");
    let mut enc = png::Encoder::new(BufWriter::new(file), width, height);
    enc.set_color(png::ColorType::Rgba);
    let mut writer = enc.write_header().expect("png header");
    writer.write_image_data(&pixels).expect("png data");
}
