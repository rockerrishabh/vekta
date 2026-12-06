# Changelog

All notable changes to Vekta will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.1.0-alpha.3] - 2026-12-06

### Fixes

- Align GPU backend implementation with the `vello_gpu` (`0.4.0`, `wgpu` 30) sparse-strips renderer alongside `vello_cpu` (`0.4.0`), removing the legacy `vello` compute-texture backend.
- Protect live session recovery journals by routing secondary launches to the existing Vekta window via `tauri-plugin-single-instance`.
- Parse recovery journals as raw bytes (`parse_recovery_journal_bytes_checked`) so a trailing write interrupted mid-multibyte UTF-8 character is ignored while preserving all prior complete records and allowing subsequent appends.
- Preserve embedded `.vekta` archive assets across open, crash recovery, and subsequent saves (`open_vekta_file` / `save_vekta_file_with_assets` / `RecoveryStore` staging).
- Synchronously commit pending focused inspector field edits before saving via `Ctrl+S` or `Ctrl+Shift+S`.
- Attach the release Windows NSIS installer and `SHA256SUMS.txt` directly to a draft GitHub prerelease in `release.yml`.
- Sync React tool highlight back to Select after rectangle creation, prevent input `Ctrl+Z` from undoing canvas transactions, preserve hex alpha in inspector color inputs, and skip no-op geometry/fill commits on blur.
- Add decompression size bounds (`MAX_MANIFEST_BYTES`, `MAX_SCENE_BYTES`, `MAX_ASSET_BYTES`, `MAX_TOTAL_ARCHIVE_BYTES`) in `read_vekta_archive`, verify `resulting_revision` continuity on recovery replay, sanitize truncated journal tails before appending, guard concurrent save/ack races by revision and `document_id`, preserve `created_at_unix_ms` across recovery, and restrict native file operations to dialog-authorized `.vekta` paths.
- Clear cached `target/release/bundle/nsis` artifacts before building release installers in `release.yml`.

## [0.1.0-alpha.2] - 2026-12-05

### Fixes

- Fix `release.yml` NSIS installer artifact path (`target/release/bundle/nsis/*.exe`) for workspace Cargo target layout and add Cargo caching.

## [0.1.0-alpha.1] - 2026-12-05

### What Users Can Try (Milestone 01)

- Create a blank single-page document (`Page 1`, 1440×900) and draw rectangles using the Rectangle tool (`R`).
- Select (`V`), drag to move, resize via inspector (`X`, `Y`, `W`, `H`), rename, delete (`Delete`), and recolor rectangles with hex input or color swatches.
- Undo (`Ctrl+Z`) and Redo (`Ctrl+Shift+Z` / `Ctrl+Y`) across geometry, fill, rename, and deletion edits.
- Save (`Ctrl+S`), Save As (`Ctrl+Shift+S`), and Open (`Ctrl+O`) `.vekta` project files offline using atomic temp-file replacement.
- Switch between `vello_gpu` (WebGPU) and forced `vello_cpu` fallback in the top bar.
- Detect uncommitted work after an unexpected exit via the JSONL transaction recovery journal and prompt to restore or discard it.

### `.vekta` Format & Compatibility

- Introduces `.vekta` container format **v1** (`manifest.json`, `scene.json`, and content-addressed `assets/<sha256>`).
- Files created by newer format versions (`format_version > 1`) are reported cleanly without modifying or overwriting the source file.

### Known Limitations

- Windows NSIS (`.exe`) installer only for `alpha.1`; macOS and Linux builds will be qualified in Milestone 11.
- Milestone 01 covers a single page, axis-aligned rectangles, and solid fills. Infinite canvas pan/zoom, multi-selection, rotation, paths, typography, components, prototypes, and AI copilot arrive in subsequent milestones.
- Initial repository bootstrap with dual licensing (`MIT OR Apache-2.0`), Cargo workspace, and frontend tooling.
