# Changelog

All notable changes to Vekta will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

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
- Recover uncommitted work automatically after an unexpected exit via the JSONL transaction recovery journal.

### `.vekta` Format & Compatibility

- Introduces `.vekta` container format **v1** (`manifest.json`, `scene.json`, and content-addressed `assets/<sha256>`).
- Files created by newer format versions (`format_version > 1`) are reported cleanly without modifying or overwriting the source file.

### Known Limitations

- Windows NSIS (`.exe`) installer only for `alpha.1`; macOS and Linux builds will be qualified in Milestone 11.
- Milestone 01 covers a single page, axis-aligned rectangles, and solid fills. Infinite canvas pan/zoom, multi-selection, rotation, paths, typography, components, prototypes, and AI copilot arrive in subsequent milestones.
- Initial repository bootstrap with dual licensing (`MIT OR Apache-2.0`), Cargo workspace, and frontend tooling.
