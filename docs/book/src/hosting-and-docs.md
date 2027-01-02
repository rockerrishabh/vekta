# Hosting & Documentation

Full VPS hosting architecture: [`docs/HOSTING_AND_DOCS.md`](https://github.com/rockerrishabh/vekta/blob/main/docs/HOSTING_AND_DOCS.md).

- Hosted on a custom **Nginx + Certbot** VPS (`deploy/nginx/vekta.rockerrishabh.me.conf`), deployed atomically via GitHub Actions SSH + `rsync`.
- `vekta.rockerrishabh.me/` — static landing page (`web-site/index.html`)
- `vekta.rockerrishabh.me/app/` — WASM editor with scoped `COOP`/`COEP` headers
- `vekta.rockerrishabh.me/docs/` — this `mdBook` site (+ `/docs/api/` `rustdoc` once crates land)
