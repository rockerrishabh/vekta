//! Reproducible M02.5 performance baselines for the document engine and the
//! CPU renderer. Deterministic scenes (fixed grid, no randomness) at three
//! sizes; each operation is timed over repeated runs and reported as
//! median/min. Run with:
//!
//! ```powershell
//! cargo run --release -p vekta-wasm --example perf_baseline
//! ```
//!
//! Optional environment variables:
//! - `VEKTA_PERF_RUNS`: timed repetitions per operation (default 5, min 1).
//! - `VEKTA_PERF_SIZES`: comma-separated rectangle counts (default `100,1000,10000`).
//! - `VEKTA_PERF_COMMIT`: commit label recorded in the header (default `unknown`).

use std::collections::BTreeMap;
use std::io::Cursor;
use std::time::Instant;

use vekta_core::{
    Document, EditorCommand, EditorSession, NodeId, RgbaColor, Transaction, VektaPackage,
    read_vekta_archive, write_vekta_archive,
};
use vekta_wasm::VektaWasmEngine;

const VIEW_W: f64 = 1920.0;
const VIEW_H: f64 = 1080.0;

fn build_document(rect_count: usize) -> (Document, NodeId) {
    let mut session = EditorSession::new_untitled();
    let page_id = session.active_page();
    let mut first_id = None;
    let mut created = 0usize;
    while created < rect_count {
        let batch = (rect_count - created).min(500);
        let commands = (0..batch)
            .map(|i| {
                let index = created + i;
                let column = (index % 100) as f64;
                let row = (index / 100) as f64;
                let id = NodeId::new();
                if first_id.is_none() {
                    first_id = Some(id);
                }
                EditorCommand::CreateRectangle {
                    id,
                    page_id,
                    name: None,
                    x: column * 20.0,
                    y: row * 20.0,
                    width: 12.0,
                    height: 12.0,
                    fill: RgbaColor::rgb(99, 102, 241),
                }
            })
            .collect();
        session
            .apply_transaction(Transaction::new(session.revision(), "fixture", commands))
            .expect("fixture transaction must apply");
        created += batch;
    }
    (
        session.document().clone(),
        first_id.expect("at least one rect"),
    )
}

fn median_min(samples: &[f64]) -> (f64, f64) {
    let mut sorted = samples.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let median = sorted[sorted.len() / 2];
    (median, sorted[0])
}

fn time_runs<F: FnMut()>(runs: usize, warmup: usize, mut op: F) -> (f64, f64) {
    for _ in 0..warmup {
        op();
    }
    let mut samples = Vec::with_capacity(runs);
    for _ in 0..runs {
        let start = Instant::now();
        op();
        samples.push(start.elapsed().as_secs_f64() * 1_000.0);
    }
    median_min(&samples)
}

fn main() {
    let runs = std::env::var("VEKTA_PERF_RUNS")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .filter(|v| *v >= 1)
        .unwrap_or(5);
    let sizes: Vec<usize> = std::env::var("VEKTA_PERF_SIZES")
        .ok()
        .and_then(|v| {
            v.split(',')
                .map(|part| part.trim().parse::<usize>().ok())
                .collect::<Option<Vec<_>>>()
        })
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| vec![100, 1_000, 10_000]);
    let commit = std::env::var("VEKTA_PERF_COMMIT").unwrap_or_else(|_| "unknown".into());
    let cores = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(0);

    println!("# Vekta performance baseline (M02.5 gate 8)");
    println!();
    println!("- Commit: `{commit}`");
    println!(
        "- Environment: {} {}, {} logical cores, profile: {}",
        std::env::consts::OS,
        std::env::consts::ARCH,
        cores,
        if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        }
    );
    println!(
        "- Rust: {}",
        option_env!("RUSTC_VERSION").unwrap_or("unknown")
    );
    println!("- Viewport: {VIEW_W:.0}x{VIEW_H:.0} @1.0 DPR, repetitions: {runs} (+1 warmup)");
    println!();
    println!("| Rectangles | Operation | Median ms | Min ms | Notes |");
    println!("| ---: | --- | ---: | ---: | --- |");

    let mut engine = VektaWasmEngine::new();
    engine.resize(VIEW_W, VIEW_H, 1.0).expect("resize");

    for &size in &sizes {
        let (document, first_id) = build_document(size);
        let doc_json = serde_json::to_string(&document).expect("serialize fixture");

        // Engine document load (includes validation).
        let (median, min) = time_runs(runs, 1, || {
            engine
                .load_document_json(&doc_json, true)
                .expect("load fixture");
        });
        println!(
            "| {size} | engine_load_document | {median:.2} | {min:.2} | {size} rects, validation included |"
        );

        engine.zoom_100().expect("zoom");
        let expected_px = (VIEW_W * VIEW_H * 4.0) as usize;
        let (median, min) = time_runs(runs, 1, || {
            let frame = engine.render_cpu_rgba_snapshot();
            assert_eq!(frame.len(), expected_px);
            std::hint::black_box(&frame);
        });
        println!(
            "| {size} | render_cpu_frame | {median:.2} | {min:.2} | 1920x1080 RGBA snapshot |"
        );

        // One small edit transaction + undo, timed together per repetition.
        let (median, min) = time_runs(runs, 1, || {
            let rev: u64 = serde_json::from_str::<serde_json::Value>(
                &engine.view_state_json().expect("view state"),
            )
            .expect("parse view state")["revision"]
                .as_u64()
                .expect("revision field");
            let tx = Transaction::new(
                rev,
                "perf move",
                vec![EditorCommand::MoveNodes {
                    node_ids: vec![first_id],
                    dx: 1.0,
                    dy: 0.0,
                }],
            );
            engine
                .apply_transaction_json(&serde_json::to_string(&tx).expect("serialize tx"))
                .expect("apply move");
            engine.undo().expect("undo move");
        });
        println!(
            "| {size} | edit_move_and_undo | {median:.2} | {min:.2} | single-node move + undo |"
        );

        let (median, min) = time_runs(runs, 1, || {
            let json = engine.export_document_json().expect("export document");
            std::hint::black_box(json.len());
        });
        println!(
            "| {size} | export_document_json | {median:.2} | {min:.2} | full document serialization |"
        );

        let (median, min) = time_runs(runs, 1, || {
            let package = VektaPackage::from_document(
                document.clone(),
                "0.0.0-perf",
                1_000,
                1_000,
                BTreeMap::new(),
            );
            let mut cursor = Cursor::new(Vec::new());
            write_vekta_archive(&mut cursor, &package).expect("write archive");
            cursor.set_position(0);
            let restored = read_vekta_archive(cursor).expect("read archive");
            assert_eq!(restored.document.nodes.len(), document.nodes.len());
        });
        println!(
            "| {size} | archive_roundtrip | {median:.2} | {min:.2} | write + parse + validate `.vekta` |"
        );
    }
}
