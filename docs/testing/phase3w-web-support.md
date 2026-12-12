# Phase 3W — Experimental web support

Status: implemented on `feat/phase3w-web-support` (stacked after
Phase 3). One shared editor implementation serves desktop and
browser; there is no separate web editor.

## What works in the browser

- **Import**: File → Open uses a browser file picker; the selected
  `.vekta` bytes are parsed by the authoritative Rust archive
  reader in WASM (`load_archive_bytes`), including schema v3
  migration and embedded-asset retention for faithful re-export.
- **Export/save**: Ctrl+S / Save As downloads a complete `.vekta`
  archive (`export_archive_bytes`) — the durable save in-browser.
  Subsequent saves download again (no silent overwrite path).
- **Autosave (experimental)**: when the Autosave toggle is on, a
  debounced whole-archive snapshot is written to OPFS
  (`vekta-autosave.vekta`), falling back to IndexedDB, then to
  memory-only. On boot the autosave is restored (with an explicit
  "Recovered browser autosave (experimental)" notice) instead of
  a blank document. This is **not** the qualified native journal
  recovery; full browser journal replay is follow-up work.
- **Status honesty**: header/diagnostics storage labels reflect
  the actual backend ("Browser autosave (OPFS, experimental)",
  "…(IndexedDB, experimental)", or "Browser storage unavailable —
  downloads only"). Native builds keep the qualified recovery
  wording unchanged.
- **Rendering**: WebGPU (secure contexts) with CPU fallback —
  same qualified paths as desktop, including forced-loss recovery
  in Chromium.

## Platform abstraction

`src/lib/platform.ts` (`detectPlatform`) classifies Tauri vs
browser, dialog kind, persistent-storage kind, and WebGPU
presence. `EditorShell` branches only at the platform seams
(pick/open/save/autosave/restore); the Tauri implementation is
unchanged underneath.

## Static deployment

`.github/workflows/pages.yml` builds the production frontend at
base `/` (the custom domain serves the site root; a subpath base
would 404 every asset there) and deploys `dist` to GitHub Pages on
pushes to `main` touching web sources, plus manual dispatch.
The production WASM build is reused (fault-injection exports
asserted absent before upload). No accounts, backend, telemetry,
or paid infrastructure. Published experimental URL:
<https://vekta.rockerrishabh.me/>.

## Explicit limitations (initial web release)

- Browser persistence is autosave-snapshot only: no journal-based
  crash recovery, no multi-tab coordination, last-writer-wins.
- Downloads are the only durable save; OPFS/IDB may be evicted by
  the browser under storage pressure.
- File System Access API (direct file handles) is not used;
  import/export always go through picker/download.
- WebGPU requires a secure context (https/localhost); otherwise
  CPU rendering is used silently via the existing fallback.

## Qualification

- `tests/ui/web-platform.spec.ts`: sample-file import via file
  chooser, Ctrl+S download validity, OPFS autosave → reload
  restore with the experimental notice.
- Existing browser suites (Playwright) run unchanged against the
  shared implementation; native Tauri paths are untouched and the
  native harness remains the desktop qualification gate.
