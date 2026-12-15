# Vekta

**An open-source, local-first vector design editor powered by Rust, WebGPU and Tauri.**

Vekta is a desktop workspace for creating vector artwork and interface layouts. Documents are `.vekta` files on your device; Vekta does not require an account or a cloud service. The editor keeps local recovery data so unsaved work can be recovered after an interruption.

> **Development status:** Vekta is in alpha. See the [roadmap](docs/ROADMAP.md) for current qualification work and known gaps. Chromium tests do not qualify native Windows/WebView2 behavior.

## Get Vekta

Visit [GitHub Releases](https://github.com/rockerrishabh/vekta/releases) for available builds. Alpha releases are marked as prereleases there. For each Windows installer, review the release notes for its SHA-256 checksum, signing status, and qualification notes before installing.

There is also an **experimental web playground** at
<https://vekta.rockerrishabh.me/> — the same editor running
in the browser (import a `.vekta` file, edit, download to save).
Browser autosave (OPFS/IndexedDB) is experimental and is **not** the
qualified native recovery journal; downloads are the durable save
in the browser. See `docs/testing/phase3w-web-support.md`.

## What's new in 0.2.0-alpha.8

The M02.9 reliability-consolidation release (see
[CHANGELOG.md](CHANGELOG.md) for the full list):

- Save/recovery correctness: native save-queue deadlock fixed,
  browser saves only claim "saved" after confirmed persistence
  (File System Access), autosave generation fencing and storage
  health demotion, bounded archive ingress.
- Recovery queue hardening: bounded retries with backoff, fencing
  at every async boundary, acknowledgement only after durable
  persistence, and a pending indicator that always reflects engine
  state.
- Recovery-safe document switching, documented fingerprint
  guarantee boundary (detection, not atomic CAS), shared appearance
  defaults contract, and a 1,000-line file-size ratchet in CI.

> **Compatibility:** alpha.8 makes **no file-format changes** —
> documents use the same schema v3 as alpha.7 and are interchangeable
> between alpha.7 and alpha.8. The alpha.7 warning still applies
> versus alpha.6 or earlier: schema v3 documents may not open there,
> while older documents open in alpha.7/alpha.8 and are upgraded in
> place (legacy page appearance preserved exactly).

## Sample project

Download [getting-started.vekta](samples/getting-started.vekta) and open it from **File > Open**. It contains a small dashboard mockup built from editable rectangles and nested frames.

Regenerate the sample from the repository root with:

```powershell
cargo run -p vekta-core --example create_sample_project
```

## Editor preview

![A dashboard mockup open in the Vekta editor](docs/images/editor-dashboard.png)

Captured in the Chromium CPU preview (`vello_cpu (Fallback)`) via the browser file import, not the native Tauri app. This preview does not qualify native recovery or Windows/WebView2 behavior. The header shows the honest browser storage label (`Browser autosave (OPFS, experimental)`); native builds show the qualified recovery status instead.

![A frame created from the preset catalog, with its canvas label and inspector preset selector](docs/testing/screenshots/phase3-frame-presets.png)

Frame presets (Phase 3): one-click sized frames from the versioned catalog, canvas labels, and in-place resize that preserves the frame's identity and its children's local poses.

## Project direction

The current milestone focuses on reliable editing and recovery, native Windows layer manipulation, accessibility, performance baselines, and a verifiable Windows release. Alpha.7 ships the workspace overhaul, continuous canvas, frame presets, and an experimental web playground. Still deferred: new shape primitives (ellipses, stars, polygons, lines/arrows), the pen tool and Bézier editing, text, Boolean operations, components, auto layout, and collaboration.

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
