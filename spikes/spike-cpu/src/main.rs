//! Phase 0 Track A baseline runner benchmarking `tiny-skia` and `vello_cpu`
//! against the shared deterministic scenes `S1`–`S5` from `spike-scenes`.

use std::fs;
use std::path::PathBuf;
use std::time::Instant;

use spike_scenes::{
    BenchmarkReport, BlendMode, Color, Fill, PathCmd, Scene, ShapeKind, all_scenes,
};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let iterations: usize = args
        .windows(2)
        .find(|w| w[0] == "--iterations")
        .and_then(|w| w[1].parse().ok())
        .unwrap_or(5);
    let out_dir: Option<PathBuf> = args
        .windows(2)
        .find(|w| w[0] == "--out")
        .map(|w| PathBuf::from(&w[1]));

    if let Some(dir) = &out_dir {
        fs::create_dir_all(dir).expect("create output directory");
    }

    let scenes = all_scenes();
    let mut reports = Vec::new();

    for scene in &scenes {
        let ts_report = bench_tiny_skia(scene, iterations, out_dir.as_deref());
        println!(
            "[tiny-skia] {:<20} nodes={:<6} avg={:>8.2}ms p50={:>8.2}ms p95={:>8.2}ms fps={:>6.1}",
            ts_report.scene,
            ts_report.node_count,
            ts_report.frame_ms_avg,
            ts_report.frame_ms_p50,
            ts_report.frame_ms_p95,
            ts_report.fps_avg,
        );
        reports.push(ts_report);

        let vc_report = bench_vello_cpu(scene, iterations, out_dir.as_deref());
        println!(
            "[vello_cpu] {:<20} nodes={:<6} avg={:>8.2}ms p50={:>8.2}ms p95={:>8.2}ms fps={:>6.1}",
            vc_report.scene,
            vc_report.node_count,
            vc_report.frame_ms_avg,
            vc_report.frame_ms_p50,
            vc_report.frame_ms_p95,
            vc_report.fps_avg,
        );
        reports.push(vc_report);
    }

    if let Some(dir) = &out_dir {
        let json = serde_json::to_string_pretty(&reports).expect("serialize reports");
        fs::write(dir.join("cpu_benchmark_report.json"), json).expect("write report json");
        println!("Saved PNGs and report JSON to {}", dir.display());
    }
}

fn ts_color(c: Color, opacity: f32) -> tiny_skia::Color {
    let [r, g, b, a] = c.to_srgb_u8();
    tiny_skia::Color::from_rgba8(r, g, b, (f32::from(a) * opacity).round() as u8)
}

fn ts_blend(mode: BlendMode) -> tiny_skia::BlendMode {
    match mode {
        BlendMode::Normal => tiny_skia::BlendMode::SourceOver,
        BlendMode::Multiply => tiny_skia::BlendMode::Multiply,
        BlendMode::Screen => tiny_skia::BlendMode::Screen,
        BlendMode::Overlay => tiny_skia::BlendMode::Overlay,
        BlendMode::Darken => tiny_skia::BlendMode::Darken,
        BlendMode::Lighten => tiny_skia::BlendMode::Lighten,
        BlendMode::SoftLight => tiny_skia::BlendMode::SoftLight,
        BlendMode::Difference => tiny_skia::BlendMode::Difference,
    }
}

fn build_ts_path(shape: &ShapeKind) -> Option<tiny_skia::Path> {
    let mut pb = tiny_skia::PathBuilder::new();
    match shape {
        ShapeKind::RoundedRect { rect, radius, .. } => {
            let r = radius.min(rect.w * 0.5).min(rect.h * 0.5);
            let k = r * 0.552_284_8;
            let (x0, y0, x1, y1) = (rect.x, rect.y, rect.x + rect.w, rect.y + rect.h);
            pb.move_to(x0 + r, y0);
            pb.line_to(x1 - r, y0);
            pb.cubic_to(x1 - r + k, y0, x1, y0 + r - k, x1, y0 + r);
            pb.line_to(x1, y1 - r);
            pb.cubic_to(x1, y1 - r + k, x1 - r + k, y1, x1 - r, y1);
            pb.line_to(x0 + r, y1);
            pb.cubic_to(x0 + r - k, y1, x0, y1 - r + k, x0, y1 - r);
            pb.line_to(x0, y0 + r);
            pb.cubic_to(x0, y0 + r - k, x0 + r - k, y0, x0 + r, y0);
            pb.close();
            pb.finish()
        }
        ShapeKind::Ellipse { cx, cy, rx, ry } => tiny_skia::PathBuilder::from_oval(
            tiny_skia::Rect::from_ltrb(cx - rx, cy - ry, cx + rx, cy + ry)?,
        ),
        ShapeKind::Path { commands } => {
            for cmd in commands {
                match *cmd {
                    PathCmd::MoveTo(p) => pb.move_to(p.x, p.y),
                    PathCmd::LineTo(p) => pb.line_to(p.x, p.y),
                    PathCmd::CubicTo(c1, c2, p) => pb.cubic_to(c1.x, c1.y, c2.x, c2.y, p.x, p.y),
                    PathCmd::Close => pb.close(),
                }
            }
            pb.finish()
        }
        ShapeKind::TextStub { .. } => None,
    }
}

fn bench_tiny_skia(
    scene: &Scene,
    iterations: usize,
    out_dir: Option<&std::path::Path>,
) -> BenchmarkReport {
    let mut pixmap = tiny_skia::Pixmap::new(scene.width, scene.height).expect("create pixmap");
    let mut samples = Vec::with_capacity(iterations);

    for iter in 0..iterations {
        let start = Instant::now();
        pixmap.fill(ts_color(scene.background, 1.0));
        for node in &scene.nodes {
            let Some(path) = build_ts_path(&node.shape) else {
                continue;
            };
            if let Some(fill) = &node.fill {
                let mut paint = tiny_skia::Paint {
                    anti_alias: true,
                    blend_mode: ts_blend(node.blend_mode),
                    ..Default::default()
                };
                match fill {
                    Fill::Solid(c) => paint.set_color(ts_color(*c, node.opacity)),
                    Fill::LinearGradient { start, end, stops } => {
                        let ts_stops: Vec<_> = stops
                            .iter()
                            .map(|s| {
                                tiny_skia::GradientStop::new(
                                    s.offset,
                                    ts_color(s.color, node.opacity),
                                )
                            })
                            .collect();
                        if let Some(shader) = tiny_skia::LinearGradient::new(
                            tiny_skia::Point::from_xy(start.x, start.y),
                            tiny_skia::Point::from_xy(end.x, end.y),
                            ts_stops,
                            tiny_skia::SpreadMode::Pad,
                            tiny_skia::Transform::identity(),
                        ) {
                            paint.shader = shader;
                        }
                    }
                    Fill::RadialGradient {
                        center,
                        radius,
                        stops,
                    } => {
                        let ts_stops: Vec<_> = stops
                            .iter()
                            .map(|s| {
                                tiny_skia::GradientStop::new(
                                    s.offset,
                                    ts_color(s.color, node.opacity),
                                )
                            })
                            .collect();
                        if let Some(shader) = tiny_skia::RadialGradient::new(
                            tiny_skia::Point::from_xy(center.x, center.y),
                            0.0,
                            tiny_skia::Point::from_xy(center.x, center.y),
                            *radius,
                            ts_stops,
                            tiny_skia::SpreadMode::Pad,
                            tiny_skia::Transform::identity(),
                        ) {
                            paint.shader = shader;
                        }
                    }
                    Fill::AngularGradient { stops, .. } | Fill::DiamondGradient { stops, .. } => {
                        if let Some(first) = stops.first() {
                            paint.set_color(ts_color(first.color, node.opacity));
                        }
                    }
                    Fill::NoiseTexture { base, .. } => {
                        paint.set_color(ts_color(*base, node.opacity));
                    }
                }
                pixmap.fill_path(
                    &path,
                    &paint,
                    tiny_skia::FillRule::Winding,
                    tiny_skia::Transform::identity(),
                    None,
                );
            }
            if let Some(stroke) = &node.stroke {
                let paint = tiny_skia::Paint {
                    anti_alias: true,
                    blend_mode: ts_blend(node.blend_mode),
                    ..Default::default()
                };
                let mut paint = paint;
                paint.set_color(ts_color(stroke.color, node.opacity));
                let ts_stroke = tiny_skia::Stroke {
                    width: stroke.width,
                    ..Default::default()
                };
                pixmap.stroke_path(
                    &path,
                    &paint,
                    &ts_stroke,
                    tiny_skia::Transform::identity(),
                    None,
                );
            }
        }
        samples.push(start.elapsed().as_secs_f64() * 1000.0);

        if iter == 0
            && let Some(dir) = out_dir
        {
            pixmap
                .save_png(dir.join(format!("tiny_skia_{}.png", scene.name)))
                .expect("save tiny-skia png");
        }
    }

    BenchmarkReport::from_samples(
        "tiny-skia",
        scene,
        samples,
        "Baseline only: no text shaping, shadows, blur, progressive blur, glass, noise, angular/diamond gradients.",
    )
}

fn vc_color(c: Color, opacity: f32) -> vello_cpu::color::AlphaColor<vello_cpu::color::Srgb> {
    let [r, g, b, a] = c.to_srgb_u8();
    vello_cpu::color::AlphaColor::from_rgba8(r, g, b, (f32::from(a) * opacity).round() as u8)
}

fn build_vc_path(shape: &ShapeKind) -> Option<vello_cpu::kurbo::BezPath> {
    use vello_cpu::kurbo::{BezPath, Ellipse, RoundedRect, Shape};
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
            let mut path = BezPath::new();
            for cmd in commands {
                match *cmd {
                    PathCmd::MoveTo(p) => path.move_to((f64::from(p.x), f64::from(p.y))),
                    PathCmd::LineTo(p) => path.line_to((f64::from(p.x), f64::from(p.y))),
                    PathCmd::CubicTo(c1, c2, p) => path.curve_to(
                        (f64::from(c1.x), f64::from(c1.y)),
                        (f64::from(c2.x), f64::from(c2.y)),
                        (f64::from(p.x), f64::from(p.y)),
                    ),
                    PathCmd::Close => path.close_path(),
                }
            }
            Some(path)
        }
        ShapeKind::TextStub { .. } => None,
    }
}

fn bench_vello_cpu(
    scene: &Scene,
    iterations: usize,
    out_dir: Option<&std::path::Path>,
) -> BenchmarkReport {
    use vello_cpu::kurbo::{Rect as KRect, Stroke as KStroke};
    use vello_cpu::{Pixmap, RenderContext, Resources};

    let mut resources = Resources::new();
    let mut target = Pixmap::new(scene.width as u16, scene.height as u16);
    let mut samples = Vec::with_capacity(iterations);

    for iter in 0..iterations {
        let start = Instant::now();
        let mut ctx = RenderContext::new(scene.width as u16, scene.height as u16);
        ctx.set_paint(vc_color(scene.background, 1.0));
        ctx.fill_rect(&KRect::new(
            0.0,
            0.0,
            f64::from(scene.width),
            f64::from(scene.height),
        ));

        for node in &scene.nodes {
            let Some(path) = build_vc_path(&node.shape) else {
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
                ctx.set_paint(vc_color(solid, node.opacity));
                ctx.fill_path(&path);
            }
            if let Some(stroke) = &node.stroke {
                ctx.set_paint(vc_color(stroke.color, node.opacity));
                ctx.set_stroke(KStroke::new(f64::from(stroke.width)));
                ctx.stroke_path(&path);
            }
        }
        ctx.flush();
        ctx.render(&mut target, &mut resources);
        samples.push(start.elapsed().as_secs_f64() * 1000.0);

        if iter == 0
            && let Some(dir) = out_dir
        {
            let png_bytes = target.clone().into_png().expect("encode vello_cpu png");
            fs::write(dir.join(format!("vello_cpu_{}.png", scene.name)), png_bytes)
                .expect("save vello_cpu png");
        }
    }

    BenchmarkReport::from_samples(
        "vello_cpu",
        scene,
        samples,
        "Geometry/solid baseline (u8 single-threaded). Effects/gradients/blends/text evaluated separately.",
    )
}
