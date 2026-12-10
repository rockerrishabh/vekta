# Contributing to Vekta

Thank you for helping improve Vekta. The project is in alpha, so reliability and document correctness take priority over adding features.

## Before starting

- Search existing issues and discussions for related work.
- For a large change, open an issue first to agree on scope and acceptance evidence.
- Do not include private documents, personal data, credentials, or unreleased security details in an issue or pull request.
- Check the [roadmap](docs/ROADMAP.md) before proposing deferred features.

## Development setup

Install Rust with the `wasm32-unknown-unknown` target, `wasm-pack`, `cargo-deny 0.22.3`, Node.js, `pnpm`, and (for the Windows desktop app) WebView2 Runtime and MSVC build tools.

```powershell
pnpm install
pnpm run wasm:build
pnpm tauri dev
```

## Validation

Run the checks relevant to your change:

```powershell
cargo test --workspace
cargo deny check advisories
pnpm audit --audit-level high
cargo run -p xtask -- check-schemas
pnpm run lint
pnpm run format:check
pnpm run typecheck
pnpm run build
pnpm exec playwright test
```

Playwright uses Chromium. Native Windows/WebView2 behavior, physical mouse input, Windows Narrator, and display scaling require separate qualification; do not describe browser tests as evidence for those paths.

The bounded document/recovery parser fuzz smoke runs on Ubuntu CI using nightly Rust and `cargo-fuzz`:
`cargo fuzz run document_parsers -- -max_total_time=30 -max_len=65536 -timeout=5 -rss_limit_mb=1024`.
A Windows local run may not have the required sanitizer runtime.

## Pull requests

- Keep changes focused and explain the user-visible outcome.
- Include regression tests for behavior changes and update directly related documentation.
- Describe migration, recovery, or compatibility impact for document-format changes.
- Include exact test commands and results; list any qualification that remains outstanding.
- Do not commit generated release binaries, private documents, secrets, or temporary diagnostic logs.

Use the pull request template to summarize the change and its verification.
