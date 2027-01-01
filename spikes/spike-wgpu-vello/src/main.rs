//! Phase 0 Track A GPU spike: compute-centric `vello` 0.12.1 (WebGPU / compute shaders required).

use std::fs::{self, File};
use std::io::BufWriter;
use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::time::Instant;

use spike_scenes::{BenchmarkReport, Color, Fill, PathCmd, Scene, ShapeKind, all_scenes};
use vello::kurbo::{Affine, BezPath, Ellipse, RoundedRect, Stroke as KStroke};
use vello::peniko::{Color as PColor, Fill as PFill};
use vello::{AaConfig, AaSupport, RenderParams, Renderer, RendererOptions, Scene as VScene};

fn v_color(c: Color, opacity: f32) -> PColor {
    let [r, g, b, a] = c.to_srgb_u8();
    PColor::from_rgba8(r, g, b, (f32::from(a) * opacity).round() as u8)
}

fn encode_scene(scene: &Scene, vs: &mut VScene) {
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
        label: Some("spike-wgpu-vello"),
        required_features: wgpu::Features::empty(),
        ..Default::default()
    }))
    .expect("request device");

    let mut renderer = Renderer::new(
        &device,
        RendererOptions {
            use_cpu: false,
            antialiasing_support: AaSupport::all(),
            num_init_threads: NonZeroUsize::new(1),
            ..Default::default()
        },
    )
    .expect("create vello renderer");

    let mut reports = Vec::new();

    for scene in all_scenes() {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("vello_target"),
            size: wgpu::Extent3d {
                width: scene.width,
                height: scene.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());

        let encode_t0 = Instant::now();
        let mut vscene = VScene::new();
        encode_scene(&scene, &mut vscene);
        let encode_ms = encode_t0.elapsed().as_secs_f64() * 1000.0;

        let params = RenderParams {
            base_color: v_color(scene.background, 1.0),
            width: scene.width,
            height: scene.height,
            antialiasing_method: AaConfig::Area,
        };

        // Warmup frame (excludes shader compilation spike)
        renderer
            .render_to_texture(&device, &queue, &vscene, &view, &params)
            .expect("vello warmup");
        let _ = device.poll(wgpu::PollType::wait_indefinitely());

        let mut samples = Vec::with_capacity(iterations);
        for _ in 0..iterations {
            let t0 = Instant::now();
            renderer
                .render_to_texture(&device, &queue, &vscene, &view, &params)
                .expect("vello render");
            let _ = device.poll(wgpu::PollType::wait_indefinitely());
            samples.push(t0.elapsed().as_secs_f64() * 1000.0);
        }

        if let Some(dir) = &out_dir {
            save_texture_png(
                &device,
                &queue,
                &texture,
                scene.width,
                scene.height,
                &dir.join(format!("wgpu_vello_{}.png", scene.name)),
            );
        }

        let report = BenchmarkReport::from_samples(
            "wgpu-vello",
            &scene,
            samples,
            format!(
                "Retained scene replay (one-time encode={encode_ms:.2}ms). Requires compute shaders (WebGPU; no WebGL2)."
            ),
        );
        println!(
            "[wgpu-vello] {:<20} nodes={:<6} avg={:>7.2}ms p50={:>7.2}ms p95={:>7.2}ms fps={:>7.1}  (encode={encode_ms:.1}ms)",
            report.scene,
            report.node_count,
            report.frame_ms_avg,
            report.frame_ms_p50,
            report.frame_ms_p95,
            report.fps_avg,
        );
        reports.push(report);
    }

    if let Some(dir) = &out_dir {
        let json = serde_json::to_string_pretty(&reports).expect("serialize");
        fs::write(dir.join("vello_benchmark_report.json"), json).expect("write json");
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
