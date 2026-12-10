# Performance baselines (M02.5 gate 8)

Reproducible micro-baselines for the document engine and CPU renderer,
measured with `crates/vekta-wasm/examples/perf_baseline.rs`. Scenes are
deterministic: a single page with a fixed grid of rectangles (no randomness,
no file I/O except the in-memory archive roundtrip). Each operation is run
once as a warmup and then five times; the table reports median and minimum
wall-clock milliseconds.

Reproduce from the repository root:

```powershell
cargo run --release -p vekta-wasm --example perf_baseline
# Optional: $env:VEKTA_PERF_RUNS=5; $env:VEKTA_PERF_SIZES="100,1000,10000"
# Optional: $env:VEKTA_PERF_COMMIT="<label recorded in the header>"
```

These numbers are a regression-detection baseline on one machine, not a
cross-machine performance claim or an interactive-latency SLO. GPU frame
times, cold start, and memory use are not covered here.

## Recorded run

- Commit: `0fa3c34 + feat/m025-qualification working tree (pre-version-bump)`
  (the alpha.5 version bump that follows touches no engine code)
- Date: 2026-12-10
- Environment: Windows 11 Pro x86_64, AMD Ryzen 5 4600H (6 cores / 12 threads)
- Toolchain: rustc 1.100.1, release profile
- Viewport: 1920x1080 @1.0 DPR

| Rectangles | Operation            | Median ms | Min ms | Notes                             |
| ---------: | -------------------- | --------: | -----: | --------------------------------- |
|        100 | engine_load_document |      0.46 |   0.44 | 100 rects, validation included    |
|        100 | render_cpu_frame     |      7.48 |   6.99 | 1920x1080 RGBA snapshot           |
|        100 | edit_move_and_undo   |      1.25 |   0.95 | single-node move + undo           |
|        100 | export_document_json |      0.10 |   0.08 | full document serialization       |
|        100 | archive_roundtrip    |      2.08 |   1.79 | write + parse + validate `.vekta` |
|       1000 | engine_load_document |      3.69 |   3.61 | 1000 rects, validation included   |
|       1000 | render_cpu_frame     |      7.71 |   7.01 | 1920x1080 RGBA snapshot           |
|       1000 | edit_move_and_undo   |     12.88 |  11.63 | single-node move + undo           |
|       1000 | export_document_json |      1.74 |   1.25 | full document serialization       |
|       1000 | archive_roundtrip    |     18.73 |  18.41 | write + parse + validate `.vekta` |
|      10000 | engine_load_document |     42.93 |  42.01 | 10000 rects, validation included  |
|      10000 | render_cpu_frame     |     13.81 |  12.50 | 1920x1080 RGBA snapshot           |
|      10000 | edit_move_and_undo   |    100.51 |  93.76 | single-node move + undo           |
|      10000 | export_document_json |      8.48 |   8.09 | full document serialization       |
|      10000 | archive_roundtrip    |    132.51 | 126.38 | write + parse + validate `.vekta` |

## Observations

- CPU rendering stays in a narrow band (7.5–13.8 ms) as scene size grows;
  the 1920x1080 rasterization dominates over scene traversal.
- Edit + undo and archive roundtrip scale roughly linearly with node count.
  That is expected for this milestone: every transaction and archive load
  runs the full document validator (see `scene-recovery-validation.md`).
  At 10,000 nodes a single-node edit plus undo costs ~100 ms on the
  reference machine. No latency target is set by M02.5; future milestones
  should re-run this harness and compare against this baseline before
  trading validation strictness for speed.
- Run-to-run variance of ~10–30% was observed on this machine under load;
  compare medians from repeated runs, not single samples.
