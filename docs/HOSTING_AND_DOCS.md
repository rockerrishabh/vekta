# Web Hosting, Custom Domain & Documentation Architecture

Vekta's web application, landing page, and documentation are hosted on a **custom VPS running bare-metal Nginx + Certbot (Let's Encrypt TLS)** under `vekta.rockerrishabh.me`.

---

## 1. Domain & URL Routing (`rockerrishabh.me`)

| Public URL | Contents | Build Source |
| :--- | :--- | :--- |
| `https://vekta.rockerrishabh.me/` | Landing page, feature highlights, screenshots, Windows download button (latest GitHub Release), links to Web Editor & Docs | Static HTML/CSS (`web-site/index.html`) |
| `https://vekta.rockerrishabh.me/app/` | Live **Vekta Web Editor (WASM)** | `trunk build --release --public-url /app/` (`vekta-app-web`) |
| `https://vekta.rockerrishabh.me/docs/` | **mdBook** User Guide, Contributor Guide, Architecture, AI/MCP & Plugin SDK docs | `mdbook build docs/book` |
| `https://vekta.rockerrishabh.me/docs/api/` | Generated Rust API documentation | `cargo doc --workspace --no-deps` |

### DNS Configuration
- Replace the old `vekta` CNAME pointing to `rockerrishabh.github.io` with:
  - **`A`** record: `vekta` → `<YOUR_VPS_IPV4>`
  - **`AAAA`** record (if your VPS has IPv6): `vekta` → `<YOUR_VPS_IPV6>`
- TLS certificates are issued and auto-renewed by **Certbot** (`sudo certbot --nginx -d vekta.rockerrishabh.me`).

---

## 2. Atomic Release Layout on the VPS

GitHub Actions (`.github/workflows/deploy-vps.yml`) builds `dist/` on `ubuntu-latest` and syncs it over SSH + `rsync` into versioned directories, then swaps the `current` symlink atomically (keeping the 5 most recent releases for instant rollback):

```text
/var/www/vekta/
├── current -> /var/www/vekta/releases/<commit-sha>
└── releases/
    └── <commit-sha>/
        ├── index.html       # Landing page (/)
        ├── app/             # Built WASM editor (trunk output)
        │   ├── index.html
        │   └── *_bg.wasm
        └── docs/            # mdBook output
            ├── index.html
            └── api/         # Embedded rustdoc output (Phase 1+)
```

PRs build and validate `dist/` without exposing SSH secrets or deploying to the VPS.

---

## 3. Nginx Configuration (`COOP`/`COEP`, `.wasm`, Caching)

Canonical server block lives at [`deploy/nginx/vekta.rockerrishabh.me.conf`](../deploy/nginx/vekta.rockerrishabh.me.conf):
- Registers `application/wasm` MIME type and enables gzip for WASM, JS, CSS, HTML, SVG, and JSON.
- Scopes **`Cross-Origin-Opener-Policy: same-origin`** and **`Cross-Origin-Embedder-Policy: require-corp`** strictly to `/app/` (required for `SharedArrayBuffer` / WebAssembly threads).
- Serves `/app/*.wasm` with `Cache-Control: public, max-age=31536000, immutable`.
- Handles SPA fallback (`try_files $uri $uri/ /app/index.html;`) and redirects `/app` → `/app/` and `/docs` → `/docs/`.
- Denies dotfiles except `/.well-known` (for Certbot renewals).

---

## 4. Required GitHub Actions Secrets

| Secret | Required | Purpose |
| :--- | :---: | :--- |
| `SSH_HOST` | Yes | VPS IP address or hostname |
| `SSH_USER` | Yes | Dedicated non-root deploy user (e.g., `vekta-deploy`) |
| `SSH_PRIVATE_KEY` | Yes | Private ED25519 SSH key matching `~/.ssh/authorized_keys` on the VPS |
| `SSH_PORT` | No | SSH port (defaults to `22`) |
| `REMOTE_TARGET_PATH` | No | Remote web root (defaults to `/var/www/vekta`) |
| `SSH_KNOWN_HOSTS` | Recommended | Output of `ssh-keyscan -p <port> <host>` for strict pinned host verification |

---

## 5. Documentation Stack (`mdBook` + `rustdoc`)

- **Framework**: **`mdBook`** — pure Rust (`cargo install mdbook`), zero Node.js dependency, built-in search, dark/light themes.
- **API Reference**: **`rustdoc`** (`cargo doc --workspace --no-deps`) copied into `dist/docs/api/` once workspace crates land in Phase 1.
- **Local preview / build**: run `.\scripts\build-site.ps1` (outputs `dist/`).

---

## 6. Offline Web App (PWA) Readiness

- Add `manifest.webmanifest` and a minimal service worker under `/app/` (Phase 1–2) so users can install Vekta Web locally and keep the WASM bundle cached offline.
- Zero external CDN fonts or scripts in `/app/`.
