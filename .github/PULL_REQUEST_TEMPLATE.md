## Summary
<!-- Briefly describe what this PR changes and why. -->

## Related Issue / Discussion
<!-- e.g., Closes #123 -->

## Checklist
- [ ] PR title follows Conventional Commits (e.g. `feat(layout): ...`, `docs(adr): ...`)
- [ ] Changes stay within Vekta's offline, zero-telemetry, no-`.fig` scope
- [ ] Dependencies (if any) were added via `cargo add` / `cargo install`
- [ ] Updated `docs/FEATURES.md` if completing a tracked parity item
- [ ] Added/updated an ADR under `docs/adr/` for architectural changes
- [ ] When Cargo workspace crates exist:
  - [ ] `cargo fmt --all -- --check`
  - [ ] `cargo clippy --workspace --all-targets -- -D warnings`
  - [ ] `cargo nextest run --workspace`
  - [ ] `cargo check --target wasm32-unknown-unknown -p vekta-app-web`

## Screenshots / Benchmarks (if visual or perf-related)
<!-- Paste before/after screenshots, GIFs, or FPS numbers. -->
