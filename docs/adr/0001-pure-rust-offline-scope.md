# ADR-0001: Pure-Rust, Offline-First Scope (Windows + Web First)

- **Status**: Accepted
- **Date**: 2027-01-01

## Context
Vekta aims to provide full Figma Design parity as an open-source, privacy-respecting design tool without auth, subscriptions, cloud storage, or multiplayer collaboration.

## Decision
- Build Vekta as a **pure-Rust** Cargo workspace (no Node.js build dependency required).
- Target **Windows** and **Web (WASM)** as primary platforms in Phases 0–5; keep core crates platform-agnostic so **Linux** and **macOS** follow cleanly in Phase 6.
- Strictly enforce **offline-first, zero-telemetry** design: no user accounts, no cloud collab/CRDT sync, no Vekta-operated backends or proxies.
- Manage all dependencies and tools strictly via `cargo add` / `cargo install`.

## Consequences
- Positive: Simple, portable toolchain; strong safety & performance; predictable offline behavior; zero server operating cost.
- Negative: Higher initial engineering effort compared to wrapping a mature browser/Electron UI stack; Web constraints (CORS, font access, FS access) must be designed around explicitly.
