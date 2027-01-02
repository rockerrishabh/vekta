# Toolchain, Cargo Policy & Local Development Rules

Vekta is a **pure-Rust workspace** developed primarily on **Windows 11 (PowerShell)** during Phases 0–5, with Web (`wasm32-unknown-unknown`) built in parallel and Linux/macOS added in Phase 6.

---

## 1. Strict Cargo Policy

> [!IMPORTANT]
> **Always use `cargo add` and `cargo install`** for dependencies and CLI tools.
> - **Do not** hand-edit crate version strings directly into `Cargo.toml`.
> - Use `cargo add <crate>` (or `cargo add <crate> --features ...` / `--dev` / `--build` / `-p <workspace-member>`) so Cargo resolves the latest compatible version and writes canonical entries.
> - Use `cargo remove <crate>` when dropping a dependency.
> - Use `cargo update` intentionally in dedicated dependency PRs.
> - Keep `Cargo.lock` **committed** to the repo because Vekta builds application binaries (desktop, web, CLI, MCP).

Example usage when Phase 0/1 scaffolding begins:
```powershell
# Add a library dependency to a workspace member
cargo add slotmap -p vekta-core
cargo add serde --features derive -p vekta-core

# Add a dev dependency
cargo add criterion --dev -p vekta-vector

# Add a target-specific dependency
cargo add keyring --target 'cfg(windows)' -p vekta-platform
```

---

## 2. Installed Environment Baseline (Verified)

Checked on this workspace (`e:\vekta`):
- **OS**: Windows 11 (use PowerShell / CMD commands)
- **`rustc`**: `1.101.0`
- **`cargo`**: `1.101.0`
- **`gh` CLI**: `2.108.0`

---

## 3. Recommended Rust CLI Tools (Install via `cargo install` / `rustup`)

When moving from blueprint docs to Phase 0 implementation, install these tools:

```powershell
# WebAssembly compilation target
rustup target add wasm32-unknown-unknown

# Core developer & docs tools (via cargo install)
cargo install trunk           # Web/WASM bundler & local dev server
cargo install wasm-opt        # Optional extra WASM size optimization
cargo install mdbook          # Pure-Rust documentation site generator
cargo install cargo-nextest   # Fast test runner (used locally & in CI)
cargo install cargo-deny      # License, ban & advisory enforcement
cargo install cargo-audit     # RustSec vulnerability scanner
cargo install git-cliff       # Conventional Commit changelog generator (or release-plz)
```

Optional helpers for later phases:
```powershell
cargo install mdbook-mermaid  # Mermaid diagram support in mdBook
cargo install cargo-watch     # Optional rapid edit/check loop
cargo install cargo-bloat     # Binary & WASM size profiling
cargo install cargo-fuzz      # Fuzzing .vekta / SVG parsers (Phase 6)
```

---

## 4. Standard Quality & Verification Commands

Every PR and CI run enforces:

```powershell
# 1. Formatting
cargo fmt --all -- --check

# 2. Linting (warnings treated as errors)
cargo clippy --workspace --all-targets -- -D warnings

# 3. Tests
cargo nextest run --workspace

# 4. WebAssembly target check
cargo check --target wasm32-unknown-unknown -p vekta-app-web

# 5. License & security checks
cargo deny check
cargo audit

# 6. Duplicate wgpu / dependency sanity check (do not bump wgpu ahead of egui-wgpu)
cargo tree -d -p vekta-ui -p vekta-render

# 7. Documentation
mdbook build docs/book
cargo doc --workspace --no-deps
```

---

## 5. Workspace Lint & Code Hygiene Conventions

When `Cargo.toml` is created in Phase 0/1:
- Configure `[workspace.lints]` for consistent strictness across every crate (`unsafe_code = "forbid"` in pure core crates; isolated & justified only where FFI/platform bindings strictly require it).
- Enable `rust_2024` (or latest stable edition supported cleanly by dependencies).
- Prefer explicit strongly typed IDs (`slotmap::new_key_type!`) over raw `usize`/`u64`.
- No `.unwrap()` / `.expect()` on untrusted file input, SVG parsing, network/AI responses, or plugin boundaries — return typed errors (`thiserror` in libraries, `anyhow` only in binaries/`xtask`).
- Never introduce Node.js/npm build requirements into core, UI, Web, or docs builds.
