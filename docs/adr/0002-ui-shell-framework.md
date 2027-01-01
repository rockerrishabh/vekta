# ADR-0002: UI Shell / Editor Chrome Framework

- **Status**: Proposed (Spike Pending)
- **Date**: 2027-01-01

## Context
We want a pure-Rust UI shell for Windows and Web/WASM with zero JS bridge overhead, smooth canvas embedding, virtualized 2k+ layer trees, Figma-like density, Dark/Light/High-Contrast themes, Fluent i18n keys, and `AccessKit` accessibility.

## Candidates (Phase 0 Track B Spike)
1. `egui` (+ custom `wgpu` canvas viewport)
2. Declarative pure-Rust GUI (`iced`, `dioxus`, `floem`, or `gpui` — shortlist active WASM-capable options)
3. Custom retained-mode GPU UI on `winit` atop Vekta's winning `RenderBackend`

## Decision
**Deferred to Phase 0 Track B** — evaluate all candidates against the identical mock editor shell and weighted rubric in [SPIKE_PLAN.md](../SPIKE_PLAN.md). Keep editor chrome isolated behind `vekta-ui` boundaries.

## Consequences
- Positive: Avoids committing to an immature or poorly-performing WASM/AccessKit stack before measuring.
- Negative: Adds ~1–2 weeks to Phase 0 before Phase 1 UI work starts.
