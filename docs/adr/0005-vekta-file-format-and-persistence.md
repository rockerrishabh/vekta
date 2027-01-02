# ADR-0005: Native `.vekta` Format, Persistence & No `.fig` Support

- **Status**: Accepted
- **Date**: 2027-01-01

## Context
Vekta is fully offline and explicitly excludes proprietary Figma `.fig` import/export. Documents need to be self-contained, deduplicate large raster images/fonts, open reliably on Windows and Web, and survive crashes.

## Decision
- **No `.fig` import or export.**
- Adopt **`.vekta`** as a single-file ZIP archive containing:
  - `manifest.json` (`format_version`, color profile, metadata, index)
  - `document.cbor` (binary RFC 8949 CBOR via `ciborium` crate — finalized in Phase 1) scene graph
  - `preview.png` (optional quick-look thumbnail)
  - `assets/<sha256>.*` (deduplicated content-addressed images)
  - `fonts/<sha256>.*` (optional embedded user fonts)
- Offer optional human-readable **`.vekta.json`** export/import plus **SVG, PDF, PNG, JPG, WebP** export (and SVG/raster import).
- **Persistence & Autosave**:
  - Desktop: rolling autosave journal + native OS file dialogs.
  - Web: **OPFS** autosave/crash recovery + **File System Access API** for direct `.vekta` save/open on Chromium (automatic download/upload fallback in Firefox/Safari).

## Consequences
- Positive: Self-contained single files, instant asset deduplication, zero external dependencies, deterministic forward migrations via `format_version`, strong crash recovery.
- Negative: Users migrating existing `.fig` files must export SVG/assets first.
