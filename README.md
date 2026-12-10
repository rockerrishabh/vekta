# Vekta

**An open-source, local-first vector design editor powered by Rust, WebGPU and Tauri.**

Vekta is a desktop workspace for creating vector artwork and interface layouts. Documents are `.vekta` files on your device; Vekta does not require an account or a cloud service. The editor keeps local recovery data so unsaved work can be recovered after an interruption.

> **Development status:** Vekta is in alpha. See the [roadmap](docs/ROADMAP.md) for current qualification work and known gaps. Chromium tests do not qualify native Windows/WebView2 behavior.

## Get Vekta

Visit [GitHub Releases](https://github.com/rockerrishabh/vekta/releases) for available builds. For each Windows installer, review the release notes for its SHA-256 checksum, signing status, and qualification notes before installing.

## Sample project

Download [getting-started.vekta](samples/getting-started.vekta) and open it from **File > Open**. It contains a small dashboard mockup built from editable rectangles and nested frames.

Regenerate the sample from the repository root with:

```powershell
cargo run -p vekta-core --example create_sample_project
```

## Editor preview

![A dashboard mockup open in the Vekta editor](docs/images/editor-dashboard.png)

Captured in the Chromium CPU preview (`vello_cpu (Fallback)`), not the native Tauri app. The visible `Recovery pending (17)` status is intentional; this preview does not qualify native recovery or Windows/WebView2 behavior.

## Project direction

The current milestone focuses on reliable editing and recovery, native Windows layer manipulation, accessibility, performance baselines, and a verifiable Windows release. New shape tools, text rendering, Boolean operations, components, auto layout, collaboration, format v3, and a browser playground are deferred.

## Build from source

### Prerequisites

- Rust toolchain with the `wasm32-unknown-unknown` target
- `wasm-pack`
- Node.js and `pnpm`
- Windows: WebView2 Runtime and MSVC build tools for the Tauri desktop app

### Run the editor

```powershell
pnpm install
pnpm run wasm:build
pnpm tauri dev
```

### Validate changes

```powershell
cargo test --workspace
cargo run -p xtask -- check-schemas
pnpm run lint
pnpm run format:check
pnpm run typecheck
pnpm run build
pnpm exec playwright test
```

The Playwright suite runs in Chromium. It is useful for UI regressions but does not replace physical-mouse, native WebView2, display-scaling, or Windows Narrator qualification.

## Architecture

- **Document engine (`crates/vekta-core`)**: scene graph, commands, geometry, undo/redo, archive serialization, and recovery replay.
- **Renderers (`crates/vekta-render`)**: shared scene rendering through `vello_gpu` and `vello_cpu`.
- **WASM editor (`crates/vekta-wasm`)**: canvas interaction and rendering in the web view.
- **Desktop shell (`src-tauri`)**: Tauri native file operations and local crash-recovery services.
- **Interface (`src/`)**: React, TypeScript, Vite, Tailwind CSS, and TanStack Router.

## Contributing and reporting

Read [CONTRIBUTING.md](CONTRIBUTING.md) before opening a pull request. Report security issues using the private channel in [SECURITY.md](SECURITY.md), not a public issue. Please follow the [Code of Conduct](CODE_OF_CONDUCT.md).

## License

Original project code is dual-licensed under **`MIT OR Apache-2.0`**. You may choose either license:

- [MIT License](LICENSE-MIT)
- [Apache License, Version 2.0](LICENSE-APACHE)

Unless you explicitly state otherwise, contributions intentionally submitted for inclusion are dual-licensed under the same terms. Third-party dependencies and bundled assets retain their respective licenses; see `THIRD_PARTY_NOTICES.md` in release packages.
