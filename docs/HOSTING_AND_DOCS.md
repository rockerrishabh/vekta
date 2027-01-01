# Web Hosting, Custom Domain & Documentation Architecture

Vekta's web application, landing page, and documentation are all hosted on **Cloudflare Pages** (free tier: global CDN, unlimited bandwidth, automatic PR previews, custom header rules) under a single-level subdomain of `rockerrishabh.me`.

---

## 1. Domain & URL Routing (`rockerrishabh.me`)

> [!IMPORTANT]
> **Why single-level subdomain (`vekta.rockerrishabh.me`)?**
> Cloudflare's Free Universal SSL certificate covers `rockerrishabh.me` and `*.rockerrishabh.me` (one level deep). Using multi-level subdomains like `app.vekta.rockerrishabh.me` would require Cloudflare Advanced Certificate Manager ($10/mo). Path routing under `vekta.rockerrishabh.me` keeps **free TLS**, zero extra cost, and one unified deploy!

| Public URL | Contents | Build Source |
| :--- | :--- | :--- |
| `https://vekta.rockerrishabh.me/` | Landing page, feature highlights, screenshots, Windows download button (latest GitHub Release), link to Web Editor & Docs | Static HTML/CSS (pure, lightweight, zero JS bloat) |
| `https://vekta.rockerrishabh.me/app` | Live **Vekta Web Editor (WASM)** | `trunk build --release --public-url /app/` (`vekta-app-web`) |
| `https://vekta.rockerrishabh.me/docs` | **mdBook** User Guide, Contributor Guide, Architecture, AI/MCP & Plugin SDK docs | `mdbook build` |
| `https://vekta.rockerrishabh.me/docs/api` | Generated Rust API documentation | `cargo doc --workspace --no-deps` |

### DNS Configuration
- Ensure `rockerrishabh.me` DNS is managed on Cloudflare (or CNAME `vekta` → `<project>.pages.dev`).
- Add custom domain `vekta.rockerrishabh.me` inside the Cloudflare Pages project settings.
- Enable **Always Use HTTPS** and **Automatic HTTPS Rewrites**.

---

## 2. Combined Static Deploy Layout (`dist/`)

The deploy workflow assembles a single static bundle pushed to Cloudflare Pages:

```text
dist/
├── _headers                 # COOP/COEP headers scoped to /app/* + caching & security headers
├── _redirects               # SPA fallback for /app/* + clean /docs redirects
├── index.html               # Landing page (/)
├── assets/                  # Landing page images/icons/styles
├── app/                     # Built WASM editor (trunk output)
│   ├── index.html
│   ├── vekta-app-web.js
│   └── vekta-app-web_bg.wasm
└── docs/                    # mdBook output
    ├── index.html
    ├── ...
    └── api/                 # Embedded rustdoc output
```

---

## 3. Cloudflare `_headers` Configuration (WASM Threads & Security)

Cross-origin isolation (`COOP` + `COEP`) is required for `SharedArrayBuffer` / WebAssembly threads, while keeping the landing page free to embed/link external badges if desired. Scoping COOP/COEP to `/app/*` gives us both:

```text
/*
  X-Content-Type-Options: nosniff
  Referrer-Policy: strict-origin-when-cross-origin
  Permissions-Policy: camera=(), microphone=(), geolocation=()

/app/*
  Cross-Origin-Opener-Policy: same-origin
  Cross-Origin-Embedder-Policy: require-corp
  Cache-Control: public, max-age=3600

/app/*.wasm
  Content-Type: application/wasm
  Cache-Control: public, max-age=31536000, immutable

/docs/*
  Cache-Control: public, max-age=3600
```

> [!TIP]
> When configuring hashed filenames in `trunk`, immutable 1-year caching on `/app/*.wasm` and hashed JS chunks dramatically speeds up repeat editor loads. Verify `index.html` stays short-cached so new releases appear immediately.

### `_redirects`
```text
/app/*   /app/index.html   200
/docs    /docs/            301
```

---

## 4. Documentation Stack (`mdBook` + `rustdoc`)

- **Framework**: **`mdBook`** — pure Rust, installed via `cargo install mdbook`, **zero Node.js dependency**, built-in search, dark/light themes, fast builds.
- **API Reference**: **`rustdoc`** (`cargo doc --workspace --no-deps`) copied into `dist/docs/api` and linked directly from `mdBook`'s sidebar.
- **Optional pure-Rust mdBook helpers** (installed via `cargo install` if needed):
  - `mdbook-mermaid` (render Mermaid architecture diagrams inside docs)
  - `mdbook-admonish` (clean note/warning callouts)
- **Planned `mdBook` Structure**:
  1. Introduction & Installing (Windows / Web)
  2. User Guide (Canvas, Vector Networks, Auto Layout, Draw & Effects, Typography, Variables, Prototyping, Dev Mode)
  3. File Format & Portability (`.vekta`, SVG/PDF/PNG export, Web OPFS / File System Access API)
  4. BYOK AI Design Agent & Desktop MCP Server
  5. WASM Plugin SDK (authoring, permissions, publishing locally)
  6. Contributor & Architecture Guide (links to ADRs, Spike findings, `rustdoc`)

---

## 5. Offline Web App (PWA) Readiness

- Add a `manifest.webmanifest` and minimal service worker under `/app/` (Phase 1–2) so users can install Vekta Web as an offline desktop-like app via Chromium/Edge and keep the WASM bundle cached locally when disconnected.
- Zero external CDN fonts or scripts in `/app/` — 100% self-contained so offline launch works reliably.
