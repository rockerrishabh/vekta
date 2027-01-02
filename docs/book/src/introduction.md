# Welcome to Vekta

**Vekta** is an open-source, fully offline, pure-Rust design tool targeting full Figma Design parity — with a BYOK AI design agent and local desktop MCP server.

- **Platforms**: Windows & Web (WASM) first; Linux & macOS later
- **License**: Dual `MIT OR Apache-2.0`
- **Status**: Phase 0 spikes complete (`spike/phase-0-results`); Phase 1 (`v0.1.0`) starting
- **Live URLs**: `vekta.rockerrishabh.me/` (landing) · `/app/` (editor) · `/docs/` (this book)

## Locked Phase 0 Stack

- **UI Shell**: `egui` / `eframe 0.38.1` + `egui-wgpu` (isolated strictly inside `vekta-ui`)
- **Primary Renderer**: `vello 0.12.1` + custom WGSL passes (`ProgressiveBlur`, `GlassRefraction`, `NoiseTexture`) on `wgpu 30`
- **Fallback Renderer**: `vello_cpu 0.5.0`
- **Text Shaping**: `parley 0.14.0` (`fontique` + `harfrust` + `skrifa`)

See [System Architecture](./architecture.md) and [Phase 0 Spike Results](./spike-results.md) for details.
