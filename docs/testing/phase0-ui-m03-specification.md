# Phase 0 — UI overhaul & expanded M03: consolidated specification

Status: **Phase 0 complete** (this document). Baseline:
`main` @ `5381c70` (qualified: PR #33 merged + Phase −1
dependency consolidation verified locally and hosted). Branch:
`feat/ui-overhaul-m03`. No M03 feature is implemented by this
document. Evidence baseline reused, not re-audited:
`pre-m03-reproduction-report.md`, `pre-m03-residual-matrix.md`,
`pre-m03-integration-manifest.md`, `native-qualification.md`.

## 1. Source audit summary (inspected 2026-12-11)

| Area      | Current state (verified)                                                                                                                                                                                                                                                                                                                                                                                                            |
| --------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Shell     | `EditorShell.tsx` (2,591 lines): header menubar (File/Edit/View/Object `<details>` menus), document title + revision counter + autosave/recovery/backend status, left tool strip (Select/Rectangle/Frame, 44px), left sidebar (PageBar + LayersPanel, resizable/collapsible, persisted widths), canvas, right InspectorPanel (1,491 lines), status error bar, dialogs (recovery, degraded, dirty-guard, file-conflict, retirement). |
| Canvas    | `EditorCanvas.tsx` (818 lines): Pointer-Events gestures with active-pointer guard, rulers, guides, DPR clamp [1,4], editing scopes, space pan, previews via core allowlist.                                                                                                                                                                                                                                                         |
| Inspector | Transform (X/Y/W/H/rotation), fill section (hex/alpha/color picker with preview-then-commit), alignment, page inspector (name/size/background/guides). No stroke/radius/opacity sections.                                                                                                                                                                                                                                           |
| Layers    | `LayersPanel.tsx` (617 lines): HTML5 DnD reorder/reparent (qualified), visibility/lock, inline rename, search, collapse recorded in prior phases. Keyboard tree nav + announcements incomplete (matrix 5.3 remainder).                                                                                                                                                                                                              |
| Pages     | `PageBar.tsx` (156 lines): add, switch, dbl-click rename, delete (min-page invariant), drag reorder. No duplicate, context menu, or keyboard navigation.                                                                                                                                                                                                                                                                            |
| Theming   | `index.css` already token-based (`@theme inline`, oklch tokens, `--radius`) but `:root` and `.dark` are **both dark** — no light theme. ~102 hard-coded `zinc-*` classes across shell/panels/canvas remain.                                                                                                                                                                                                                         |
| Model     | `model.rs` (1,416 lines): `Node` enum {Page, Frame, Group, Rect}; `PageNode { width, height, background, children, guides }` finite surface; `RectNode.fill: RgbaColor` required; Frame fill `Option`. `MAX_HIERARCHY_DEPTH = 256`, `MAX_GEOMETRY_MAGNITUDE = 1e15` (authored), global node/depth caps.                                                                                                                             |
| Commands  | `command.rs` (1,760 lines): closed `EditorCommand` + closed `InverseAction`; PR3A preflight, PR3C final validation at both atomic boundaries; snapshot reconstruction proofs.                                                                                                                                                                                                                                                       |
| Render    | Shared scene graph; CPU (`vello_cpu`) + GPU (`vello_gpu` 0.5.0 on wgpu 30) backends; forced-loss fallback qualified browser+native.                                                                                                                                                                                                                                                                                                 |
| Native    | Tauri storage/IPC, recovery generations, S13 authorization, S14 assets, degraded recovery — all qualified (native harness 26/26).                                                                                                                                                                                                                                                                                                   |
| Tests     | Core 82 + storage 39 (Rust), Playwright 31+1 skip, native harness 26, deep-hierarchy runtime spec.                                                                                                                                                                                                                                                                                                                                  |

## 2. Feature inventory

### 2.1 Already implemented (preserve)

Tools Select/Rectangle/Frame; pages (add/switch/rename/delete/
reorder); nested frames/groups; layer tree (search, DnD
reorder/reparent, visibility, lock, inline rename); transform
inspector with preview-then-commit; solid fill + opacity via
fill alpha; frame clip; align/distribute; marquee/snapping;
rulers/guides; pan/zoom (pointer-zoom, wheel); clipboard,
duplicate, group/ungroup; undo/redo; native open/save/save-as
with conflict fencing; autosave; crash recovery + degraded
recovery + evidence retirement; CPU/GPU + device-loss fallback;
resizable/collapsible persisted panels.

### 2.2 Implemented but requires redesign (Phase 1–2)

Vertical 3-button tool strip → floating grouped tool dock;
dark-only hard-coded zinc surfaces → tokenized light/dark/system
themes; header (developer revision counter/backend label
prominent) → compact header + diagnostics area; Pages panel
(adds duplicate/context-menu/keyboard nav); Layers panel polish
(kind icons, drop indicators, keyboard tree nav, announcements —
mechanism retained); Inspector organization → contextual shared
sections (alignment/appearance/shape/frame/page); finite page
rectangle as mandatory artboard → continuous canvas with frames
as bounded surfaces (Phase 2 decision below).

### 2.3 Requires new functionality

Hand tool (persistent; today pan is space-temporary + wheel);
shape tools Ellipse/Line/Arrow/Polygon/Star (Phase 4); Pen tool

- Bézier paths + vector editing (Phase 5); Text node/tool/
  shaping (Phase 6); stroke appearance (color/width/cap/join/dash)
  and corner radii on rect/frame (Phase 4); object opacity;
  frame preset catalog + preset creation (Phase 3); duplicate
  page (Phase 1.5); bring-forward/send-backward commands
  (Phase 7, may reuse ReparentNodes); zoom-to-selection/fit
  commands if absent (verify in Phase 2).

### 2.4 Explicitly deferred (unchanged)

AI, collaboration/cloud, Auto Layout, components/variants,
Vector Networks, booleans, prototyping, plugin marketplace,
Dev Mode, playground, 3D, Figma file compatibility, multiple
fills/effects/blend modes/image fills, gradients beyond a
separately-bounded assessment after solid+stroke (Phase 4).

## 3. Target workspace design

```
┌──────────────────────────────────────────────────────────┐
│ Vekta menu   Document title (rename)      Status  Zoom ⋯ │
├──────────────┬───────────────────────────┬───────────────┤
│ Pages        │        Canvas             │ Design        │
│ Layers       │   Frame A      Frame B    │ (contextual)  │
│              │                           │               │
│              │     [ floating tool dock ]│               │
└──────────────┴───────────────────────────┴───────────────┘
```

- **Header (compact):** existing menubar retained and restyled
  with tokens; editable document title; right side: save state,
  autosave toggle, recovery status (icon+tooltip), zoom %,
  diagnostics popover (revision, renderer/backend, recovery
  pending count, errors) replacing the prominent counters.
- **Left sidebar:** Pages section (collapsible) above Layers;
  widths persisted (existing mechanism), collapse retained.
- **Canvas:** continuous (Phase 2); rulers/guides retained.
- **Tool dock:** floating bottom-center, grouped families
  (Move, Hand when implemented, Frame, Shapes▾, Pen/Text when
  implemented). Only implemented tools are shown as enabled;
  families appear when their first member ships. Existing
  `aria-label`s ("Select Tool", "Rectangle Tool", "Frame Tool")
  and shortcuts (V/R/F) preserved for test compatibility.
- **Right inspector:** contextual sections per §5.4; shared
  section components (Transform, Alignment, Appearance/Fill,
  Stroke, Corners, Frame, Page).
- **Hide UI:** keyboard shortcut (verify free slot against
  existing bindings in Phase 1; candidate Ctrl+\ or Cmd+.) and
  View-menu toggle; panels unmount, canvas refills (DPR/resize
  path already qualified — re-verify with Playwright).
- **Native decorations retained** (no custom titlebar).

## 4. Page/canvas/frame ownership model — decision

**Decision: additive document schema v3 with explicit page
surface mode.** Rationale: preserves every existing document,
snapshot, and journal byte-semantics; no silent reinterpretation
(Rule 1); old readers reject v3 explicitly (Rule 2).

- `PageNode` gains `surface: PageSurface { LegacyBounded, Infinite }`
  with `#[serde(default)]` → `LegacyBounded`, so v2 scenes load
  unchanged and render identically (finite board).
- `width`/`height` are retained in both modes (no field removal):
  in `Infinite` mode they are semantically ignored by rendering,
  hit-testing bounds, and fit calculations; new infinite pages
  store `0 × 0` and validation permits zero dims **only** in
  `Infinite` mode (touchpoints to audit in Phase 2: page-bounds
  culling in renderers, fit-page, export bounds if any).
- `background` meaning splits by mode: Legacy = board fill (as
  today); Infinite = canvas background color (still stored page
  state → undo/recovery participate normally).
- New documents and UI-created pages default to `Infinite`;
  `CreatePage` command gains `surface` with serde default
  `LegacyBounded` so **recorded v2 journals replay identically**
  (old journals create legacy pages; UI passes Infinite explicitly).
- Scene `schema_version` 2→3 with the existing v1→v2 migration
  precedent (`migrate_scene_value`); archive container
  `format_version` stays 2 (structure unchanged). Downgrade:
  v3 files open in older builds fail with the existing
  unsupported-schema error — never silent reinterpretation.
- Explicit conversion (legacy page → infinite + artboard frame)
  is a later, user-initiated command if desired; not in Phase 2
  scope unless trivially safe via existing commands.
- Frames remain the bounded design surfaces in both modes;
  free-floating objects on infinite pages are ordinary page
  children (already supported by the model).
- **Migration coverage (required):** archives (container v2 / scene
  v3 path), recovery snapshots (`RecoverySnapshot` scene
  migration), historical commands (journal replay — commands stay
  schema v1; `CreatePage.surface` defaults to LegacyBounded so
  recorded v2 journals replay identically), inverse actions
  (additive variants in persisted history; older readers reject
  unknown variants explicitly), and clipboard payloads (subtree
  serialization reads v2 fields via serde defaults). New command
  variants do not bump `COMMAND_SCHEMA_VERSION` (strict-equality
  gate): additive variants are rejected explicitly by older
  readers at deserialize time, never silently ignored.
- **Zero-size audit (Phase 2 prerequisite):** before Infinite
  pages may store 0×0, audit every consumer of
  `PageNode.width/height` — document validation invariants,
  renderer culling/clipping bounds, fit-page/fit-content
  calculations, pointer hit-testing outside page bounds, and any
  export bounds — and update each to branch on `surface`.

Alternatives rejected: silent reinterpretation (violates Rule 1
and corrupts appearance); forced conversion of legacy boards to
frames on load (identifier/hierarchy churn, journal replay
hazards, appearance drift); estimator-based giant page dims
(violates bounded-allocation requirement).

## 5. Shared geometry & appearance (Phases 4–6 groundwork)

### 5.1 Shape representation

Rect/Frame/Group keep pose+bounds fields. New primitives store
**parameters**, and one core function
`outline(node) -> kurbo::Path` generates geometry deterministically
for renderers + hit-testing (CPU/GPU parity by construction):

- `EllipseNode { x, y, width, height, rotation_deg, fill, stroke, opacity, visible, locked }` — circle is width==height (Shift gesture).
- `LineNode { x, y, end_x, end_y, rotation_deg, stroke, opacity, arrow_start, arrow_end, visible, locked }` — **explicit local-space endpoints** (adopted refinement over corner-to-corner width/height: arbitrary directions and endpoint editing need no direction flags or negative-dimension normalization; rotation is about the start point). Bounds/hit-test include stroke expansion + arrowheads; Phase 4 defines resize semantics against the endpoints.
- `PolygonNode { sides: u32, corner_radius, … }`, range 3..=64 (explicit min/max; triangle is sides=3).
- `StarNode { points: u32, inner_ratio: f64 ∈ (0,1), corner_radius, … }`, points 2..=64 (reject outside before geometry construction).
- `PathNode { segments: Vec<PathSegment>, fill_rule: NonZero|EvenOdd, … }` with
  `PathSegment = MoveTo(Point) | LineTo(Point) | QuadTo(Point,Point) | CubicTo(Point,Point,Point) | Close`.
  Local f64 coordinates under the 1e15 authored-magnitude policy;
  caps: ≤10,000 segments/path and a document-total segment budget
  (accounted in §6) — exact numbers set in Phase 5 with adversarial
  fixtures, following PR3A patterns.
- Rounded rect: `corner_radii: [f64; 4]` (TL,TR,BR,BL) on RectNode
  (and FrameNode in Phase 4 if justified), clamped to
  `[0, min(w,h)/2]` at the command boundary; legacy default zeros
  preserve exact appearance.

### 5.2 Appearance

```rust
StrokeSpec { color: RgbaColor, width: f64, cap: Butt|Round|Square,
             join: Miter|Round|Bevel, dashes: Vec<f64> }
```

Additive node fields with serde defaults: `stroke: Option<StrokeSpec>`
(None = no stroke; dash list bounded, e.g. ≤64 entries, each finite
and ≤1e15, width in (0, 1e15] validated). Object `opacity: f64`
default 1.0, stored separately from fill alpha. **Compositing
definition (adopted):** effective fill alpha =
`(fill.a / 255) × opacity` and effective stroke alpha =
`(stroke.color.a / 255) × opacity`, composited in node paint
order; opacity is a per-node scalar on the node's own paint only —
it is **not** an offscreen group composite, and container
(frame/group) opacity does not inherit into children (documented
divergence from group-opacity editors; children keep their own
opacity values). Independent fill/stroke alpha multiplication is
therefore **not equivalent** to true object-level opacity:
overlapping fill and stroke regions composite sequentially against
the backdrop, whereas true object opacity renders the object
offscreen and blends once. Proper object compositing semantics
(offscreen pass for self-overlapping paint) are resolved during
Phase 4; no appearance implementation depends on the simplification
before then. Rect fill: migrate `fill: RgbaColor`
→ `fill: Option<RgbaColor>` **at schema v3** (v2 objects deserialize
to `Some`); None = fill disabled. Gradients: deferred assessment
after solid+stroke passes Phase 4 exit; not committed in Phase 4.

### 5.3 Commands & inverses (additive, closed enums grow)

New `EditorCommand`s: `CreateEllipse`, `CreateLine`, `CreatePolygon`,
`CreateStar`, `CreatePath`, `SetStroke`, `SetCornerRadii`,
`SetOpacity`, `DuplicatePage`, plus `CreatePage.surface`
(defaulting legacy for journal fidelity). Inverses reuse closed
primitives where semantics match (`DeleteSubtree`, `InsertSubtree`
snapshot restore, `SetFill`-family generalized to appearance
patches, `RestorePage` via subtree snapshot for duplicate-page).
Every new mutation must round-trip through snapshot reconstruction
proofs (Rule 3); no-op detection applies via candidate equality.

### 5.4 Inspector sections (shared components)

Identity (name, kind icon, lock/visibility) · Alignment ·
Transform (X/Y/W/H/rotation, aspect lock) · Appearance (opacity) ·
Fill (existing section, reused) · Stroke (new) · Corners ·
Shape-specific (sides/points/inner-ratio/arrowheads when shipped) ·
Frame (preset selector + clip, Phase 3) · Page (name, canvas
background, guides — no selection). Multi-selection shows mixed
values with shared edits. Preview-then-commit contract unchanged
(Phase 1 regression tests guard it).

## 6. Recovery accounting (Rule 4)

- Extend `doc_work_units`/meter charges: per-path-segment charge,
  per-text-byte and shaping-work charges (Phase 6), serialized
  payload sizes for new node kinds — so writer pruning (8M-unit
  target) and the 16M reader meter stay valid for documents
  mixing old and new nodes.
- Snapshot validation charges outline generation per parameterized
  shape (bounded by caps).
- New command handlers charge per affected node/segment like
  PR4B's accounting review (32/id base + volume terms).
- Adversarial fixtures per feature (oversized segments, degenerate
  curves, invalid star/polygon params, oversized text) following
  PR3A/PR3C patterns; writer-to-reader invariant proven by the
  existing sustained-editing machinery extended with new nodes.

## 7. Text stack evaluation (Phase 6 decision recorded now)

Candidates: **rustybuzz** (shaping; pure-Rust HarfBuzz port),
**fontdb** (system font discovery; native: OS font dirs; WASM:
manual font loading from bytes only), **skrifa** (metrics/outlines
if needed). Licensing to verify at adoption (expected
MIT/Apache-2.0 class; `cargo deny` gate applies). Font identity
policy: text stores family/style/weight **reference plus a
resolved-font fingerprint** (PostScript name + width/advance
checksum at save time if available); rendering resolves by
family with documented fallback chain; **no font embedding** in
v1 of text (no redistribution), so cross-machine pixel identity
is explicitly not claimed. Browser/WASM font data source (system
fonts unavailable): spike in Phase 6 prep — options are
frontend-supplied font bytes (user/system via Tauri dialog on
desktop; bundled OFL font on web) — decision recorded before
implementation. Shaping output (glyph ids + advances) feeds both
renderers identically; caret/selection computed from shaping
clusters (grapheme-aware), never JS UTF-16 indexes.

## 8. Dependency graph

```
Phase −1 (done) ─► Phase 0 (this doc) ─► Phase 1 UI overhaul
  └─► Phase 2 canvas/page semantics (needs schema v3 decision §4)
        └─► Phase 3 frame presets (needs Frame creation paths)
              └─► Phase 4 M03a shapes+appearance
                    ├─► Phase 5 M03b pen/paths (needs shared appearance+outline)
                    └─► Phase 6 M03c text (needs font spike; after 4+5 gates)
Phase 7 cross-cutting (interleaved), Phase 8 rules (continuous),
Phase 9 perf (per-phase measurements), Phase 10 qualification (per-phase + final)
```

## 9. Phased plan & measurable acceptance (summary)

Exact per-phase criteria are restated from the commissioning
spec; each phase exits only when its listed suites pass
(workspace debug+release, schemas, Playwright, native harness
subset/full as relevant, hosted CI on its PR):

- **Phase 1:** tokens/themes functional (light+dark+system,
  persisted, no zinc hard-codes in shell/panels), dock replaces
  strip (aria-labels preserved), header diagnostics, Pages/Layers
  polish incl. duplicate page (core command + inverse + recovery
  replay test), hide-UI shortcut, Playwright + native regression
  green, screenshots at 2 window sizes × 2 themes.
- **Phase 2:** schema v3 + migration fixtures (v1/v2 load
  byte-semantically; v3 rejected by old-reader fixture),
  infinite canvas pan/zoom/fit at DPR scales, legacy pages
  pixel-identical, per-page viewport restored.
- **Phase 3:** versioned preset catalog (single source, schema-
  checked), preset/custom creation, identity-preserving preset
  resize; resize child-semantics explicitly tested either way.
- **Phase 4:** per-shape acceptance list in §4.8 of the
  commission (creation→recovery→parity→malformed) for
  ellipse/line/arrow/polygon/star + rect radii/stroke/opacity.
- **Phase 5:** pen gestures, vector editing, bounded flattening,
  hit-testing suites; one-gesture-one-transaction undo proofs.
- **Phase 6:** font spike decision recorded; text node/tool/IME/
  shaping suites incl. combining/emoji/bidi; bounded caches;
  recovery independence from ambient fonts tested.
- **Phases 7–10:** continuous; final/native/browser qualification
  matrix per commission Phase 10, retained targeted items
  (S14 timed, S06 historical, lifecycle concurrency, human
  qualifications) reported honestly, never fabricated.

## 10. Decisions adopted (2026-12-11) & remaining open items

1. Schema v3 + `surface` mode (§4) — **approved** (LegacyBounded
   preserves existing appearance/behavior; new pages Infinite).
2. Rect `fill` → `Option` at v3 (§5.2) — **approved**.
3. Line representation — **decided: explicit local-space endpoints**
   (§5.1 refinement), subject to the source-grounded transform
   design in Phase 4.
4. Object-opacity compositing — **defined** in §5.2 (per-node scalar
   on own paint; no group-composite inheritance).
5. Migration coverage & zero-size audit — **required** (§4 bullets);
   deterministic recovery meter and writer-to-reader admission
   invariant retained unchanged.

Remaining open: font data strategy spike (Phase 6 prep) before
committing to rustybuzz/fontdb versions; deep-hierarchy UI test
costs ~2.7 min in CI Verify (acceptable today, revisit if Verify
exceeds budget).

## 11. Explicitly deferred

Per commission: AI, collaboration/cloud, Auto Layout, components,
Vector Networks, booleans, prototyping, plugins, Dev Mode,
playground, 3D, Figma file compatibility, paid infrastructure.
Cargo maintenance deferred items (default-members, release
LTO/strip, custom wasm profile) remain a separate post-merge
change; dev-profile optimization + grouping done in Phase −1.
