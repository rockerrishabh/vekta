# ADR-0003: Rendering Backend & Text Shaping Engine

- **Status**: Proposed (Spike Pending)
- **Date**: 2027-01-01

## Context
Vekta requires crisp 2D vector networks, full Figma effects parity (drop/inner shadows, layer/background blur, progressive blur, glass/refraction, noise/texture, alpha/luminance/vector masks, blend modes), linear-light Display P3 color, variable fonts, OpenType features, and text on path — at **60 FPS (10k+ nodes)** on Windows and Web, with WebGL2/CPU fallback.

## Candidates (Phase 0 Track A Spike)
- **GPU/Vector Backends**: `wgpu` + `vello`, `wgpu` + `lyon`/custom SDF & tessellation shaders, Skia (`skia-safe` + CanvasKit/WASM), and software fallback (`tiny-skia` / `vello_cpu`).
- **Text Shaping**: `parley` + `skrifa`/`harfrust` vs. `cosmic-text`.

## Decision
**Deferred to Phase 0 Track A** — benchmark every candidate against scenes `S1`–`S5` per [SPIKE_PLAN.md](../SPIKE_PLAN.md). Isolate rendering behind `vekta-render`'s `RenderBackend` trait (which must also support headless `render_region_to_png` for exports and AI vision snapshots).

## Consequences
- Positive: Evidence-based choice balancing 60 FPS throughput, effects parity, WebGPU/WebGL2 reach, and WASM bundle size.
- Negative: Phase 0 requires building a shared scene fixture harness first.
