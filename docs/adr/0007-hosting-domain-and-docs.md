# ADR-0007: Cloudflare Pages, `vekta.rockerrishabh.me` & mdBook Docs

- **Status**: Accepted
- **Date**: 2027-01-01

## Context
We want fast, zero-cost global hosting for Vekta's Web (WASM) editor, landing page, and documentation on the maintainer's existing domain `rockerrishabh.me`, with `COOP`/`COEP` headers for WebAssembly threads and zero Node.js tooling.

## Decision
- Host everything on **Cloudflare Pages** (free tier: unlimited bandwidth, global CDN, PR previews, `_headers` rules).
- Use a **single-level subdomain** (`vekta.rockerrishabh.me`) with path routing so Cloudflare Free Universal SSL covers TLS with zero extra cost (multi-level subdomains like `app.vekta.rockerrishabh.me` would require paid Advanced Certificate Manager):
  - `/` — static landing page
  - `/app` — WASM editor (`COOP`/`COEP` scoped here via `_headers`)
  - `/docs` — **`mdBook`** (pure Rust via `cargo install mdbook`)
  - `/docs/api` — embedded **`rustdoc`**

## Consequences
- Positive: $0 hosting/TLS, pure-Rust docs pipeline, clean single deploy artifact, isolated `COOP`/`COEP` headers.
- Negative: If Vekta later moves to its own dedicated domain, URLs can migrate cleanly via redirects.
