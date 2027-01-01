//! Phase 0 Track A GPU spike: `vello_gpu` 0.5.0 (Sparse Strips: CPU preprocessing + GPU compositing).

use std::fs::{self, File};
use std::io::BufWriter;
use std::path::PathBuf;
use std::time::Instant;

use spike_scenes::{BenchmarkReport, Color, Fill, PathCmd, Scene, ShapeKind, all_scenes};
use vello_gpu::color::AlphaColor;
use vello_gpu::kurbo::{BezPath, Ellipse, Rect as KRect, RoundedRect, Shape, Stroke as KStroke};
use vello_gpu::{
    RenderOptions, RenderSize, RenderTarget, RenderTargetConfig, Renderer, Scene as VgScene,
    TextureBindings,
};

fn vg_color(c: Color, opacity: f32) -> AlphaColor<vello_gpu::color::Srgb> {
    let [r, g, b, a] = c.to_srgb_u8();
    AlphaColor::from_rgba8(r, g, b, (f32::from(a) * opacity).round() as u8)
}

fn build_path(shape: &ShapeKind) -> Option<BezPath> {
    match shape {
        ShapeKind::RoundedRect { rect, radius, .. } => Some(
            RoundedRect::new(
                f64::from(rect.x),
                f64::from(rect.y),
                f64::from(rect.x + rect.w),
                f64::from(rect.y + rect.h),
                f64::from(*radius),
            )
            .to_path(0.25),
        ),
        ShapeKind::Ellipse { cx, cy, rx, ry } => Some(
            Ellipse::new(
                (f64::from(*cx), f64::from(*cy)),
                (f64::from(*rx), f64::from(*ry)),
                0.0,
            )
            .to_path(0.25),
        ),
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
            Some(p)
        }
        ShapeKind::TextStub { .. } => None,
    }
}

fn encode_scene(scene: &Scene, vg: &mut VgScene) {
    vg.set_paint(vg_color(scene.background, 1.0));
    vg.fill_rect(&KRect::new(
        0.0,
        0.0,
        f64::from(scene.width),
        f64::from(scene.height),
    ));

    for node in &scene.nodes {
        let Some(path) = build_path(&node.shape) else {
            continue;
        };
        if let Some(fill) = &node.fill {
            let solid = match fill {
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
            vg.set_paint(vg_color(solid, node.opacity));
            vg.fill_path(&path);
        }
        if let Some(stroke) = &node.stroke {
            vg.set_paint(vg_color(stroke.color, node.opacity));
            vg.set_stroke(KStroke::new(f64::from(stroke.width)));
            vg.stroke_path(&path);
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
        label: Some("spike-wgpu-vello-gpu"),
        required_features: wgpu::Features::empty(),
        ..Default::default()
    }))
    .expect("request device");

    let format = wgpu::TextureFormat::Rgba8Unorm;
    let mut reports = Vec::new();
    let bindings = TextureBindings::new();

    for scene in all_scenes() {
        let width = scene.width as u16;
        let height = scene.height as u16;
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("vg_target"),
            size: wgpu::Extent3d {
                width: scene.width,
                height: scene.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        let (mut renderer, mut resources) = Renderer::new(
            &device,
            &queue,
            &RenderTargetConfig {
                format,
                width,
                height,
            },
        );
        let depth_view = renderer.create_depth_texture_view(&RenderSize { width, height });

        // Retained scene (pan/zoom / static GPU replay baseline — apples-to-apples with vello)
        let mut vg_scene = VgScene::new(width, height);
        let encode_t0 = Instant::now();
        encode_scene(&scene, &mut vg_scene);
        let encode_ms = encode_t0.elapsed().as_secs_f64() * 1000.0;

        // Warmup frame (excluded from p50/p95)
        {
            let mut encoder = device.create_command_encoder(&Default::default());
            renderer
                .render(
                    &vg_scene,
                    &mut resources,
                    &mut encoder,
                    RenderTarget {
                        view: &view,
                        depth_view: Some(&depth_view),
                    },
                    &bindings,
                    RenderOptions::default(),
                )
                .expect("vello_gpu warmup");
            queue.submit([encoder.finish()]);
            let _ = device.poll(wgpu::PollType::wait_indefinitely());
        }

        let mut samples = Vec::with_capacity(iterations);
        for _ in 0..iterations {
            let t0 = Instant::now();
            let mut encoder = device.create_command_encoder(&Default::default());
            renderer
                .render(
                    &vg_scene,
                    &mut resources,
                    &mut encoder,
                    RenderTarget {
                        view: &view,
                        depth_view: Some(&depth_view),
                    },
                    &bindings,
                    RenderOptions::default(),
                )
                .expect("vello_gpu render");
            queue.submit([encoder.finish()]);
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
                &dir.join(format!("vello_gpu_{}.png", scene.name)),
            );
        }

        let report = BenchmarkReport::from_samples(
            "vello_gpu",
            &scene,
            samples,
            format!(
                "Retained scene replay (one-time CPU sparse-strip encode={encode_ms:.2}ms). Built-in `webgl` GLSL feature available; mask layers/complex filter graphs unsupported upstream."
            ),
        );
        println!(
            "[vello_gpu] {:<20} nodes={:<6} avg={:>7.2}ms p50={:>7.2}ms p95={:>7.2}ms fps={:>7.1}  (encode={encode_ms:.1}ms)",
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
        fs::write(dir.join("vello_gpu_benchmark_report.json"), json).expect("write json");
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
