# Phase 0 Spike Results Summary

> **Archived Spike Tag**: `spike/phase-0-results` (branch `spike/phase-0`) · **Date**: 2027-01-02 · **Machine**: Windows 11, `NVIDIA GeForce GTX 1650 Ti` (Vulkan), `rustc 1.101.0`, `trunk 0.22.3` (`wasm-opt -Oz`)
>
> All prototype crates remain archived at tag `spike/phase-0-results` to keep `main` free of losing spike dependencies. Resulting locked decisions live in [ADR-0002](./adr/0002-ui-shell-framework.md) and [ADR-0003](./adr/0003-rendering-backend.md).

---

## 1. Track A — CPU Fallback Baseline (`tiny-skia 0.12.0` vs `vello_cpu 0.5.0`)

Single-threaded, `1920x1080`, release profile, 5 iterations (geometry/solid baseline):

| Scene | Nodes | `tiny-skia` avg (FPS) | `vello_cpu` avg (FPS) | Speedup |
| :--- | ---: | ---: | ---: | :---: |
| `S1_ui_dense` | 10,000 | 172.98 ms (5.8) | **71.45 ms (14.0)** | **2.4×** |
| `S2_ui_stress` | 50,000 | 425.99 ms (2.3) | **191.44 ms (5.2)** | **2.2×** |
| `S3_vector_complex` | 400 | 65.37 ms (15.3) | **18.18 ms (55.0)** | **3.6×** |
| `S4_effects_parity` | 21 | 9.51 ms (105.1) | **2.14 ms (468.1)** | **4.4×** |
| `S5_typography_color` | 30 | 2.41 ms (414.4) | **1.57 ms (637.9)** | **1.5×** |

**Outcome**: **`vello_cpu 0.5.0`** chosen as CPU/non-WebGPU fallback (2.2×–3.6× faster than `tiny-skia` on `S1`–`S3`, shares Linebender font/geometry crates with `vello` and `parley`). Note: upstream `vello_cpu 0.5.0` flags complex filter graphs as unsupported.

---

## 2. Track A — Headless GPU Benchmarks (`wgpu 30.0.2`, Vulkan, `1920x1080`)

1 warmup frame (excluded) + 15 measured retained-scene replay frames synced with `device.poll(Wait)`. One-time CPU encode/tessellation reported separately.

| Scene | Nodes | `wgpu-lyon` p50 (FPS) · tess | `vello_gpu 0.5.0` p50 (FPS) · enc | `wgpu-vello 0.12.1` p50 (FPS) · enc |
| :--- | ---: | ---: | ---: | ---: |
| `S1_ui_dense` | 10,000 | **0.52 ms** (1,422) · 98.7 ms | 3.60 ms (266) · 103.2 ms | 5.64 ms (168) · **28.5 ms** |
| `S2_ui_stress` | 50,000 | **0.96 ms** (1,033) · 315.0 ms | 9.50 ms (101) · 283.8 ms | 9.49 ms (106) · **83.3 ms** |
| `S3_vector_complex` | 400 | **0.45 ms** (1,963) · 19.0 ms | 4.79 ms (203) · 29.9 ms | 4.77 ms (204) · **0.9 ms** |
| `S4_effects_parity` | 21 | **0.62 ms** (1,046) · 0.3 ms *(3 WGSL fx)* | 1.74 ms (540) · 0.8 ms | 3.94 ms (255) · 0.1 ms |
| `S5_typography_color` | 30 | **0.24 ms** (3,400) · 0.2 ms | 1.45 ms (665) · 0.4 ms | 4.47 ms (225) · 0.1 ms |

- **Real WGSL `S4` effects proven** (`ProgressiveBlur`, `GlassRefraction`, `NoiseTexture`) running in **0.62 ms** total on `wgpu-lyon` — visually verified via PNG output.
- **`wgpu-vello` (`vello 0.12.1`)** delivered razor-sharp analytic AA and **3.5×–33× faster full re-encode** (**0.9 ms** on 400 intricate Béziers!).
- **`vello_gpu 0.5.0`** offers a built-in `webgl` GLSL feature, but has the slowest re-encode and lacks mask layers/complex filter graphs upstream in `v0.5.0`.
- **Skia (`skia-safe 0.159.0` + CanvasKit/WASM)**: deferred — heavy prebuilt C++ binary + ICU + separate Web CanvasKit backend drift.
- **`wgpu 30` bonus**: built-in `SurfaceConfiguration::color_space` (`SurfaceColorSpace`) provides a clean future path for Display P3 swapchains ([ADR-0009](./adr/0009-color-fonts-a11y-and-ux.md)).

### Interactive `winit` + `trunk` WASM Bundle Sizes

| Interactive Finalist | WebGPU | WebGL2 | Anti-Aliasing | Raw `.wasm` | **Gzipped `.wasm`** |
| :--- | :---: | :---: | :--- | ---: | ---: |
| **`spike-interactive-vello`** | Yes | No (compute req.) | Analytic (area) | **1.44 MB** | **0.51 MB** |
| **`spike-interactive-lyon`** | Yes | Yes (`wgpu/webgl`) | 4× MSAA (auto 1×) | **2.95 MB** | **1.12 MB** |

**Outcome**: Hybrid **`vello 0.12.1`** primary (Windows/WebGPU) + custom WGSL passes (`ProgressiveBlur`, `GlassRefraction`, `NoiseTexture`) + **`vello_cpu 0.5.0`** fallback (WebGL2/CPU GPUs), aligned on **`wgpu 30`**.

---

## 3. Track A — Text Shaping Spike (`parley 0.14.0` vs `cosmic-text 0.19.0`)

Windows 11 release, 200 iterations, both passed `cargo check --target wasm32-unknown-unknown`.

| Benchmark | Engine | Cold Init | avg | **p50** | p95 | Speedup (p50) | Glyphs / Lines |
| :--- | :--- | ---: | ---: | ---: | ---: | :---: | :---: |
| **`S5_typography_color`** | **`parley 0.14.0`** | **2.86 ms** | **0.173 ms** | **0.074 ms** | **0.122 ms** | **7.0×** | 231 / 6 |
| `S5_typography_color` | `cosmic-text 0.19.0` | 1,403.08 ms | 1.316 ms | 0.521 ms | 0.948 ms | 1.0× | 231 / 6 |
| **`dense-wrap`** (480px) | **`parley 0.14.0`** | **0.62 ms** | **0.179 ms** | **0.132 ms** | **0.206 ms** | **7.5×** | 464 / 8 |
| `dense-wrap` (480px) | `cosmic-text 0.19.0` | 73.57 ms | 1.561 ms | 0.986 ms | 1.749 ms | 1.0× | 457 / 9 |

**Outcome**: **`parley 0.14.0`** (`fontique` + `harfrust 0.16.2` + `skrifa 0.50.0`) — 7.0×–7.5× faster p50, ~500× faster cold init, and **zero duplicate font crates** with Vello (`peniko 0.6.1`, `font-types 0.12.7`, `read-fonts 0.47.0`, `skrifa 0.50.0`).

---

## 4. Track B — UI Shell Spike (`eframe 0.38.1` vs `iced 0.14.0` + Viability Gate)

| UI Shell | `wgpu` Alignment | Windows + WASM | `AccessKit` / A11y | 2k-Row Virtual List | Raw `.wasm` | **Gzipped `.wasm`** | Verdict |
| :--- | :---: | :---: | :---: | :---: | ---: | ---: | :--- |
| **`egui` (`eframe 0.38.1`)** | **`wgpu 30`** (exact match) | Both ✅ | **`accesskit 0.25.2` + `web_screen_reader`** | Built-in `show_rows` | **6.54 MB** | **2.60 MB** | **Accepted (Phase 1+)** |
| `iced 0.14.0` | `wgpu 27.0.1` (3 majors behind) | Both ✅ | Not default | Manual windowing | **2.92 MB** | **1.13 MB** | Defer |
| `dioxus 0.8.0-alpha.4` | DOM / WebView2 | Web + WebView2 | Native DOM | DOM | — | — | Out (breaks `ADR-0001`) |
| `floem 0.3.0` | Separate stack | Experimental WASM | `accesskit_xplat` | Built-in | — | — | Defer |
| `gpui 0.3.0` | Internal renderer | Separate web crate | Growing hooks | Built-in | — | — | Watch |
| Custom retained `winit` | **`wgpu 30`** | Both ✅ | Build from scratch | Build from scratch | ~1.44–2.95 MB | ~0.51–1.12 MB | Revisit only if `egui` fails Phase 1 gates |

**Outcome**: **`egui` / `eframe 0.38.1` + `egui-wgpu`** accepted with strict architectural guardrails (see [ADR-0002](./adr/0002-ui-shell-framework.md)).
