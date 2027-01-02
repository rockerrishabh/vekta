# Phase 0 Spike Results

Full benchmark tables, WASM gzipped bundle sizes, and rationale are recorded in [`docs/SPIKE_RESULTS.md`](https://github.com/rockerrishabh/vekta/blob/main/docs/SPIKE_RESULTS.md) and archived at Git tag **`spike/phase-0-results`**.

- **UI Shell Winner**: `egui` / `eframe 0.38.1` (**2.60 MB gzipped**, exact `wgpu 30` match, `AccessKit 0.25.2`)
- **Renderer Winner**: Hybrid `vello 0.12.1` (**0.51 MB gzipped**, 0.9 ms complex Bézier encode) + custom WGSL modern effects + `vello_cpu 0.5.0` fallback
- **Text Winner**: `parley 0.14.0` (**7.0x–7.5x faster p50**, ~500x faster init, zero duplicate font crates with Vello)
