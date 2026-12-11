# M03 architecture preparation

Design groundwork for M03 features (paths/pen, text). **No M03 feature
is implemented here.** This document records the seams new work must
use, the compatibility rules it must obey, and the entry/exit gates.

**Status (2026-12-11): entry gates met; rules 1–5 adopted.** The
pre-M03 remediation merged as PR #33 (merge commit `49bbd2b`);
RLC-01 closed with native Tauri IPC evidence; the exact-head
local suite and hosted CI (Verify & Package, MSRV 1.100.1,
Ubuntu fuzz smoke, GPU Qualification) passed; WASM runtime spot
checks executed (deep-hierarchy limit in Chromium —
`tests/ui/deep-hierarchy-runtime.spec.ts`; recovery replay in
WebView2 via the native kill/restart scenario). Rules 1–5 below
are adopted as binding review criteria for M03 work. Feature
implementation still requires explicit maintainer authorization.

## Current extensibility seams (verified in code)

- **Nodes:** `Node` enum with serde tag `kind` (`model.rs`); each
  variant carries a plain `id` + pose fields. Adding a variant is
  additive for new documents; old snapshots/journals never contain it.
- **Commands:** `EditorCommand` enum (`command.rs`), schema-versioned
  (`COMMAND_SCHEMA_VERSION`, JSON schema generated via xtask and
  drift-checked in CI). Inverse actions are a closed `InverseAction`
  enum replayed by `apply_inverse_actions`.
- **Document schema:** `CURRENT_DOCUMENT_SCHEMA_VERSION = 2` with an
  explicit `migrate_scene_value` v1→v2 precedent in `format.rs`;
  container `format_version` (currently 2) is distinct from scene
  schema version. v1 files still load (regression-tested).
- **Recovery:** journal records are version-tolerant by construction:
  replay re-executes recorded transactions through the same atomic
  applier, so new command variants require the reader to understand
  them before any writer emits them (forward-compat rule below).
- **Rendering:** CPU and GPU renderers consume the same scene graph;
  hit-testing lives in core (`model.rs` traversals) and must stay
  renderer-independent.
- **Tools/inspector:** tool state lives in the WASM engine
  (`ActiveTool`, gestures); inspector controls are per-node-kind
  sections in `InspectorPanel.tsx` with a shared commit-ref pattern.

## Design rules for M03 work

1. **Additive only.** New node/command/inverse variants are added;
   existing serialized forms never change meaning. Any semantic change
   to an existing variant requires a schema version bump + migration
   following the v1→v2 precedent, with fixtures for every prior
   version still loading byte-identically (semantics preserved).
2. **Journal replay is a hard compatibility surface.** A new writer
   must not emit a command variant that the _previous_ release's
   reader would be asked to replay from a mixed snapshot+journal pair
   produced across an upgrade — snapshot checkpoints always carry full
   state, so replay distance is bounded by checkpoint cadence, but the
   rule still applies: new variants ship only in releases whose
   readers understand them (they do, by construction) and old
   snapshots replay under new code via migration.
3. **Inverse completeness.** Every new mutation must produce inverse
   actions sufficient for exact undo/redo reconstruction (validated by
   the snapshot reconstruction proofs in PR4B). No-op detection (1.5e)
   applies to new commands automatically via candidate equality.
4. **Bounds travel with features.** Every new input (path point counts,
   text length, font size) gets explicit byte/count/magnitude limits
   at the command boundary, following the PR3A/S05 patterns, with
   adversarial fixtures. Node-count and depth limits are global.
5. **Determinism.** Shaping, flattening tolerances, and sampling are
   pure functions of stored data + pinned dependency versions;
   recovery replay must reproduce geometry bit-for-bit enough for
   snapshot reconstruction equality (existing proof machinery).

## Feature-area preparation

- **Paths:** new `Path` node variant holding a kurbo-compatible
  segment list serialized as data (moves/lines/quads/cubics + close).
  Stroke as first-class node fields (paint, width, cap, join, dash
  pattern) mirroring peniko `Brush`/`Stroke` concepts, stored in core
  f64. Fill reuses existing fill representation.
- **Bézier hit-testing:** core-side (kurbo `Shape` area/contains on
  flattened tolerance-bounded outlines for stroke hit zones); anchor/
  tangent editing as gesture state in the engine, committing via
  SetPath-style commands (new variant, rule 3 applies).
- **Pen input:** Pointer Events `getCoalescedEvents()` sampling in the
  TS layer, pressure → per-point width stored on the path; touch-action
  none on canvas (already the case). Sampling is input-only; stored
  points are the coalesced set verbatim for replay determinism.
- **Text:** `TextNode` with plain-text content + font reference
  (family/style/size/weight), shaping at render time via a shaping
  engine (rustybuzz-class) with a glyph cache keyed by
  (font, size, codepoint cluster); identical shaping results feed CPU
  and GPU renderers (parity by construction — same shaped runs).
  Font discovery/loading is a native capability (system fonts via a
  fontconfig-class crate on Windows present; fallback font pinned and
  documented). IME: hidden textarea proxy feeding composition events
  into engine text-edit state; caret/selection model lives in core
  (code-point offsets), rendering draws caret from the same model.
  Text metrics that affect layout must be computed from the shaping
  engine, never from canvas measureText (parity + replay rules).
- **Inspector/tools:** new node kinds register inspector sections via
  the existing per-kind dispatch; new tools register in the engine's
  `ActiveTool` + gesture enums and the TS tool definitions together
  (shortcut ownership rules from 5.3 apply: canvas-owned keys only
  when no interactive element is focused).

## Proposed M03 scope and dependency graph

- M03a (paths & pen): Path node + stroke + pen tool + anchor editing
  basics. Depends on: command/inverse additions, renderer path
  support in both backends, hit-testing.
- M03b (text): TextNode + shaping + IME/caret + inspector text
  controls. Depends on: font stack evaluation (licensing review per
  7.1 allowlist process), glyph cache, engine text-edit gesture.
- Explicitly out of M03 unless re-scoped: booleans, components,
  auto-layout, collaboration, format v4, public playground
  (all previously deferred in `docs/ROADMAP.md`).

## Entry gates (all must hold before M03 feature work starts)

1. Residual matrix: no open Tier A items (RLC-01 runtime qualification
   and the §6 blockers in `pre-m03-residual-matrix.md` closed or
   explicitly waived by the maintainer with the same rigor as M02.5).
   **Met** — RLC-01 closed with native evidence; no Tier A items open.
2. Integrated head green on the full verification suite (workspace,
   release, WASM runtime spot checks, NSIS install smoke).
   **Met** — local suite + hosted CI green at the merged head;
   deep-hierarchy runtime spot check passed; NSIS build + install
   smoke passed on identical production source.
3. This document's rules 1–5 accepted as review criteria for the
   first M03 PRs. **Met** — adopted 2026-12-11 (see Status above).

## Exit gates (M03 complete when)

- Paths/pen and text basics pass the acceptance tests below in both
  debug and release, browser and native;
- Recovery replay equivalence holds for documents mixing old (rect/
  frame/group) and new (path/text) nodes, including snapshots written
  by the previous release;
- CPU/GPU rendering parity spot-checks pass on mixed documents;
- Accessibility pass for new tools/text editing (keyboard-only
  operation; Narrator speech remains a human-qualification item).

## Acceptance tests to author with the features

- Round-trip: create path/text via commands → save → reload → byte-
  semantic equality; undo/redo exactness; snapshot reconstruction
  proof passes with new variants in history.
- Adversarial: oversized path point counts, degenerate curves,
  invalid font references, oversized text — all bounded rejections
  with state preservation (PR3A/3C patterns).
- Cross-version: v2 fixtures (rect/frame/group only) load and edit
  under M03 code unchanged; M03 documents opened by the previous
  release fail with the existing unsupported-newer-format error, not
  corruption.
