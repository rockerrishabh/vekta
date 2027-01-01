# Phase 0 Spike & Benchmark Plan

Before locking Vekta's **UI shell framework** and **rendering backend**, Phase 0 runs time-boxed, isolated prototypes against identical test scenes and scoring rubrics. Outcomes are recorded as updated ADRs (`ADR-0002` and `ADR-0003`) before Phase 1 production coding begins.

> [!IMPORTANT]
> Reminder: Every candidate dependency added to spike crates MUST be installed via `cargo add` / `cargo install` (see [TOOLCHAIN.md](./TOOLCHAIN.md)).

---

## 1. Track A — Rendering Backend Spike

### 1.1 Candidates to Evaluate
1. **`wgpu` + `vello`** — GPU compute-shader 2D vector renderer (WGSL/WebGPU first). Pair with `vello_cpu` / `tiny-skia` software fallback evaluation.
2. **`wgpu` + `lyon` / custom SDF & tessellation shaders** — Lower GPU feature requirement (runs cleanly on WebGL2 and WebGPU without compute shaders).
3. **Skia (`skia-safe` on Windows + CanvasKit/WASM on Web)** — Battle-tested graphics parity & effects; evaluate build friction, bundle size, and dual-backend drift.
4. **Software / CPU fallback (`tiny-skia` / `vello_cpu`)** — Benchmarked both as a fallback target for WebGL2/old GPUs and as a reference rasterizer for visual diffing and headless PNG export.

### 1.2 Standard Test Scenes
Each candidate must render the **same 5 deterministic scenes** (serialized fixture JSON/RON):

| Scene | Contents | Tests |
| :--- | :--- | :--- |
| `S1_ui_dense` | 10,000 rounded rects, strokes, icons, text labels in nested clipped frames | Raw throughput, pan/zoom fluidity, draw-call batching |
| `S2_ui_stress` | 50,000 mixed shapes across 200 artboards | Culling, memory footprint, frame pacing |
| `S3_vector_complex` | Intricate multi-segment vector networks, self-intersections, uneven/variable strokes, boolean ops | Path fidelity, AA quality, dynamic tessellation/re-raster cost |
| `S4_effects_parity` | Drop shadows, inner shadows, layer blur, background blur, **progressive blur**, **glass/refraction**, **noise & texture**, alpha/luminance masks, all blend modes, linear/radial/angular/diamond gradients | Full Figma visual parity, shader complexity |
| `S5_typography_color` | Variable fonts, OpenType ligatures, RTL/BiDi/CJK, text on path, Display P3 vs. sRGB gradients & OKLCH ramps | Text crispness at 50%–1600% zoom, color accuracy |

### 1.3 Metrics & Pass/Fail Rubric

Target priority: **All-around 60 FPS (10k+ nodes, pan/zoom) + WebGL2/CPU fallback + full Figma effects parity.**

| Criterion | Weight | Pass Threshold | Measurement Method |
| :--- | :--- | :--- | :--- |
| **Interactive FPS (`S1_ui_dense`)** | 25% | >= 60 FPS (p95 frame time <= 16.6 ms) during continuous pan/zoom & drag | Windows native (GPU) + Chrome WebGPU + Chrome WebGL2 |
| **Effects Parity (`S4_effects_parity`)** | 25% | All required effects achievable cleanly with crisp quality (incl. progressive blur, glass, noise, masks, blends) | Visual diff against reference mockups + implementation LOC |
| **Web Compatibility & Fallback** | 15% | Runs smoothly on WebGPU **and** has a viable WebGL2 or CPU fallback (no blank canvas) | Test matrix: Edge/Chrome (Win), Firefox (Win), Safari (later) |
| **WASM Bundle & Startup Cost** | 10% | Gzipped editor WASM target <= 15 MB (stretch <= 10 MB); cold start <= 3 s on broadband | Release `wasm32-unknown-unknown` build + `wasm-opt` |
| **Text & Color Fidelity (`S5`)** | 10% | Crisp subpixel/AA text across zoom levels; linear-light compositing & Display P3 path viable | Visual inspection + color ramp check |
| **Stress Scaling (`S2`, `S3`)** | 5% | Graceful degradation (no crash/GPU hang/OOM) at 50k nodes and rapid vector editing | Stress harness |
| **Build DX & Maintenance Burden** | 10% | Pure-Rust build on Windows + WASM without flaky C/C++ toolchains; active upstream maintenance | Clean-machine build time & CI complexity |

### 1.4 Decision Outputs
- Pick **1 primary GPU backend** + **1 fallback backend** (or single hybrid backend).
- Pick **1 text-shaping stack** (`parley` + `skrifa`/`harfrust` vs. `cosmic-text`).
- Record benchmark numbers, screenshots, bundle sizes, and rationale in `docs/adr/0003-rendering-backend.md` (flipping status from `Proposed (Spike Pending)` to `Accepted`).

---

## 2. Track B — UI Shell / Editor Chrome Spike

### 2.1 Candidates to Evaluate
1. **`egui` (+ custom `wgpu` canvas viewport)** — Immediate mode, mature docking/panels/trees, built-in AccessKit, strong WASM support.
2. **Declarative pure-Rust GUI (`iced`, `dioxus`, `floem`, or `gpui` — shortlist top 2 active WASM-capable options at spike start)** — Evaluate Windows + Web parity and canvas surface embedding.
3. **Custom retained-mode GPU UI on `winit`** — Built directly atop Vekta's winning `RenderBackend`; maximum Figma-exact control & animation, highest upfront widget cost.

> [!TIP]
> Check Web/WASM + `AccessKit` support on day 1 of Track B so candidates that cannot run cleanly on both Windows and Web are eliminated early.

### 2.2 Prototype Scope (Identical Mock Editor Shell)
Each candidate builds the same minimal, interactive shell around a placeholder canvas region:
- Top toolbar (tool buttons, zoom readout, Dark/Light theme toggle, Undo/Redo)
- Left sidebar (collapsible **Layers tree** with 2,000 nested rows, drag-reorder stub, visibility/lock toggles)
- Right inspector (collapsible sections: X/Y/W/H numeric scrubbers, Fill color picker stub, Stroke, Effects, Auto Layout toggle)
- Floating **Command Palette** (`Ctrl+/` / `Cmd+/`) with fuzzy search over 200 commands
- Integrated **canvas embedding surface** demonstrating zero-flicker resize & synchronized DPR scaling

### 2.3 Metrics & Pass/Fail Rubric

| Criterion | Weight | Pass Threshold | Measurement Method |
| :--- | :--- | :--- | :--- |
| **Windows + Web Parity** | 20% | Identical layout, input events, IME, clipboard, and crisp High-DPI scaling on both targets | Manual test matrix |
| **Canvas Embedding & Input Latency** | 20% | Zero lag/tearing between UI chrome and canvas pan/zoom/resize; clean pointer capture | Frame pacing + resize stress test |
| **Virtualized Lists (2k+ layers)** | 15% | 60 FPS scrolling & instant expand/collapse/filter | Interactive profiler |
| **Accessibility (`AccessKit`) & Keyboard Nav** | 15% | Screen reader reads toolbar/layers/inspector; Tab/Shift+Tab/Arrow navigation works; high-contrast theme | Windows Narrator + keyboard-only walkthrough |
| **Styling, Theming & Polish** | 10% | Clean Figma-like density, Dark & Light themes, micro-interactions, custom scrubbable inputs | Designer UX review |
| **i18n Readiness (Fluent)** | 5% | All UI strings load cleanly from key lookup table | Stub second locale test |
| **Build Time, Bundle Size & Velocity** | 15% | Fast incremental rebuilds, reasonable WASM size, low boilerplate per new inspector panel | Time-to-build & LOC comparison |

### 2.4 Decision Outputs
- Pick **1 UI shell** (or confirm a pragmatic phased path, e.g., fast-shipping shell behind `vekta-ui` trait with targeted custom canvas widgets).
- Document scores, trade-offs, and prototype repo/branch references in `docs/adr/0002-ui-shell-framework.md`.

---

## 3. Execution Order & Exit Gate

1. **Week 1**: Build shared fixture scenes (`S1`–`S5`) + automated timing/bundle measurement harness.
2. **Weeks 2–3**: Run **Track A (Renderer Spike)** in parallel branches/workspace crates; collect FPS, WebGPU/WebGL2, effects screenshots, WASM sizes.
3. **Week 4**: Run **Track B (UI Shell Spike)** embedding the provisional Track A winner (or stub `wgpu` surface).
4. **Exit Gate**: Review results, accept `ADR-0002` and `ADR-0003`, archive/delete losing spike code into a Git tag (`spike/phase-0-results`), and start Phase 1 with a clean workspace.
