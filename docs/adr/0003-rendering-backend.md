# ADR-0003: Rendering Backend & Text Shaping Engine

- **Status**: Accepted
- **Date**: 2027-01-02 (Proposed 2027-01-01; accepted after Phase 0 Track A spikes)

## Context
Vekta requires crisp 2D vector networks, full Figma effects parity (drop/inner shadows, layer/background blur, progressive blur, glass/refraction, noise/texture, alpha/luminance/vector masks, blend modes), linear-light Display P3 color, variable fonts, OpenType features, and text on path — targeting **60 FPS (10k+ nodes)** on Windows and Web with a non-WebGPU fallback.

In Phase 0 Track A ([SPIKE_RESULTS.md](../SPIKE_RESULTS.md)):
- **`vello 0.12.1`** (compute-centric, `wgpu 30`): **0.9 ms** encode on 400 intricate cubic Béziers (**3.5×–33× faster** dynamic re-encode than `lyon` and `vello_gpu`), razor-sharp analytic AA, **1.44 MB raw / 0.51 MB gzipped** WASM (`wasm-opt -Oz`). Requires compute shaders (no WebGL2).
- **`wgpu-lyon`** proved WebGL2-safe WGSL passes for **`ProgressiveBlur`**, **`GlassRefraction`**, and **`NoiseTexture`** at **0.62 ms total** on `S4_effects_parity`, showing custom WGSL post-process passes cleanly close the modern Figma effects gap.
- **`vello_cpu 0.5.0`** ran **2.2×–3.6× faster** than `tiny-skia 0.12.0` single-threaded across `S1`–`S3` while sharing the Linebender geometry/font stack.
- **`vello_gpu 0.5.0`** had the slowest re-encode (`29.9 ms` on `S3`) and lacks mask layers/complex filter graphs upstream.
- **`skia-safe 0.159.0`** pulls heavy prebuilt C++ Skia + ICU binaries and requires a separate Web CanvasKit runtime (dual-backend drift).
- **`parley 0.14.0`** (`fontique` + `harfrust 0.16.2` + `skrifa 0.50.0`) beat `cosmic-text 0.19.0` by **7.0×–7.5× p50 layout** and **~500× faster cold init**, with **zero duplicate font crates** alongside Vello.

## Decision
1. **Primary GPU Renderer**: **`vello 0.12.1`** on **`wgpu 30`** (Windows native Vulkan/DX12 + browser WebGPU), behind `vekta-render`'s `RenderBackend` trait (which includes headless `render_region_to_png` for export and AI vision snapshots).
2. **Modern Figma Effects Layer**: Implement custom WGSL post-process/compositing passes owned by `vekta-render` for **`ProgressiveBlur`**, **`GlassRefraction`**, and **`NoiseTexture`** (and any additional effects beyond Vello's built-in pipeline).
3. **Fallback Backend**: **`vello_cpu 0.5.0`** for WebGL2-only browsers and non-compute GPUs (keeping `RenderBackend` open to adding a GPU WebGL2 backend later if needed).
4. **Text Shaping Engine**: **`parley 0.14.0`** (`fontique` + `harfrust 0.16.2` + `skrifa 0.50.0`, with optional `complex-scripts` feature for CJK/Thai/Khmer/Lao/Myanmar line breaks).
5. **Color-Space Path**: Track `wgpu 30`'s native `SurfaceConfiguration::color_space` (`SurfaceColorSpace`) for Display P3 / wide-gamut swapchain support ([ADR-0009](./0009-color-fonts-a11y-and-ux.md)).

## Consequences
- Positive: Unified pure-Rust Linebender stack (`vello` + `vello_cpu` + `parley` + `kurbo` + `peniko` + `skrifa` + `fontique` + `harfrust`), minimal WASM size, zero C++ Skia build friction, razor-sharp analytic AA, and proven custom WGSL modern effects.
- Negative: WebGL2-only browsers fall back to CPU rasterization initially (`vello_cpu`); custom WGSL passes must be maintained for `ProgressiveBlur`, `GlassRefraction`, and `NoiseTexture`.
