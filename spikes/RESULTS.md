# Phase 0 Spike Results (Rolling Log)

> Branch: `spike/phase-0` · Ref: [docs/SPIKE_PLAN.md](../docs/SPIKE_PLAN.md)

## Track A — CPU Baseline (`tiny-skia` v0.12.0 vs `vello_cpu` v0.5.0)

- **Machine**: Windows 11, release profile, single-threaded, `1920x1080`, 5 iterations.
- **Note**: Geometry & solid baseline only (`tiny-skia` also applied linear/radial gradients and blend modes on `S4`). Effects (`DropShadow`, `InnerShadow`, `LayerBlur`, `ProgressiveBlur`, `GlassRefraction`, `NoiseTexture`), angular/diamond gradients, and text shaping are not yet wired into the CPU baseline.

| Scene | Nodes | `tiny-skia` avg | `tiny-skia` p95 | `tiny-skia` FPS | `vello_cpu` avg | `vello_cpu` p95 | `vello_cpu` FPS | Speedup |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `S1_ui_dense` | 10,000 | 172.98 ms | 223.69 ms | 5.8 | 71.45 ms | 81.97 ms | 14.0 | 2.4x |
| `S2_ui_stress` | 50,000 | 425.99 ms | 486.09 ms | 2.3 | 191.44 ms | 227.56 ms | 5.2 | 2.2x |
| `S3_vector_complex` | 400 | 65.37 ms | 70.69 ms | 15.3 | 18.18 ms | 20.38 ms | 55.0 | 3.6x |
| `S4_effects_parity` | 21 | 9.51 ms | 10.70 ms | 105.1 | 2.14 ms | 2.54 ms | 468.1 | 4.4x |
| `S5_typography_color` | 30 | 2.41 ms | 3.66 ms | 414.4 | 1.57 ms | 2.02 ms | 637.9 | 1.5x |

**Provisional CPU Fallback**: **`vello_cpu`** (2.2x–3.6x faster than `tiny-skia` on `S1`–`S3`). Keep `tiny-skia` as reference diff rasterizer in `spike-cpu`.

---

## Track A — Headless GPU Benchmarks (`wgpu 30.0.2`, NVIDIA GeForce GTX 1650 Ti, Vulkan)

- **Setup**: Windows 11, release profile, `1920x1080`, 1 warmup frame (excluded) + 15 measured retained-scene replay frames synced with `device.poll(Wait)`.
- **One-time CPU encode / tessellation** reported separately to measure dynamic edit cost alongside steady-state pan/zoom replay.
- **Note**: `wgpu-lyon` ran **without MSAA** (showing visible non-AA edges vs crisp analytic AA on `vello` / `vello_gpu`) and executed **3 real WGSL post-process passes** on `S4` (`ProgressiveBlur`, `GlassRefraction`, `NoiseTexture`).

| Scene | Nodes | `wgpu-lyon` p50 (FPS) · tess | `vello_gpu` p50 (FPS) · encode | `wgpu-vello` p50 (FPS) · encode |
| :--- | ---: | ---: | ---: | ---: |
| `S1_ui_dense` | 10,000 | **0.52 ms** (1,422) · 98.7 ms | 3.60 ms (266) · 103.2 ms | 5.64 ms (168) · **28.5 ms** |
| `S2_ui_stress` | 50,000 | **0.96 ms** (1,033) · 315.0 ms | 9.50 ms (101) · 283.8 ms | 9.49 ms (106) · **83.3 ms** |
| `S3_vector_complex` | 400 | **0.45 ms** (1,963) · 19.0 ms | 4.79 ms (203) · 29.9 ms | 4.77 ms (204) · **0.9 ms** |
| `S4_effects_parity` | 21 | **0.62 ms** (1,046) · 0.3 ms (3 WGSL fx) | 1.74 ms (540) · 0.8 ms | 3.94 ms (255) · 0.1 ms |
| `S5_typography_color` | 30 | **0.24 ms** (3,400) · 0.2 ms | 1.45 ms (665) · 0.4 ms | 4.47 ms (225) · 0.1 ms |

### Real Trade-offs Uncovered
1. **`wgpu-lyon` + custom WGSL (`effects.wgsl`)**
   - **Pros**: **7x–10x faster retained replay** (well under 1 ms even at 50k nodes), **WebGL2-safe** (zero compute shaders), proven working `ProgressiveBlur` / `GlassRefraction` / `NoiseTexture` WGSL passes at **0.62 ms total**.
   - **Cons**: No built-in analytic AA (needs MSAA 4x/8x or SDF/analytic coverage), clipping/masks, gradients, blend modes, or glyphs — more renderer code to build & maintain.
2. **`wgpu-vello` (`vello 0.12.1`, compute-centric)**
   - **Pros**: **3.5x–33x faster full-scene re-encode** (`0.9 ms` on `S3` complex Béziers vs `19.0 ms` lyon / `29.9 ms` `vello_gpu`), razor-sharp analytic AA & vector fidelity out of the box, native gradients/clips/blends.
   - **Cons**: **Requires compute shaders (WebGPU only — no WebGL2)**; custom WGSL passes still needed for `ProgressiveBlur` / `GlassRefraction` / `NoiseTexture`.
3. **`vello_gpu` (`0.5.0`, Sparse Strips)**
   - **Pros**: **Built-in `webgl` GLSL feature** for WebGL2, shares architecture & code with `vello_cpu` fallback, includes `blurred_rounded_rect`, `gradient_sweep`, `text`, and `full_image_support`.
   - **Cons**: Slowest dynamic re-encode (`29.9 ms` on `S3`, `103.2 ms` on `S1`), and upstream explicitly marks **mask layers & complex filter graphs** unsupported (will panic) in `v0.5.0`.
4. **Shared `wgpu` version finding**: Both `vello 0.12.1` and `vello_gpu 0.5.0` currently depend on **`wgpu 30.0.x`** (one major behind `wgpu 31.0.1`). Aligning the workspace on `wgpu 30` eliminates duplicate GPU stacks.

---

## Track A — Skia Viability Check (`skia-safe 0.159.0` + CanvasKit/WASM)

- Default features: `[binary-cache, embed-icudtl, pdf, jpeg]` — downloads large prebuilt C++ Skia binary + embedded ICU table.
- Web requires a separate JS/CanvasKit WASM runtime (**dual-backend drift**, extra JS interop, larger bundle).
- **Verdict**: **Defer / Skip** unless pure-Rust `wgpu` finalists hit a hard blocker in Step 2 (interactive WebGPU/WebGL2) or text/effects parity.

---

## Track A — Step 2: Interactive `winit` + `trunk` WebGPU/WebGL2 & WASM Sizes

- **Crates**: `spikes/spike-interactive-lyon` (`wgpu 30` + `webgl` feature + `lyon 1.0.19` + **4× MSAA** fallback to 1× + live camera + `ProgressiveBlur`/`GlassRefraction`/`NoiseTexture`) and `spikes/spike-interactive-vello` (`wgpu 30` + `vello 0.12.1` compute + blit shader).
- **Controls** (identical on Windows & Web): Drag to pan, wheel to zoom toward cursor, `1`=`S1_ui_dense`, `2`=`S3_vector_complex`, `3`=`S4_effects_parity`, `R`=reset camera.
- **Build tool**: `trunk 0.22.3 --release` with `wasm-opt -Oz` (and matching `wasm-bindgen 0.2.132`).

| Interactive Finalist | WebGPU | WebGL2 Fallback | Anti-Aliasing | Raw `.wasm` | **Gzipped `.wasm`** | vs. 10 MB Stretch |
| :--- | :---: | :---: | :--- | ---: | ---: | :---: |
| **`spike-interactive-vello`** | Yes | **No** (compute req.) | Analytic (area) | **1.44 MB** | **0.51 MB** | **~20x under** |
| **`spike-interactive-lyon`** | Yes | **Yes** (`wgpu/webgl`) | 4× MSAA (auto 1×) | **2.95 MB** | **1.12 MB** | **~9x under** |

### Step 2 Takeaways
1. **Both WASM bundles crush our size budget**: even WITH `wgpu/webgl` (`naga` GLSL backend bundled for WebGL2 fallback), `lyon` is only **1.12 MB gzipped**, and `vello` compute is **0.51 MB gzipped**.
2. **`wgpu 30` native color-space bonus**: `SurfaceConfiguration::color_space` (`SurfaceColorSpace`) is now built directly into `wgpu 30`, giving Vekta a clean future path for Display P3 / wide-gamut swapchains per `ADR-0009`.
3. **Architecture recommendation emerging for Track A**:
   - **Option A (Single WebGL2-safe engine)**: `wgpu` + `lyon` / custom SDF + WGSL effects — fastest pan/zoom replay, works everywhere (WebGPU + WebGL2), requires building MSAA/SDF AA, masks, gradients, blends.
   - **Option B (Hybrid WebGPU-first + fallback)**: **`vello 0.12.1`** as primary on Windows/WebGPU (0.9 ms complex Bézier encode + crisp analytic AA + tiny 0.51 MB WASM) + custom WGSL passes for `ProgressiveBlur`/`GlassRefraction`/`NoiseTexture` + **`vello_cpu 0.5.0`** (or `vello_gpu` WebGL2) fallback when compute shaders are unavailable.

### How to Run Locally
```powershell
# Native Windows interactive apps
cargo run --release -p spike-interactive-lyon
cargo run --release -p spike-interactive-vello

# Browser (WebGPU / WebGL2) via Trunk
cd spikes/spike-interactive-lyon; trunk serve --release
cd spikes/spike-interactive-vello; trunk serve --release
```

---

## Track A — Text Stack Spike (`parley 0.14.0` vs `cosmic-text 0.19.0`)

- **Setup**: Windows 11, release profile, 200 iterations, `S5_typography_color` (6 variable-weight/ligature/numeral/RTL Arabic/CJK lines) + `dense-wrap` (480px rich multi-script wrapped paragraph).
- **WASM check**: `cargo check --target wasm32-unknown-unknown -p spike-text` **passed** (`exit 0`) for both.

| Benchmark | Engine | Cold Init | avg | **p50** | p95 | Speedup (p50) | Glyphs / Lines |
| :--- | :--- | ---: | ---: | ---: | ---: | :---: | :---: |
| **`S5_typography_color`** | **`parley 0.14.0`** | **2.86 ms** | **0.173 ms** | **0.074 ms** | **0.122 ms** | **7.0×** | 231 / 6 |
| `S5_typography_color` | `cosmic-text 0.19.0` | 1,403.08 ms | 1.316 ms | 0.521 ms | 0.948 ms | 1.0× | 231 / 6 |
| **`dense-wrap`** (480px) | **`parley 0.14.0`** | **0.62 ms** | **0.179 ms** | **0.132 ms** | **0.206 ms** | **7.5×** | 464 / 8 |
| `dense-wrap` (480px) | `cosmic-text 0.19.0` | 73.57 ms | 1.561 ms | 0.986 ms | 1.749 ms | 1.0× | 457 / 9 |

### Text Stack Takeaways
1. **Clear winner: `parley 0.14.0` (`fontique` + `harfrust 0.16.2` + `skrifa 0.50.0`)** — **7.0×–7.5× faster p50 layout**, ~**500× faster cold font context init** (DirectWrite lazy discovery vs `fontdb` eager scan), and optional `complex-scripts` feature for CJK/Thai/Khmer/Lao/Myanmar dictionary breaks.
2. **Zero duplicate font crates with Vello**: `parley 0.14.0` shares **`peniko 0.6.1`, `font-types 0.12.7`, `read-fonts 0.47.0`, and `skrifa 0.50.0`** directly with `vello 0.12.1`, `vello_cpu 0.5.0`, and `vello_gpu 0.5.0`. By contrast, `cosmic-text 0.19.0` duplicates older `skrifa 0.40.0`, `read-fonts 0.37.0`, `font-types 0.11.3`, and `harfrust 0.5.2`.
3. **Text-on-path & GPU integration**: `parley`'s `PositionedLayoutItem::GlyphRun` exposes exact positioned glyph IDs, advances, and `fontique` handles directly ready for `vello::Scene::draw_glyphs` and custom baseline-tangent sampling for Text on Path.

---

## Track B — UI Shell / Editor Chrome Spikes (`#8`–`#11`)

- **Identical Mock Shell**: Toolbar, 2,000-row Layers list + filter, Design Inspector (width/height/radius/color/Auto Layout), Dark/Light/High-Contrast themes, `Ctrl+/` Command Palette over 200 commands, Fluent-style i18n key stub, embedded canvas viewport.
- **Build tool**: `trunk 0.22.3 --release` (`wasm-opt -Oz`).

| UI Shell | `wgpu` Version | Native + WASM | `AccessKit` / A11y | 2k-Row Virtual List | Canvas Embedding | Raw `.wasm` | **Gzipped `.wasm`** | Verdict |
| :--- | :---: | :---: | :---: | :---: | :---: | ---: | ---: | :--- |
| **`egui` (`eframe 0.38.1`)** | **`wgpu 30`** (exact match!) | Both ✅ | **`accesskit 0.25.2` + `web_screen_reader`** ✅ | Built-in `show_rows` ✅ | Native `egui-wgpu` callback | **6.54 MB** | **2.60 MB** | **Winner (Phase 1+)** |
| `iced 0.14.0` | `wgpu 27.0.1` (**3 majors behind**) | Both ✅ | Not in default features | Manual windowing needed | Blocked by `wgpu` mismatch | **2.92 MB** | **1.13 MB** | Reject / Defer |
| `dioxus 0.8.0-alpha.4` | DOM / WebView2 | Web + WebView2 | Native DOM | DOM | Requires JS/DOM bridge | — | — | Out (diverges from `ADR-0001`) |
| `floem 0.3.0` | Separate stack | Experimental WASM | `accesskit_xplat` feature | Built-in | Less mature Web/Vello path | — | — | Defer |
| `gpui 0.3.0` | Internal renderer | Separate web platform crate | Partial / growing | Built-in | Hard to share `vello` directly | — | — | Watch |
| Custom retained `winit` | **`wgpu 30`** | Both ✅ | Build from scratch | Build from scratch | Zero-copy (same surface) | ~1.44–2.95 MB | ~0.51–1.12 MB | Future incremental option |

### Track B Takeaways
1. **Clear Winner: `egui` / `eframe 0.38.1` + `egui-wgpu`** behind our `vekta-ui` boundary:
   - **Exact `wgpu 30` alignment** with `vello 0.12.1` / `vello_gpu 0.5.0` / `lyon` — zero duplicate GPU stack, direct `egui-wgpu` custom canvas pass.
   - **First-class accessibility out of the box** (`accesskit 0.25.2`, `accesskit_windows`, `accesskit_winit`, `web_screen_reader`).
   - **Built-in Figma-ready widgets** (`show_rows` 2k-row virtualization, `DragValue` scrubbable inputs, `CollapsingHeader`, color picker, command palette window, Dark/Light/High-Contrast visuals).
   - **Tiny WASM footprint**: **2.60 MB gzipped** (nearly **4× under** our 10 MB stretch budget) — and drops further if optional default fonts/image codecs are trimmed.
   - **Pragmatic escape hatch**: because `vekta-ui` isolates chrome behind our own tokens/panels, custom GPU-rendered chrome widgets can be phased in later only where `egui` falls short.
2. **Why `iced 0.14.0` lost despite smaller WASM**: `wgpu 27.0.1` is 3 major versions behind Vello (`wgpu 30`), pulls duplicate older `cosmic-text 0.15`/`skrifa 0.37`/`harfrust 0.3.2`/`kurbo 0.10.4`/`windows 0.58.0`, lacks default `AccessKit`, and has no built-in virtualized `show_rows` scroll list.

### Run Track B Prototypes Locally
```powershell
cargo run --release -p spike-ui-egui
cargo run --release -p spike-ui-iced
cd spikes/spike-ui-egui; trunk serve --release
cd spikes/spike-ui-iced; trunk serve --release
```

---

## Phase 0 Summary — Ready for Exit Gate (`#13`)
- **UI Shell (`ADR-0002`)**: **`egui` / `eframe 0.38.1` + `egui-wgpu`** (behind `vekta-ui` boundary)
- **Rendering Backend (`ADR-0003`)**: **Hybrid `vello 0.12.1`** (primary on Windows/WebGPU + custom WGSL `effects.wgsl` passes for `ProgressiveBlur`/`GlassRefraction`/`NoiseTexture`) + **`vello_cpu 0.5.0`** fallback (or `vello_gpu` WebGL2 later), aligned on **`wgpu 30`**
- **Text Shaping (`ADR-0003`)**: **`parley 0.14.0`** (`fontique` + `harfrust` + `skrifa`) — zero duplicate font stack with Vello!
- **Next**: Run **Phase 0 Exit Gate (`#13`)** — flip `ADR-0002` & `ADR-0003` to `Accepted`, tag `spike/phase-0-results`, and optionally scaffold **Cloudflare Pages / `mdBook` skeleton (`#12`)** before starting **Phase 1 (`v0.1.0`)**.
