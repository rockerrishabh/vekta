# M03a implementation plan — shape primitives & appearance (v0.3.0-alpha.1)

Status: **approved with amendments 2026-12-15** (maintainer).
Baseline: `main@268cf21` (M02.9 closed, alpha.8 published).
Target: `v0.3.0-alpha.1`. Pen/text/booleans/gradients excluded.
Line/Arrow deferred beyond alpha.1. Frame stroke/radii deferred
beyond alpha.1.

Supersedes the M03a scope line in `m03-architecture-preparation.md`
(M03a = paths/pen there) per `phase0-ui-m03-specification.md` §8:
Phase 4 = M03a shapes+appearance, Phase 5 = M03b pen/paths,
Phase 6 = M03c text. Binding design rules 1–5 from the preparation
doc apply to every PR below. N14 remains FAIL of record under the
alpha.8-specific exception; historical RC attempt 3 remains
UNRESOLVED. Neither is reclassified by this milestone.

## Existing capabilities inventory (verified at baseline)

- Nodes: `Page/Frame/Group/Rect` only. Rect fill required
  `RgbaColor`; Frame fill `Option` + clip. No stroke, opacity, or
  corner-radius fields on any node.
- Scene schema v3 / container format v2, `migrate_scene_value`
  precedent, explicit newer-schema rejection in validation.
- Closed `EditorCommand`/`InverseAction` enums, atomic apply,
  candidate-equality no-op detection, snapshot reconstruction
  proofs, recovery work-meter accounting.
- Shared CPU/GPU scene rendering from one scene graph; box-based
  core hit-testing; pose-generic resize/rotate machinery
  (`set_node_local_pose`, OBB ops).
- Tools Select/Rectangle/Frame/Hand (`CreatingShape` drag gesture);
  dock V/H/F/R; inspector Transform + unified FillSection
  (preview-then-commit); kind-aware Layers tree.
- Appearance contract landed (PR #61): fill `#3B82F6` opaque,
  stroke none, opacity alpha 255, corner radius 0 — Rust-authoritative
  with frontend mirror + consistency tests.

## Architectural decisions

- **D1 Modules (no model.rs growth).** New geometry lives in a new
  cohesive core module `crates/vekta-core/src/shape.rs`: `StrokeSpec`,
  `EllipseNode`, `PolygonNode`, `StarNode`, `RectNode` (moved from
  `model.rs`, re-exported so `vekta_core::RectNode` is unchanged),
  `outline(node)`, rounded-geometry construction, and shape
  hit-testing. `model.rs` gains only the three `Node` variants and
  the RectNode appearance fields via the moved struct. No file-size
  baseline is raised for M03a; the module stays under the ratchet.
- **D2 Node/appearance representation.** Ellipse = bounds +
  rotation (circle is `width == height`). Appearance fields on
  Rect/Ellipse/Polygon/Star: `stroke: Option<StrokeSpec>`,
  `opacity: f64` (default 1.0), fill (`Option<RgbaColor>` on Rect
  from v4; already `Option` on Frame, not extended there).
  `corner_radii: [f64; 4]` (TL,TR,BR,BL) on Rect;
  `corner_radius: f64` scalar on Polygon/Star. Frame/Group/Page
  gain no appearance fields in alpha.1.
- **D3 Opacity.** Authoritative conversion: normalized opacity
  `1.0` ≡ alpha byte 255 (`DEFAULT_OPACITY_ALPHA`); conversion is
  `alpha = round(opacity × 255)` at paint/hit time only — stored
  fill/stroke alphas are never rewritten by opacity edits.
  Valid opacity range is finite `[0, 1]`; out-of-range authored
  values are rejected at command boundary and in document
  validation. Effective paint alpha =
  `(paint.a / 255) × opacity`, applied sequentially in paint order
  per node (Phase 0 §5.2 adopted definition; no group inheritance;
  documented divergence from offscreen group compositing).
- **D4 Schema v4.** `CURRENT_DOCUMENT_SCHEMA_VERSION` 3→4;
  container format stays v2. `migrate_scene_value`: scenes with
  `schema_version ≤ 3` gain defaults (stroke `None`, opacity 1.0,
  radii 0, rect fill `Some(old)`); scenes claiming v4 must carry
  the new keys per shape node — missing keys in v4 payloads are
  rejected, never silently repaired; invalid v4 _values_ are
  rejected by validation. Alpha.8 readers reject v4 via the
  existing `UnsupportedNewerFormat` path (verified against the
  tagged alpha.8 build in PR1, including a file containing new
  node variants).
- **D5 Command schema: retain v1.** Existing variant payloads are
  unchanged (new commands are additive variants; `SetFill` payload
  stays `RgbaColor`; widened `ClearFill` keeps its payload), so
  the strict-equality replay gate in `validate_recovery_records`
  remains valid for all historical journals/snapshots. Old readers
  reject new variants at deserialize (serde tagged enum) before
  any mutation. Any future change to an existing payload shape
  must bump the version with explicit migration — prohibited
  silently in this milestone.
- **D6 Explicit shape-parameter commands.** `SetPolygonSides`,
  `SetStarPoints`, `SetStarInnerRatio` as first-class commands
  (validation, no-op detection via candidate equality, inverses,
  work-meter charges), plus `CreateEllipse/CreatePolygon/CreateStar`,
  `SetStroke`, `SetOpacity`, `SetCornerRadii`.
- **D7 Stroke semantics.** Removal is `SetStroke { stroke: None }`
  (inverse restores prior spec). `StrokeSpec { color, width, cap,
  join, dashes }`: width finite `(0, 1e15]`; dashes ≤64 entries,
  each finite `(0, 1e15]`, even-length alternating on/off pattern
  starting on, positive total — zero/negative/NaN/odd-length and
  all-zero patterns rejected. Derived-work bounds: miter expansion
  is bounded by an explicit `miter_limit` (kurbo/peniko stroke
  settings pinned in `outline`/render conversion, never defaulted
  implicitly); tessellation tolerances are fixed module constants;
  dash generation work is bounded by outline perimeter ÷ min dash
  under the authored caps above, charged to the work meter.
- **D8 Rounded geometry (deterministic).** Rect corners: kurbo
  rounded-rect path with per-corner radii clamped to
  `[0, min(w,h)/2]` at the command boundary (stored values are
  clamped, not clamped at paint time). Polygon/star corners: at
  each vertex, trim points are placed along both adjacent edges
  at distance `r_i = min(r, edge_prev/2, edge_next/2)` and joined
  by a quadratic Bézier through the vertex — pure function of
  stored params, identical for convex polygon vertices and concave
  star inner vertices. Excessive authored radii are clamped by
  the same formula (never rejected for magnitude alone, never
  negative/NaN); degenerate zero width/height shapes reject at
  creation (existing `MIN_RECT_SIZE` policy) and resize keeps the
  clamp invariant.
- **D9 Bounds & hit-testing.** Geometry bounds = local pose box.
  Painted bounds = geometry bounds expanded by stroke extent
  (width/2 × miter bound) for stroked shapes. Hit test: fill
  shapes hit on filled outline (even when solo fill alpha is
  arbitrary); stroke-only shapes hit on stroke ring (distance to
  outline ≤ effective half-width × miter bound); dashed strokes
  hit only on dash segments; zero-opacity shapes are not hit on
  canvas but remain fully selectable/operable via Layers (and via
  keyboard tree navigation). Rotated shapes hit-test in local
  space (existing transform path). Selection outlines use painted
  bounds.
- **D10 Rendering parity is tested, not assumed.** Both backends
  consume the same core `outline()` paths, but CPU/GPU
  rasterization differs; acceptance is exact _semantic_ behaviour
  (same commands → same scene ops) plus pixel tests within
  documented tolerances per backend, not a parity-by-construction
  claim.
- **D11 Tools/UI.** `ActiveTool::{Ellipse, Polygon, Star}`;
  `CreatingShape` drag generalized (Shift = square/circle
  constraint); defaults: fill = engine default (= core
  `DEFAULT_RECT_FILL`), stroke none, polygon 6 sides, star 5
  points / inner ratio 0.5. Shortcuts: `E` = Ellipse (verified
  free); Polygon/Star dock buttons (shape-aware icons, tooltips,
  aria-labels following existing dock pattern). Inspector: shared
  Stroke, Corners, Opacity sections + shape-parameter fields,
  reusing FillSection preview-then-commit; mixed-value
  multi-select handling; Layers kind icons/names for new kinds.
  No dashboard/lifecycle/persistence redesign.

## PR sequence (dependency-ordered; each lands green and usable)

1. **PR1 core model + schema v4** (D1–D4, D7 bounds, D8–D9 core
   geometry): node structs, `StrokeSpec`, appearance fields,
   `outline()`, hit-testing, migration + malformed-v4 rejection,
   alpha.8-reader rejection verification (tagged worktree).
   Exhaustive-match adaptations in workspace crates are minimal
   and compile-only (new kinds render as nothing/hit as box until
   their slices land — no user-writable intermediate state: tools
   for new kinds do not exist yet).
2. **PR2 commands/inverses/metering** (D5–D6): create/shape-param/
   stroke/opacity/radii commands, generalized ClearFill, inverses,
   snapshot-reconstruction + journal-replay proofs, unknown-variant
   rejection evidence.
3. **PR3 rendering**: scene conversion via `outline()`, stroke
   painting, effective-alpha opacity, rounded corners; CPU/GPU
   semantic + pixel-tolerance tests.
4. **PR4 engine tools + dock**: creation gestures, Shift
   constraint, defaults, `E` shortcut, dock buttons/icons.
5. **PR5 inspector + Layers**: Stroke/Corners/Opacity/params
   sections, mixed-value handling, layer icons/names, theme
   consistency (light/dark token checks).
6. **PR6 interaction completeness**: resize/rotate/move/multi-select/
   clipboard/duplicate/group per new kind (pose-generic paths
   verified per kind), selection via Layers for invisible shapes.
7. **PR7 hardening**: sustained mixed-node editing (writer→reader
   invariant), recovery snapshot pruning with new kinds, adversarial
   fixtures at every new bound, clipboard cross-document.
8. **RC**: bump `0.3.0-alpha.1`, CHANGELOG/README, canonical
   `pnpm tauri build` (embedded assets verified), full native
   qualification 27/27 **including N14 without carried exception**,
   installed-app smoke, tag → draft verification. Tagging only on
   explicit maintainer approval.

## Compatibility tests (per format surface)

- Archives: v1/v2/v3 fixtures load with identical semantics
  (existing suites); v4 round-trip deterministic; v4 rejected by
  alpha.8 reader (actual tagged-build check, not simulation).
- Recovery snapshots/journals: v3 snapshots + journals replay
  under v4 code; mixed history (undo/redo stacks containing new
  kinds) reconstructs exactly; historical command encodings
  unchanged (existing payload fixtures replay byte-identically
  through the v1 gate).
- Clipboard/subtree payloads: pre-M03a payloads load; new-kind
  payloads round-trip; old readers reject new kinds at
  deserialize.
- Malformed v4: missing appearance keys, out-of-range params,
  invalid dashes/opacity/radii rejected with state preserved —
  never silently repaired.

## Acceptance criteria (milestone exit)

- Per kind (ellipse/circle, polygon, star, rounded rect): create →
  save → reload → undo/redo → recovery replay equality; CPU/GPU
  semantic parity + pixel-tolerance tests; hit-test matrix
  (filled, stroke-only, dashed, zero-opacity via Layers, rotated).
- Every D4/D7 bound has a rejection fixture with state
  preservation; stroke derived-work bounds are charged/tested.
- Inspector: every new control resolves exactly once on
  commit/cancel/reselect; mixed multi-select round-trips.
- Ratchet green with no new exceptions; required CI green on every
  PR; no existing assertion removed or weakened; M02.9 suites and
  evidence untouched.
- RC gate: full native 27/27 on the exact RC commit (N14 in scope,
  no carried exception) + installed-app smoke.

## Risks / unresolved decisions

- Alpha.8↔alpha.1 document incompatibility is one-way by design
  (v4 rejected by alpha.8); release notes must state it.
- Opacity sequential-paint divergence (D3) is documented behaviour,
  not a bug to fix in alpha.1.
- Reopened-dialog native automation remains environment-sensitive;
  shape creation native evidence relies on deterministic + browser
  coverage until the RC run.
