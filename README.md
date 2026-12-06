# Vekta

Vekta is a local-first, single-user desktop vector design application for precise vector artwork, reusable UI screens, and interactive prototypes.

## Architecture

- **Document & Geometry Engine (`crates/vekta-core`)**: Authoritative scene graph, `EditorCommand` mutation interface, `kurbo` geometry, hit testing, undo/redo history, `.vekta` ZIP archive serialization, and transaction-level recovery replay.
- **Shared Renderer (`crates/vekta-render`)**: Unified scene builder targeting `vello_gpu` (WebGPU sparse-strips GPU backend) and `vello_cpu` (CPU fallback and GPU-less headless tests).
- **WASM Canvas Engine (`crates/vekta-wasm`)**: Runs directly inside the Tauri webview alongside the canvas so pointer interaction, selection, and dragging stay off desktop IPC.
- **Desktop Shell (`src-tauri`)**: Tauri 2 native services for atomic `.vekta` open/save, JSONL recovery journaling, and Windows/macOS/Linux packaging.
- **Frontend (`src/`)**: React, TypeScript, Vite, Tailwind CSS, shadcn/ui, and TanStack Router, linted and formatted with `oxlint` and `oxfmt`.

## Development

### Prerequisites

- Rust toolchain (`rustc` / `cargo`) with `wasm32-unknown-unknown` target
- `wasm-pack`
- Node.js & `pnpm`
- Windows: WebView2 Runtime and MSVC build tools (for Tauri)

### Common Commands

```powershell
pnpm install
pnpm run wasm:build
cargo test --workspace
cargo run -p xtask -- check-schemas
pnpm run lint
pnpm run format:check
pnpm run typecheck
pnpm run build
pnpm tauri dev
```

## Licensing

Original project code in Vekta is dual-licensed under **`MIT OR Apache-2.0`**.

As a recipient, you may choose either license:

- [MIT License](LICENSE-MIT)
- [Apache License, Version 2.0](LICENSE-APACHE)

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in Vekta by you shall be dual-licensed as above, without any additional terms or conditions. Third-party dependencies, icons, fonts, and bundled assets retain their respective licenses; see `THIRD_PARTY_NOTICES.md` in release packages.
