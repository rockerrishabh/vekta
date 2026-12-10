# Changelog

All notable changes to Vekta will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.2.0-alpha.6] - 2026-12-10

### Fixes & qualification

- **Forced GPU device-loss qualification**: Added a feature-gated fault-injection hook (`force_device_loss`, never in release builds) that destroys the active WebGPU device mid-session, exercising the shipped bounded-recovery path (one reattachment attempt, then CPU fallback) in Playwright, real Chrome, and the native WebView2 build. Document, selection, camera, active page, undo history, and pending recovery records are verified to survive.
- **Dialog path display**: Windows paths shown in save-conflict and recovery dialogs no longer carry the `\\?\` extended-length prefix produced by path canonicalization.
- **Release pipeline**: cargo-deny/cargo-fuzz installs are cached in CI, an explicit `deny.toml` replaces the implicit default config, and advisory checks now fail on yanked pins (`--deny yanked`).

## [0.2.0-alpha.5] - 2026-12-10

### Stabilization & open-source readiness (M02.5)

- **Document & recovery validation**: Shared Rust validator now runs at archive activation, v1 migration, WASM document replacement, native recovery writes, and recovery-session activation — rejecting invalid IDs/references, duplicate page/guide IDs, cycles, non-finite geometry, oversized scenes (100,000 nodes / 256 hierarchy levels), corrupted undo/redo inverses, and gapped recovery journals. Invalid native recovery is quarantined instead of bricking startup.
- **Mutation outcomes survive render failures**: Committed edits record their revision, transaction summary, and journal entry before repaint; a paint failure no longer loses the edit, and Undo remains available after retrying the paint.
- **Recovery generation fencing & save conflicts**: Each editor activation gets a fresh generation token; stale delayed journal/compaction responses from a previous activation (even for the same document ID or path) are fenced out. External modifications to a saved file now produce an explicit conflict decision (overwrite approved version / reload / save copy) instead of silent overwrite, and durable-save fault injection proves a failed persist leaves the saved file and pending recovery untouched.
- **Renderer recovery**: WebGPU device loss triggers one bounded reattachment attempt, then falls back to the CPU canvas renderer with document, selection, camera, and undo history intact. Interrupted canvas/panel gestures (pointer capture loss, cancel, window blur) never commit.
- **Native layer dragging**: Fixed the WebView2 gap-drop case where releasing between layer rows delivered no `drop` event; releases now resolve to the nearest row with the same before/inside/after hint.
- **Shared commands & accessibility**: Menus, shortcuts, and the canvas context menu dispatch through one action handler with full keyboard ownership rules; the Layers tree gained search, Arrow/F2/Ctrl+Arrow keyboard workflows, and focus-visible lock/visibility controls.
- **Performance baselines**: New reproducible harness (`cargo run --release -p vekta-wasm --example perf_baseline`) with recorded results in `docs/testing/performance-baselines.md`.
- **Release integrity**: The Windows release workflow now attaches an SPDX SBOM and signed GitHub artifact-attestation bundles (SBOM + SLSA provenance) alongside SHA-256 checksums, verifies them in-workflow, and labels the installer as unsigned (no Authenticode certificate) in the release notes. See `docs/testing/release-integrity.md`.
- **Community setup**: Added `CONTRIBUTING.md`, `CODE_OF_CONDUCT.md`, `SECURITY.md`, GitHub issue/PR templates, a published roadmap (`docs/ROADMAP.md`), a downloadable sample project (`samples/getting-started.vekta`), and a libFuzzer target for the document parsers.

## [0.2.0-alpha.4] - 2026-12-08

### Fixes & Improvements

- **Selected-Behind-Frame Drag vs. Topmost Overlap Click ([lib.rs](crates/vekta-wasm/src/lib.rs))**: Pressing inside an already-selected movable layer (even behind an overlapping translucent `Frame`) keeps it selected for dragging past a zoom-invariant `1.5` screen-pixel threshold, while clicking and releasing in place cleanly selects the topmost eligible layer via `pending_narrow`.
- **Windows WebView2 Layer Drag-and-Drop ([tauri.conf.json](src-tauri/tauri.conf.json), [LayersPanel.tsx](src/components/LayersPanel.tsx))**: Disabled Tauri's native window `dragDropEnabled` interception so HTML5 layer drag-and-drop works identically in WebView2 and Chromium for reordering stacking order and reparenting into frames/groups (preserving world coordinates, undo/redo, and `.vekta` persistence).
- **Resizable Layers & Inspector Panels ([panel-layout.ts](src/lib/panel-layout.ts), [PanelResizeHandle.tsx](src/components/PanelResizeHandle.tsx), [EditorShell.tsx](src/components/EditorShell.tsx), [InspectorPanel.tsx](src/components/InspectorPanel.tsx))**:
  - Draggable vertical dividers on both sidebars (Layers `180–420px`, default `224px`; Inspector `220–460px`, default `256px`) with `>=320px` reserved center canvas width, temporary window squeeze/restore without altering saved preferences, double-click per-panel reset, `role="separator"` keyboard control, and `localStorage` persistence with zero document dirty/undo impact.
- **Playwright Coverage & Windows CI Caching**: Added Playwright Chromium tests covering behind-frame drag vs. overlap click, layer drag reordering/reparenting, and panel resizing (`7` UI tests total), plus Windows Defender path exclusions, `line-tables-only` dev debuginfo, and isolated `main` NSIS caching in CI/release workflows.

## [0.2.0-alpha.3] - 2026-12-08

### Fixes & Improvements

- **Real-Time Inspector Live Preview**:
  - Extended `apply_preview_commands` in `vekta-core` (`SetNodeTransform`, `SetFill`, `ClearFill`, `ResizePage`) and added transient `inspector_preview` state on `VektaWasmEngine` so editing `X`, `Y`, `W`, `H`, `Rotation`, `Fill`, `Page width`/`height`, or `Background` updates canvas rendering live on every valid keystroke/spinner change without mutating `Document`, `revision`, `dirty`, undo history, or the recovery journal until committed.
  - Preserves incomplete drafts cleanly, restores committed state on `Escape`, and prevents `Enter` + `blur` double-commits in [InspectorPanel.tsx](src/components/InspectorPanel.tsx).
- **Playwright Chromium UI Suite & CI Gate**:
  - Added `@playwright/test` (`pnpm test:ui`) against the production Vite + WASM bundle with `?renderer=cpu` covering Draw/Select/Layers/Undo/Redo sync, Inspector live preview & keyboard precision (`X = 10.1234`, `Tab` -> `H`, `Escape`, single-undo Width, `Enter` + `blur`), adaptive surface-contrast cursor + stationary `Space` pan lifecycle, and multi-select `Mixed` fill & single-undo restoration.
  - Gated `UI Playwright tests` (with failure trace upload) before NSIS installer packaging in `.github/workflows/ci.yml`.

## [0.2.0-alpha.2] - 2026-12-07

### Fixes & Improvements

- **Adaptive Surface-Contrast Canvas Cursors**: Replaces static system keyword cursors on the canvas with custom crisp black/white vector SVG cursors driven by local scene-graph surface luminance sampling beneath the cursor hotspot (`#18181B` pasteboard, page background, and visible clipped shapes bottom-to-top with zero IPC or GPU readback). Supports selection arrow, drawing crosshair, movable-selection `move`, angle-accurate rotated resize arrows, curved rotation arrows, open/closed panning hand (`Space` + drag), and guide col/row resize, updating live on hover, tool switches, modifier keys, and gesture transitions even while stationary. Locked objects never advertise `move` or `resize`.
- **Full Inspector Overhaul ([InspectorPanel.tsx](src/components/InspectorPanel.tsx))**:
  - **Focus & Precision Stability**: Keeps focus cleanly across `Tab`/`Enter` edits without unmounting on revision bumps, accepts fractional steps (`step="any"`), commits only changed fields so untouched coordinates retain exact precision (`X = 10.1234` stays `10.1234`), and supports `Escape` revert.
  - **Group Transforms & Fill Controls**: Routes `Group` resizing from Inspector through Rust child-scaling commands (`build_inspector_transform_commands`) in one undo step, adds explicit `None` / `Solid` toggle + Hex + Alpha `%` controls for `Frame` fills (`ClearFill`), disables all edits cleanly on locked or inherited-locked nodes, and makes Page (`Rename`, `ResizePage`, `Background`) and Multi-selection shared `Fill` (`Mixed` state + `SetFill`/`ClearFill`) directly editable.
- **Branded Windows NSIS Installer & Dark Theme Polish**: Sets CSS `color-scheme: dark;` for native WebView2 input controls and bundles custom 24-bit Vekta wizard sidebar/header bitmaps (`nsis-sidebar.bmp`, `nsis-header.bmp`) and installer/uninstaller icons (`icon.ico`) with publisher metadata.

## [0.2.0-alpha.1] - 2026-12-07

### What Users Can Try (Milestone 02)

- **Infinite Canvas Navigation & Per-Page Cameras**: Smooth cursor-centered zoom (`100%` & `200%` DPI accurate), wheel/Space+drag/middle-drag panning, zoom shortcuts (`Ctrl+=`, `Ctrl+-`, `Ctrl+0`, `Shift+1`, `Shift+2`, `Ctrl+1`), per-page saved camera views without dirtying the document, and top/left CSS rulers synced to cursor position.
- **Multi-Page Documents, Frames & Groups**: Page switcher bar (create, rename, reorder, delete with last-page guard), `Frame` tool (`F`, optional background fill and `clip_content` clipping), `Group` / `Ungroup` (`Ctrl+G` / `Ctrl+Shift+G`) with inside-out bounding-box refits, center-pivot rotation (`rotation_deg`), and a collapsible Layers tree with drag reordering, cross-parent reparenting, visibility, and lock inheritance.
- **Selection, Snapping, Guides & OBB Transforms**: `Shift`-click, `Ctrl`-click deep select, marquee box selection, double-click container scope navigation (`Escape` to exit one level), zoom-scaled drag snapping (`6 / zoom` CSS-pixel threshold with live `Ctrl` bypass), draggable horizontal/vertical page guides (`Ctrl+;` visibility toggle), 8-handle OBB resize (fixed opposite world corner) and 15° snap rotation, plus shared-parent / page-space Align and Distribute.
- **Clipboard, Duplicate & Compaction / Autosave**: `Ctrl+D` (`+10, +10` page-unit offset above each source in 1 undo step), `Ctrl+C`/`Ctrl+V` (`vekta/clipboard.v1` cross-document and rotated-container paste), strict per-document recovery checkpoint vs. file-save revision ordering (`r25` vs. `r26` lock check + 25-transaction journal compaction), and opt-in 5s idle serialized File Autosave (`Autosave Off/On` toggle) with close-guard timer cancellation.
- **`.vekta` Format v2 & Compatibility**: Upgrades `.vekta` archive format to `format_version = 2` and scene `schema_version = 2` cleanly from `v0.1.0-alpha.3` (`v1`) fixtures while preserving embedded assets and keeping strict `UnsupportedNewerFormat` forward-version rejection.

### Fixes & Tooling

- Updated Windows CI and Release workflows with independent step exit-code checks, environment-variable tag handling, exact-commit CI gating in `release.yml`, closed-PR cache cleanup, and Vite/Rolldown chunk splitting.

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
