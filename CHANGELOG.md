# Changelog

All notable changes to Vekta are documented here. This project
follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/);
versions are alpha prereleases (see `docs/testing/release-runbook.md`
for channel entry criteria).

## [Unreleased]

## [0.2.0-alpha.7] - 2026-12-12

The UI and canvas overhaul release: redesigned workspace,
continuous (infinite) canvas on file schema v3, frame presets, and
an experimental web playground — on top of the qualified M02.5
editing/recovery core.

> **Compatibility warning:** alpha.7 saves documents in file
> format **schema v3**. Documents saved by alpha.7 may **not open
> in alpha.6 or earlier** — older readers reject the new surface
> mode. Documents saved by older versions open in alpha.7 and are
> upgraded on open/save; legacy bounded pages preserve their exact
> appearance and replay. Keep backups of important files before
> relying on alpha.7.

### Added

- Workspace overhaul: light/dark/system themes with persisted
  preference, floating tool dock with persistent Hand tool,
  Pages/Layers keyboard navigation with screen-reader
  announcements, header document-title editing, zoom menu with
  diagnostics, hide-UI mode, and page duplication.
- Continuous canvas: new pages (and new documents) are infinite;
  legacy bounded pages keep exact legacy rendering. Schema v3 adds
  `PageSurface` (`LegacyBounded` default / `Infinite`) additively;
  canonical 0×0 dimensions for infinite pages. Schema v2→v3 upgrade
  and older-reader rejection are covered by core fixtures/tests.
- Frame presets: versioned catalog (`FRAME_PRESET_CATALOG_VERSION=1`;
  phone/tablet/desktop/laptop/watch/presentation/paper/social, plus
  custom sizes with orientation swap), one-click viewport-center
  creation with bounded cascade, canvas frame-name labels, and a
  preset selector that resizes frames in place preserving node
  identity and children local poses (single undoable transaction).
- Experimental web support (Phase 3W): one shared editor in the
  browser — `.vekta` import via file picker, save via download,
  both through the authoritative Rust archive implementation in
  WASM. OPFS/IndexedDB autosave with honest status labels
  (explicitly _not_ journal recovery; downloads remain the durable
  browser save). Static GitHub Pages playground:
  <https://rockerrishabh.github.io/vekta/>.
- Renderer lifecycle hardening: deterministic `device.destroy()`
  teardown on switch/reattach/unmount/disposal, intent fencing
  against spurious loss handling, event-driven (non-polling)
  idle device-loss detection rendered visible, bounded/deduped
  recovery, and always-on passive lifecycle counters
  (test-hook only in builds that enable it).

### Fixed

- Fill/opacity flicker on reselect: a pending inspector fill preview
  is now resolved (committed exactly once) before any
  selection-driven render, the hex/opacity fields share one pending
  RGBA value, and reselecting a layer never presents stale fill or
  adds history. Escape still cancels uncommitted previews.

### Changed

- Legacy (bounded) pages display a surface-aware inspector;
  infinite pages fit/zoom without page bounds. Recovery
  normalization preserves exact legacy replay across schema
  round-trips.
- CI: fault-injection host step scoped to its dedicated test
  binary; deep-hierarchy Playwright spec no longer records traces.

### Known limitations

- Browser persistence is whole-archive autosave snapshots only —
  no journal crash recovery, no multi-tab coordination; storage
  may be evicted under pressure. Downloads are the durable save.
- Human qualification outstanding (waived under M02.5, tracked in
  `docs/testing/pre-m03-residual-matrix.md`): physical-mouse,
  Narrator speech, external tester. Alpha channel criteria apply.
- Installers are not Authenticode-signed; verify downloads against
  `SHA256SUMS.txt` and check Sigstore attestations per
  `docs/testing/release-integrity.md`.

## [0.2.0-alpha.6] - 2026-12-11

M02.5 stabilization release: qualified native Windows runtime
(26-scenario harness), forced GPU device-loss recovery proof in
Chrome and WebView2, renderer switch/fallback qualification, and
release pipeline hardening (SBOM, checksums, provenance
attestations, draft-first publishing). See the GitHub release
notes for alpha.6 for the full evidence summary.
