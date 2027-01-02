//! Phase 0 Track A text stack spike: `parley` 0.14.0 vs `cosmic-text` 0.19.0
//! benchmarked on `S5_typography_color` strings + dense multi-line wrapping.

use std::time::Instant;

use cosmic_text::{Attrs, Buffer, FontSystem, Metrics, Shaping, Weight};
use parley::{FontContext, FontWeight, Layout, LayoutContext, PositionedLayoutItem, StyleProperty};
use spike_scenes::{ShapeKind, s5_typography_color};

const ITERATIONS: usize = 200;

const DENSE_PARAGRAPH: &str = "\
Vekta is an open-source, fully offline, pure-Rust vector and UI design editor aiming for full \
Figma Design parity across Windows and the Web. Ligatures: fi fl ffi ffl. Numerals: 0123456789. \
Mixed BiDi RTL: مرحبا بكم في فيكتا للتصميم المتجهي. CJK fallback: こんにちは世界・矢量设计工具。\
Variable axes, OpenType stylistic sets, rich inline spans, and text-on-path positioning all rely \
on accurate glyph IDs, advances, and cluster mappings directly compatible with Vello and Skrifa.";

fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let idx = ((sorted.len() - 1) as f64 * p).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

fn summarize(label: &str, mut samples: Vec<f64>, glyphs: usize, lines: usize, init_ms: f64) {
    samples.sort_by(|a, b| a.total_cmp(b));
    let avg = samples.iter().sum::<f64>() / samples.len().max(1) as f64;
    let p50 = percentile(&samples, 0.50);
    let p95 = percentile(&samples, 0.95);
    println!(
        "[{label:<26}] init={init_ms:>7.2}ms | avg={avg:>6.3}ms p50={p50:>6.3}ms p95={p95:>6.3}ms | glyphs={glyphs:<4} lines={lines}"
    );
}

fn main() {
    let s5 = s5_typography_color();
    let samples: Vec<(f32, f32, String)> = s5
        .nodes
        .into_iter()
        .filter_map(|n| match n.shape {
            ShapeKind::TextStub {
                font_size,
                weight,
                content,
                ..
            } => Some((font_size, weight, content)),
            _ => None,
        })
        .collect();

    println!("=== Phase 0 Track A Text Spike (iterations={ITERATIONS}) ===");
    bench_parley_s5(&samples);
    bench_cosmic_s5(&samples);
    println!();
    bench_parley_dense();
    bench_cosmic_dense();
}

fn bench_parley_s5(samples: &[(f32, f32, String)]) {
    let t_init = Instant::now();
    let mut font_cx = FontContext::new();
    let mut layout_cx: LayoutContext<()> = LayoutContext::new();
    let init_ms = t_init.elapsed().as_secs_f64() * 1000.0;

    let mut times = Vec::with_capacity(ITERATIONS);
    let mut total_glyphs = 0usize;
    let mut total_lines = 0usize;

    for iter in 0..ITERATIONS {
        let t0 = Instant::now();
        let mut g = 0usize;
        let mut l = 0usize;
        for (size, weight, text) in samples {
            let mut b = layout_cx.ranged_builder(&mut font_cx, text, 1.0, true);
            b.push_default(StyleProperty::FontSize(*size));
            b.push_default(StyleProperty::FontWeight(FontWeight::new(*weight)));
            let mut layout: Layout<()> = b.build(text);
            layout.break_all_lines(Some(1600.0));
            for line in layout.lines() {
                l += 1;
                for item in line.items() {
                    if let PositionedLayoutItem::GlyphRun(run) = item {
                        g += run.glyphs().count();
                    }
                }
            }
        }
        times.push(t0.elapsed().as_secs_f64() * 1000.0);
        if iter == 0 {
            total_glyphs = g;
            total_lines = l;
        }
    }

    summarize("parley 0.14 S5", times, total_glyphs, total_lines, init_ms);
}

fn bench_cosmic_s5(samples: &[(f32, f32, String)]) {
    let t_init = Instant::now();
    let mut font_system = FontSystem::new();
    let init_ms = t_init.elapsed().as_secs_f64() * 1000.0;

    let mut times = Vec::with_capacity(ITERATIONS);
    let mut total_glyphs = 0usize;
    let mut total_lines = 0usize;

    for iter in 0..ITERATIONS {
        let t0 = Instant::now();
        let mut g = 0usize;
        let mut l = 0usize;
        for (size, weight, text) in samples {
            let metrics = Metrics::new(*size, size * 1.25);
            let mut buffer = Buffer::new(&mut font_system, metrics);
            let mut bw = buffer.borrow_with(&mut font_system);
            bw.set_size(Some(1600.0), None);
            let attrs = Attrs::new().weight(Weight(*weight as u16));
            bw.set_text(text, &attrs, Shaping::Advanced, None);
            bw.shape_until_scroll(true);
            for run in bw.layout_runs() {
                l += 1;
                g += run.glyphs.len();
            }
        }
        times.push(t0.elapsed().as_secs_f64() * 1000.0);
        if iter == 0 {
            total_glyphs = g;
            total_lines = l;
        }
    }

    summarize("cosmic 0.19 S5", times, total_glyphs, total_lines, init_ms);
}

fn bench_parley_dense() {
    let t_init = Instant::now();
    let mut font_cx = FontContext::new();
    let mut layout_cx: LayoutContext<()> = LayoutContext::new();
    let init_ms = t_init.elapsed().as_secs_f64() * 1000.0;

    let mut times = Vec::with_capacity(ITERATIONS);
    let mut total_glyphs = 0usize;
    let mut total_lines = 0usize;

    for iter in 0..ITERATIONS {
        let t0 = Instant::now();
        let mut b = layout_cx.ranged_builder(&mut font_cx, DENSE_PARAGRAPH, 1.0, true);
        b.push_default(StyleProperty::FontSize(18.0));
        b.push_default(StyleProperty::FontWeight(FontWeight::new(400.0)));
        b.push(StyleProperty::FontWeight(FontWeight::new(700.0)), 0..5);
        b.push(StyleProperty::FontSize(22.0), 0..5);
        let mut layout: Layout<()> = b.build(DENSE_PARAGRAPH);
        layout.break_all_lines(Some(480.0));
        let mut g = 0usize;
        let mut l = 0usize;
        for line in layout.lines() {
            l += 1;
            for item in line.items() {
                if let PositionedLayoutItem::GlyphRun(run) = item {
                    g += run.glyphs().count();
                }
            }
        }
        times.push(t0.elapsed().as_secs_f64() * 1000.0);
        if iter == 0 {
            total_glyphs = g;
            total_lines = l;
        }
    }

    summarize(
        "parley 0.14 dense-wrap",
        times,
        total_glyphs,
        total_lines,
        init_ms,
    );
}

fn bench_cosmic_dense() {
    let t_init = Instant::now();
    let mut font_system = FontSystem::new();
    let init_ms = t_init.elapsed().as_secs_f64() * 1000.0;

    let mut times = Vec::with_capacity(ITERATIONS);
    let mut total_glyphs = 0usize;
    let mut total_lines = 0usize;

    for iter in 0..ITERATIONS {
        let t0 = Instant::now();
        let metrics = Metrics::new(18.0, 24.0);
        let mut buffer = Buffer::new(&mut font_system, metrics);
        let mut bw = buffer.borrow_with(&mut font_system);
        bw.set_size(Some(480.0), None);
        let spans = [
            (&DENSE_PARAGRAPH[..5], Attrs::new().weight(Weight::BOLD)),
            (&DENSE_PARAGRAPH[5..], Attrs::new()),
        ];
        bw.set_rich_text(spans, &Attrs::new(), Shaping::Advanced, None);
        bw.shape_until_scroll(true);
        let mut g = 0usize;
        let mut l = 0usize;
        for run in bw.layout_runs() {
            l += 1;
            g += run.glyphs.len();
        }
        times.push(t0.elapsed().as_secs_f64() * 1000.0);
        if iter == 0 {
            total_glyphs = g;
            total_lines = l;
        }
    }

    summarize(
        "cosmic 0.19 dense-wrap",
        times,
        total_glyphs,
        total_lines,
        init_ms,
    );
}
