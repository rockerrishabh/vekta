# Contributing to Vekta

Thank you for your interest in contributing to **Vekta**! Every contribution — docs, bug reports, benchmarks, design feedback, plugins, or Rust code — is welcome.

---

## License & Inbound = Outbound

Vekta is dual-licensed under **`MIT OR Apache-2.0`**. Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in Vekta shall be dual-licensed as above, with **no CLA or DCO trailer required**.

Please follow our [Code of Conduct](./CODE_OF_CONDUCT.md) in all project spaces.

---

## Before You Start

1. Read [README.md](./README.md) and [docs/ARCHITECTURE.md](./docs/ARCHITECTURE.md).
2. Check [docs/adr/README.md](./docs/adr/README.md) for active architectural decisions and open Phase 0 spikes.
3. For large features or architectural changes, start a **GitHub Discussion** (RFC) before opening a big PR.
4. Keep changes aligned with our non-goals (fully offline, zero telemetry, no auth/collab, no `.fig` import/export).

---

## Strict Cargo Policy

All dependencies and Rust CLI tools must be added via `cargo add` / `cargo install` — never hand-edit dependency versions in `Cargo.toml`. See [docs/TOOLCHAIN.md](./docs/TOOLCHAIN.md).

---

## Branching & Commit Conventions

- Fork or branch off `main` using short-lived branches (`feat/...`, `fix/...`, `perf/...`, `docs/...`, `spike/...`, `chore/...`).
- Use **Conventional Commits** for commit messages and PR titles (used for automated `CHANGELOG.md` and SemVer releases):
  - `feat(layout): add grid auto layout span support`
  - `fix(render): clamp progressive blur radius at zero`
  - `docs(adr): accept Phase 0 rendering backend`
  - `perf(core): batch R-tree updates per transaction`

---

## Pull Request Checklist

- Link the related issue or Discussion.
- Keep PRs focused and small where possible.
- Once Cargo workspace crates exist, verify locally:
  - `cargo fmt --all -- --check`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo nextest run --workspace`
  - `cargo check --target wasm32-unknown-unknown -p vekta-app-web`
- Include screenshots or short recordings for visual/UI/rendering changes.
- Update `docs/FEATURES.md` if completing a tracked parity item, or add an ADR under `docs/adr/` if making an architectural change.
