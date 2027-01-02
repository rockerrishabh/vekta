# ADR-0007: Custom VPS (Nginx + Certbot), `vekta.rockerrishabh.me` & mdBook Docs

- **Status**: Accepted
- **Date**: 2027-01-02 (Supersedes initial 2027-01-01 Cloudflare Pages plan)

## Context
We want full control, zero vendor lock-in, and straightforward TLS/header management for Vekta's Web (WASM) editor, landing page, and documentation on the maintainer's existing domain `rockerrishabh.me`, with `COOP`/`COEP` headers for WebAssembly threads and zero Node.js tooling.

## Decision
- Host everything on a **custom VPS** running bare-metal **Nginx + Certbot (Let's Encrypt TLS)** via [`deploy/nginx/vekta.rockerrishabh.me.conf`](../../deploy/nginx/vekta.rockerrishabh.me.conf).
- Use **direct DNS** (`A`/`AAAA` record for `vekta.rockerrishabh.me` → VPS IP, replacing the legacy `rockerrishabh.github.io` CNAME).
- Deploy from **GitHub Actions** (`.github/workflows/deploy-vps.yml`) via **plain OpenSSH + `rsync`** using a dedicated non-root deploy user and atomic symlink swaps (`/var/www/vekta/releases/<sha>` → `/var/www/vekta/current`, keeping the last 5 releases).
  - PRs build and validate `dist/` only (**no SSH secrets exposed to PRs**).
  - Production deploys run on **`main`** (+ manual `workflow_dispatch`) only.
- Use path routing under `vekta.rockerrishabh.me`:
  - `/` — static landing page
  - `/app/` — WASM editor (`COOP`/`COEP` scoped here + 1-year immutable `.wasm` cache)
  - `/docs/` — **`mdBook`** (pure Rust via `cargo install mdbook`)
  - `/docs/api/` — embedded **`rustdoc`**

## Consequences
- Positive: Full server control, zero third-party hosting lock-in, atomic rollbacks via release symlinks, zero third-party deploy actions holding SSH keys, isolated `COOP`/`COEP` headers.
- Negative: Maintainer owns VPS OS patching, Certbot renewal monitoring, and bandwidth; no automatic per-PR preview URLs.
