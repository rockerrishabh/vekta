# Pre-M03 reproduction report

Evidence from the reproduction spike (see the four-round grill decision
register). Classifications use the Round 3 taxonomy. Statuses: REPRODUCED,
SOURCE-CONFIRMED, NOT REPRODUCED, ALREADY FIXED, INCORRECT ASSERTION,
INCONCLUSIVE — TIMEBOX EXHAUSTED, ENVIRONMENT-BLOCKED, NOT RUN.

## Pilot (executed 2026-12-11)

Environment: AMD Ryzen 5 4600H, 15.4 GB RAM, Windows 11 Pro,
rustc 1.100.1 (local toolchain; declared MSRV is 1.94), commit `3b36bf3`.
Method: temporary integration-test harness
(`crates/vekta-core/tests/pre_m03_pilot_probe.rs`, removed after capture;
no production code was changed). Behavior probes ran under the default
test profile; timing probes ran `--release`.

### S01 — Unicode hex parser: REPRODUCED (P0)

Command:
`cargo test -p vekta-core --test pre_m03_pilot_probe s01_unicode_hex_parser_outcomes -- --exact --nocapture`

Controls behaved correctly: `#EF4444` parsed, `gggggg` and `12`
returned `Err(InvalidColor(..))`. All three malformed-Unicode inputs
panic (caught by the harness):

- `"€abc"` (6 bytes) → panic at `model.rs:205`: end byte index 2 is not
  a char boundary; it is inside '€' (bytes 0..3 of string)
- `"€€"` (6 bytes) → same panic at `model.rs:205`
- `"abc€"` (6 bytes) → panic at `model.rs:207`: end byte index 4 is not
  a char boundary

Root cause: branch selection by UTF-8 byte length, then fixed-offset
slicing. Fix is independent of all other probes; authorize as a focused
PR with regression tests for the inputs above plus invalid lengths and
non-hex ASCII.

### S04 — Guide ID collision via transaction: REPRODUCED (defect chain complete)

Command:
`cargo test -p vekta-core --test pre_m03_pilot_probe s04_guide_id_collision_transaction_outcome -- --exact --nocapture`

Observed chain, exactly as predicted from source:

1. Fixture rect created; document validates.
2. `CreateGuide` with `id` equal to the rect's `NodeId`:
   transaction returned `Ok(resulting_revision=2)`. Session revision
   advanced to 2 and the live document contains the colliding guide.
3. `session.document().validate()` →
   `Err(InvalidDocument("guide id ... duplicates another document id"))`.
4. `write_vekta_archive` of the probed document → same `Err`.

Conclusion: the transaction path commits a document the save path
rejects — an unsaveable dirty document with a recovery record already
produced. This is the concrete instance of the missing authoritative
validation boundary (Tier A, PR 3C scope).

### S08 — Clone / validate / apply timing: MEASURED (baseline established)

Command (release):
`cargo test --release -p vekta-core --test pre_m03_pilot_probe s08_clone_validate_apply_timing_1k_10k -- --exact --nocapture`
and the 100k variant filtered separately. Fixtures: flat rects on one
page, generated outside timed sections; 3 warm-up iterations each.

| Workload                              | n   | clone p50 / p95     | validate p50 / p95   | session apply (rename) p50 / p95 |
| ------------------------------------- | --- | ------------------- | -------------------- | -------------------------------- |
| 1,000 nodes                           | 100 | 0.124 ms / 0.194 ms | 0.601 ms / 0.885 ms  | 0.363 ms / 0.561 ms              |
| 10,000 nodes                          | 30  | 2.220 ms / 3.600 ms | 8.725 ms / 11.589 ms | 5.533 ms / 6.107 ms              |
| 99,999 rects + 1 page = 100,000 nodes | 5   | 32.1 ms / 34.1 ms   | 154.0 ms / 165.6 ms  | not measured                     |

Notes and caveats:

- `MAX_DOCUMENT_NODES` counts total nodes including pages: a fixture of
  100,000 rects + 1 page validates-rejects as exceeding the maximum.
  The boundary-valid fixture is 99,999 rects + 1 page.
- The 100k row is n=5; its "p95" is indicative only, not a robust tail
  estimate.
- Session apply today includes whole-document clone + command apply +
  session finalization, but no `validate()`. Projected Option A cost
  (session apply + one validate pass; sums of p95s, not a measured
  combined run) is ≈1.4 ms at 1k and ≈17.7 ms at 10k — inside the
  provisional 10 ms / 50 ms budgets on this hardware, with roughly 3×
  headroom at 10k. At the 100k boundary the projection is ≈200 ms
  against the provisional 250 ms stress target, unproven at n=5.
- `validate()` costs ~3–5× a clone at every size (it builds several
  hash structures). It is the dominant added cost of Option A and the
  first optimization target if budgets tighten.
- PR 3A preflight cost is not in these numbers; the combined
  preflight+apply+validate stack still requires measurement during
  Track A (Round 4 wound 1, partially discharged: clone/validate/apply
  components are now measured).

## Track A/B probes (executed 2026-12-11, baseline code `3b36bf3`)

Same environment as the pilot. Temporary harnesses in
`crates/vekta-core/tests/pre_m03_track_probe.rs`,
`crates/vekta-wasm/tests/pre_m03_track_probe.rs`, and
`src-tauri/tests/pre_m03_track_probe.rs` (all removed after capture; no
production code was changed on `main`).

### S02 — Revision overflow: REPRODUCED (debug panic / release wrap)

- Debug: forward apply at `u64::MAX` panics `attempt to add with
  overflow` at `command.rs:1239`; session state preserved (candidate
  clone discarded), `undo_depth` unchanged for the forward path.
- Debug undo at `u64::MAX`: panics at `command.rs:1292` **and consumes
  the undo entry** (`undo_depth` 1 → 0, `session.rs:567` pops before
  applying). REPRODUCED history-consumption coupling.
- Release: both paths wrap revision to `0` and commit `Ok` — a corrupt
  journal chain (base `MAX`, resulting `0`) rather than a panic.

### S03 — Hierarchy depth: REPRODUCED at every shape tested

- 256-deep insert: commits, `validate()` Ok (at-limit boundary works).
- 257-deep insert, reparent to combined depth 300, clipboard paste of a
  300-deep payload: all commit `Ok`, all fail `validate()` with
  "scene hierarchy exceeds the maximum depth of 256".
- Undo/redo replay the over-limit state; a recovery snapshot taken from
  it fails `RecoverySnapshot::validate()` — the session's own recovery
  data becomes unloadable.
- 10,000-deep `InsertSubtree`: process aborts `STATUS_STACK_OVERFLOW`
  (0xc00000fd) during apply in both debug and release test-thread
  stacks. The precise overflowing frame was not isolated (candidates:
  recursive view-state/render traversals downstream of apply); depth
  preflight prevents reaching any of them. S03d (insert+delete same
  txn) and S03e (clipboard copy) abort at the same insert stage, so
  their recursion sites (`command.rs:1331`, `clipboard.rs:459/474`)
  remain SOURCE-CONFIRMED, not runtime-isolated.

### S05 — Extreme geometry: REPRODUCED (refit variant)

Grouping rects at `1.7e308`/`0` and at `1.7e308`/`1.6e308` on a page
both stayed finite and valid (creation-time group framing avoids the
sum). The refit path reproduces: after setting both group children to
extreme local coordinates (`1.7e308`, then `1.6e308`), the second
commit succeeds with group `x=inf, y=NaN` and both children at
`NaN` coordinates; post-hoc `validate()` rejects it. Derived-geometry
corruption commits through the same missing validation boundary as S04.

### S06 — Multi-insert placement: REPRODUCED (exact audit numbers)

Paste into an origin group: first item at world x=−50 refits the group
origin to −50; second item (intended world x=60, precomputed as local
x=60 against the original frame) lands at world x=**10**. A control
fixture without an origin shift placed both items correctly, isolating
the deferred-refit coordinate-system change as the cause.

### S07 — Parent scans: MEASURED proxy; % attribution NOT MEASURED

`dedup_selected_roots` over all roots (release): 1k roots 4.1 ms;
10k roots 655.9 ms (debug: 8,177 ms). Copy-selection calls this first,
so selecting/copying a 10k-node document pays it directly. Attribution
as a percentage of ordinary-transaction time still requires
instrumentation; the pre-registered 20% trigger is neither confirmed
nor refuted by this proxy.

### S09 — Oversized nodes: REPRODUCED (missing bound at commit)

- `validate()` rejects a 100,001-node document immediately (count
  check, ~0 ms).
- A 100,001-node `InsertSubtree` payload **commits** in 168 ms
  (release); only post-hoc `validate()` rejects it.
- The previously reported `nodes-over` hang was NOT REPRODUCED in the
  shapes tested here (direct validate, oversized insert, replay
  fixtures below). The original probe shape is unknown; entry-heavy
  replay (S11) is the closest measured pathological shape.

### S10/S11 — Replay cost vs. current formula: MEASURED

`RecoverySnapshot::validate()` wall time (release), formula
`W = nodes × entries × 2` (cap 20,000,000):

| Fixture                                         | W          | validate()  |
| ----------------------------------------------- | ---------- | ----------- |
| R6 intermediate 5002 → final 2 nodes, 8 entries | 32         | 26.9 ms Ok  |
| R5 insert-5000 subtree + 5 renames              | 60,024     | 57.2 ms Ok  |
| R1 1k nodes × 1,000 entries                     | 2,000,000  | 793 ms Ok   |
| R2 10k nodes × 100 entries                      | 2,000,000  | 1,313 ms Ok |
| R3 100k nodes × 10 entries                      | 2,000,000  | 2,136 ms Ok |
| R1 at cap: 1k nodes × 10,000 entries            | 20,000,000 | 6,418 ms Ok |

Identical W values cost 0.79 s / 1.31 s / 2.14 s, and the formula's own
cap admits a 6.4 s replay — the proxy is not proportional to measured
work in either direction. Peak memory NOT MEASURED.

### S12 — Compatibility inventory: runtime-confirmed rows

Sample archive loads (40 nodes, title as expected). `validate()`
accepts: 1,000,000-char title, `revision = u64::MAX`, rect at
`x = 1.7e308` — confirming those rows are unbounded today, so any new
limits need the grandfather/read-only policies from the decision
register. Guide/nil-ID/ownership/cycle/depth rules are already
load-rejected (S04/S03 context).

### S17 — Inspector preview boundary: MEASURED (host engine) + SOURCE-CONFIRMED

Host-compiled `vekta-wasm` engine, release, 10k-node document:

- `render_cpu_rgba_snapshot`: 6.7 ms/frame baseline (no preview) vs
  9.2 ms/frame with a SetFill preview active (+38%, consistent with a
  whole-document clone per render). Revision/history invariant held in
  every probe.
- `CreatePage` accepted as a preview command (`Ok(true)`) — no
  allowlist at the entry point.
- Oversized vector: 200,000 commands / 21.4 MB JSON accepted in
  227 ms; the following render took 58.9 ms at 100 nodes (preview
  commands re-applied to a fresh clone per render).

Browser/WASM-target runtime: NOT RUN.

### S13 — Recovery authorization: SOURCE-CONFIRMED + storage-level runtime flow

A dirty snapshot whose `file_path` points outside any authorized set
flows through `RecoveryStore::check_pending_recovery()` into the
pending bundle unchanged, and a traversal-flavored path
(`../outside.vekta`) passes `RecoverySnapshot::validate()` (non-empty
check only). The authorize-on-inspect step itself
(`recovery_check_pending`, `lib.rs:525-527`) is source-confirmed; the
full IPC overwrite sequence was NOT RUN (needs a Tauri app harness).
Classification retained: provisional Tier A pending that demonstration.

### S14 — Asset staging crash windows: REPRODUCED

- Window A (`assets/` renamed to backup, crash before staging rename):
  `load_staged_assets` returns `Ok(empty)` while the backup copy
  exists — silent asset loss, reproduced.
- Window B (`assets/` present, `index.json` missing): loud `Err(Io
  NotFound)`.
- Window C (valid assets + leftover staging dir): loads correctly,
  staging ignored.
- Traversal digest: index key `../../outside.bin` caused a full read
  of the outside file before hash comparison (outcome
  `AssetIntegrityMismatch` proves the read occurred).

### S15 — Fault-injection coverage counts: EXECUTED

- Default `cargo test -p vekta-wasm -- --list`: zero
  `force_device_loss` tests (cfg-gated out).
- With `--features fault-injection`: exactly one test,
  `force_device_loss_without_gpu_backend_is_a_noop`, executed and
  passing — it asserts no-op behavior without a GPU backend and
  exercises no recovery logic on host.
- CI wiring (source-confirmed, not re-run here): ci.yml rebuilds the
  fault-injection WASM and runs the Playwright device-loss suite;
  ordinary cargo test never enables the feature.

### S16 — Production contamination (WASM level): EXECUTED; NSIS NOT RUN

- `pnpm run wasm:build:fault-injection`: `force_device_loss` present
  in generated `vekta_wasm.d.ts` and `vekta_wasm.js` (2 matches each).
- Subsequent `pnpm run wasm:build:release` over the same directory:
  0 matches; tracked `.d.ts` identical to HEAD. The release workflow
  runs the release build before packaging (source-confirmed), so the
  release pipeline is clean.
- Local `pnpm tauri build` never rebuilds WASM (`beforeBuildCommand`
  is only `pnpm build` in `tauri.conf.json`): a contaminated
  `src/wasm-pkg` on disk is bundled as-is. NSIS packaging itself:
  NOT RUN.

## Standing classifications after Track A/B

- REPRODUCED: S01, S02 (+history consumption), S03 depth commits and
  10k insert abort, S04, S05c, S06b, S09 commit-side bound, S14
  window A + read-before-verify.
- SOURCE-CONFIRMED: S03d/S03e recursion sites, S13 authorization step,
  S16 local-build leak path.
- MEASURED: S07 proxy, S08 components, S10/S11 replay costs, S17 host
  preview costs, S15 counts.
- NOT RUN: S03d/S03e isolated recursion, S07 % attribution, S13 full
  IPC exploit, S16 NSIS packaging, S17 browser runtime, all peak
  memory measurements.
- NOT REPRODUCED in tested shapes: S05 page-level grouping variants,
  S06 without origin shift, S09 "hang" shapes tested.

## PR 2 — Checked revision arithmetic and atomic undo/redo (S02 remediation)

- Branch: `fix/s02-revision-history-atomicity`, base `7491fa9`
  (code baseline `3b36bf3` + evidence commits). Implementation commit:
  `7d3ff9e`. Diff: 4 files, +315/−15 (production: `command.rs` 14 lines
  changed, `error.rs` +6, `session.rs` 41 lines changed; remainder is
  regression tests).
- Root cause: the only two revision increments in the workspace
  (`command.rs` apply/inverse paths) were unchecked `+= 1` — debug
  panicked on overflow, release wrapped to 0 and committed corrupt
  revision chains; and `EditorSession::undo/redo` popped history
  entries before applying, so any failure (including the new
  exhaustion error path) permanently consumed history.
- Selected policy (verified against load/save/snapshot/journal code):
  a document at `u64::MAX` remains validatable, loadable, and
  saveable (no revision bound in `Document::validate` or the archive
  writer), but every operation that must produce a new revision
  returns typed `CoreError::RevisionExhausted(u64::MAX)` before
  cloning or mutating state. No wrapping, saturating, or reset.
- History atomicity: undo/redo now peek-clone the entry, apply to a
  candidate, and transfer stacks only on success — mirroring the
  forward `apply_transaction` path, which already applied before
  pushing history. Rejection preserves document contents/revision,
  both stacks and their order, selection, active page, editing scope,
  saved checkpoint/dirty state, and emits no recovery record.
- Recovery compatibility: journal replay was already safe for valid
  records (`format.rs` checked `base+1 == resulting`; replay only
  ever steps to `resulting ≤ MAX`). Snapshot _validation_
  reconstruction was the hazard: it walked history backwards from the
  live revision and required `MAX + steps` headroom. Reconstruction
  now uses synthetic revisions (comparisons already ignored revision
  values), and the headroom rejection was removed; the validation
  ownership map remains independently reconstructed from child lists.
  No schema changes (`check-schemas` passes); wrapped journal records
  (`MAX → 0`) remain rejected.
- Regression coverage (8 tests in `core_tests.rs`): forward rejection
  at MAX with full state equality; MAX−1→MAX success then rejection;
  failed undo preserves entry/checkpoint/selection/page; failed redo
  at MAX (crafted snapshot fixture) preserves redo entry; MAX
  document validates and archive round-trips; snapshot validation +
  recovery with nonempty history at MAX; journal replay ending
  exactly at MAX plus wrapped-record rejection; rejected mutation
  preserves dirty state and emits no recovery record.
- Verification (executed): S02 tests pass in debug and release
  (36/36 `core_tests` both profiles); `cargo test --workspace
  --locked` all suites pass; `cargo clippy --workspace --all-targets
  --locked -- -D warnings` clean; `cargo fmt --all -- --check` clean;
  `xtask check-schemas` and `check-versions` pass;
  `cargo check -p vekta-wasm --target wasm32-unknown-unknown
  --locked` passes. Nothing skipped.
- Remaining limitations: PR 3C validation is deliberately not in this
  PR, so non-revision apply failures still rely on candidate-clone
  atomicity (state preserved, but invalid candidates can still commit
  — S03/S04/S05c class); complete replay atomicity and degraded
  recovery remain PR 4B/4C scope. A MAX-revision document has no
  in-place edit escape hatch; Save-As-to-new-identity recovery is a
  PR 4C design item, not implemented here.

## PR 3A — Bounded intermediate hierarchy safety; PR 3B — gate-triggered dedup map

- Branch: `fix/pr3a-intermediate-hierarchy-safety`, based on PR 2 head
  `8e4399a` (which sits on `7491fa9` / code baseline `3b36bf3`).
  Commits: `ba5a2ff` (PR 3A: `command.rs` +~186, `clipboard.rs` 33,
  tests +747), `6bd8af8` (PR 3B: `model.rs` + test). S01 branch
  preserved independently.
- Layer 1 preflight (exact candidate-state, checked arithmetic):
  node-capacity (`MAX_DOCUMENT_NODES` incl. pages) and resulting-depth
  (`MAX_HIERARCHY_DEPTH`, page = 0) checks at CreateRectangle,
  CreateFrame, CreatePage, CreateGroup (parent depth + group level +
  per-child subtree height), ReparentNodes (destination ancestry +
  per-root subtree height), and InsertSubtree (payload count +
  destination ancestry tracked through the existing iterative
  connectivity walk). Clipboard paste/duplication arrive as
  InsertSubtree batches and are covered at apply; redo goes through
  the same atomic path. Ancestor/subtree walks are iterative,
  visited-set cycle-safe, and bail as soon as the limit is provably
  exceeded. Checks run against the candidate, so multi-command
  cumulative effects are exact (no conservative overcounting): a
  valid-then-invalid transaction and a two-create aggregate overflow
  both roll back atomically with full session-state equality.
- Traversal classifications (§4): iterative+bounded already —
  `refit_ancestor_groups`, model ancestor walks, `validate()`,
  clipboard payload validation, InsertSubtree connectivity.
  Converted to iterative in this PR, ordering preserved —
  `delete_subtree_entries` (postorder inverse sequence),
  `collect_subtree_preorder`, `index_subtree_order` (preorder).
  Provably-bounded inputs (classification A: load-time validation +
  PR 3A mutation bounds + stepwise snapshot validation form the
  invariant chain) — recursive hit-test/marquee/group walks in
  `model.rs`, snap-target and group-scaling walks in `ops.rs`,
  layer-view construction in `session.rs`. Their depth-256 safety on
  the WASM stack is NOT RUN (host tests only).
- Undo restoration: inverse actions restore only structures that
  previously existed in bounded states, and snapshot validation
  re-validates stepwise; malformed historical forwards now hit the
  same preflight during replay (regression-tested).
- Performance (release, Ryzen 5 4600H, fixture construction excluded
  except where noted; medians/p95 of samples stated per row):
  ordinary rename/create at 1k: median 0.46–0.56 ms, p95 ≤1.44 ms
  (n=100); at 10k: median 9.7–11.5 ms, p95 ≤18.9 ms (n=30) — inside
  the provisional 10/50 ms budgets. Same-run create-vs-rename delta
  at 10k ≈ +0.2 ms (noise-level; cross-run S08 comparison shows ~2×
  machine variance, so only same-run deltas are claimed). Wide
  20,001-node insert into 10k: 84 ms median (n=5, includes fresh
  session + payload clone inside the timed closure). Deep-boundary
  create in a 10k doc: accepted under depth-255 median 65.0 ms (n=10)
  — exceeds the provisional ordinary budget for that pathological
  workload; the rejected under-256 path costs 17.6 ms median
  (preflight portion). The accepted-path excess is dominated by
  repeated `parent_of` scans across preflight + refit + selection
  walks (pre-existing architecture), not by the new checks alone.
  Oversized-payload rejection into 10k: 44.6 ms median (n=5, includes
  fresh-session and payload clones in the timed closure; pure
  preflight rejection is cheaper). Deep-chain rejection: 10.0 ms
  median (same inclusion note). Peak memory NOT MEASURED.
- PR 3B gate (§9): attribution measured by replica — production
  scan dedup at 9,999 roots: 610 ms median; derived-map replica
  (build + dedup): 3.9 ms median → parent scans ≈99.4% of dedup
  cost. Crossover between selection sizes 1 (scan 0.050 ms wins) and
  10 (map 0.28 ms wins). Trigger satisfied for the dedup scope:
  selections >16 now build one operation-local parent map in
  `dedup_selected_roots` (discarded on return; scan path retained
  below threshold). Post-fix production dedup at 10k roots: 3.9 ms
  median. The transaction-path parent walks (preflight/refit/
  selection, deep-create 65 ms) were not separately attributed, so
  the broader transaction-local index remains deferred — gate
  evidence covers dedup only. The 5,000-root reparent measurement
  (1,045 ms median) predates PR 3B; its dedup component now measures
  in the 3.9 ms class, full reparent re-measurement NOT RUN. Copy
  path `parent_page_of` scans remain a documented follow-up.
- Verification (executed on branch head): `core_tests` 53/53 in
  debug and release; `cargo test --workspace --locked` all suites
  pass; clippy workspace `-D warnings` clean; fmt clean; xtask
  schema/version checks pass; wasm32 target check passes. WASM
  runtime stack qualification NOT RUN (separate from host tests).
- Remaining limitations: PR 3C final validation not in this PR —
  derived-geometry corruption (S05c class: refit producing inf/NaN)
  can still commit; deep-create parent walks (65 ms pathological
  case) await a separately-attributed transaction-local index
  decision; clipboard copy `parent_page_of` scans remain; undo
  inverse-restoration relies on the snapshot stepwise-validation
  rationale above rather than its own preflight.

## PR 3C — Authoritative candidate validation (Layer 2)

- Branch: `fix/pr3c-authoritative-validation`, based on PR 3A/3B head
  `d0345c3`. Implementation commit: `a44fde3` (production: `command.rs`
  +12, `session.rs` 3 lines changed; tests +95).
- `apply_transaction_atomic` now runs full `Document::validate()` on
  the candidate after all commands and deferred refits, before the
  revision assignment; `apply_inverse_actions` validates its candidate
  before returning, so undo/redo crosses the same boundary (PR 2
  peek-transfer semantics preserve history when it fails). Snapshot
  reconstruction dropped its now-redundant explicit per-step validate
  (inverse application validates internally).
- Regression tests: S04 guide-collision transaction now rejected at
  commit with full state equality; S05c refit-to-non-finite second
  move rejected atomically (first extreme move still commits — its
  derived geometry is finite and valid).
- Measured end-to-end cost (release, Ryzen 5 4600H, same session-run
  methodology as S08; rename transactions, n=100 at 1k / n=30 at 10k):
  1k median 0.99 ms, p95 1.46 ms; 10k median 15.8 ms, p95 22.3 ms —
  inside the provisional 10/50 ms budgets. These are measured
  end-to-end values (preflight + apply + validate), not component
  sums. Snapshot validation at 10k×100 entries: 2,068 ms single run
  after de-duplication (2,823 ms before; 1,313 ms pre-PR3C) — the
  ~1.6× reconstruction increase is the inherent Layer-2 cost of
  validating every replayed candidate; recorded, not hidden.
- Verification (executed): `core_tests` 55/55 debug and release;
  `cargo test --workspace --locked` all suites pass; clippy workspace
  `-D warnings` clean; fmt clean; xtask schemas pass; wasm32 target
  check passes. WASM runtime stack qualification still NOT RUN.
- Remaining limitations: preview path (`apply_preview_commands`)
  remains transient/unvalidated by design (separate S17 boundary);
  validate() itself is O(N) with several hash allocations per commit
  (the known optimization target if budgets tighten — PR 3B-style
  operation-local maps for validation are a future, separately gated
  change); deep-create parent-walk costs from PR 3A measurements are
  unchanged by this PR.

## S06 — Multi-insert placement (fix commit `0b5296f`)

- Branch: `fix/s06-multi-insert-placement`, from PR 3C head `dbaf0be`.
  Production diff: 12 lines in `command.rs` (plus tests).
- Root cause: `build_paste_commands`/`build_duplicate_commands`
  precompute every inserted root's local pose against the
  pre-transaction destination frame, but `apply_transaction_atomic`
  drained deferred group refits _before each InsertSubtree_. The
  first insert into an expanding group triggered a refit that shifted
  the group origin; later inserts landed in the old basis
  (reproduced: intended world x=60 → actual x=10 after an x=−50
  first item shifted the origin).
- Coordinate contract (now documented at the drain site):
  InsertSubtree root poses are expressed in the destination parent's
  local frame at that command's execution point in the candidate.
  Deferred refits do not drain between inserts, so a paste/duplication
  batch shares one destination basis and refits once at transaction
  end (world-preserving). Commands that read destination bounds or
  transforms — CreateGroup, Ungroup, ReparentNodes, DeleteNodes —
  still drain first and observe refitted intermediate state; inline
  refits inside create/move handlers are unchanged. Intervening
  origin-shifting refits from such dependent commands establish a new
  basis for subsequent commands (sequential-execution semantics).
- Compatibility: single inserts are unaffected (end-of-transaction
  refit always preserved their world pose). Historical journals
  replay deterministically under the new rule; a historical
  multi-insert batch that was corrupted live now replays to its
  originally intended positions — the divergence is the fix.
  Snapshots taken after a historical paste remain authoritative
  as-is. Inverse construction is unchanged in kind (refit inverses
  now append once at end instead of between inserts; undo/redo
  equivalence is regression-tested).
- Regressions (9 tests, world-space assertions with independently
  derived expected translations, tolerance 1e-6): exact 60→10
  fixture; positive/both-axis expansion with group-bounds checks;
  rotated destination group (existing sibling stationary); nested
  groups with ancestor expansion; multi-object duplication offsets;
  indexed insertion order + worlds; mixed insert/move/insert single
  basis; undo/redo + journal-replay equivalence (full document
  equality); invalid final insert preserves complete session state.

## S05 — Supported-range geometry policy (commit `e57d2bf`)

- `MAX_GEOMETRY_MAGNITUDE = 1.0e15` (`model.rs`, exported). Derivation:
  core math is f64; renderer encoding narrows to f32 (max ≈3.4e38)
  inside vello/peniko during transform composition, where sums and
  pairwise products of authored values occur. At 1e15 authored
  magnitudes, intermediates stay ≤ ~1e30 (products) / ~3e15 (spans),
  far below the f32 ceiling, so authored geometry cannot overflow to
  inf/NaN at encode time. The bound prevents corruption; it does not
  guarantee f32 pixel precision, which degrades at far smaller
  magnitudes regardless (pre-existing renderer behavior, unchanged).
- Enforcement points (authored/new geometry only): the shared
  `validate_rect_geometry` input check — covering CreateRectangle,
  CreateFrame, CreatePage, ResizePage, SetRectGeometry,
  SetNodeTransform, MoveNodes _resulting_ poses, and InsertSubtree
  payload poses — plus derived group-frame bounds at CreateGroup
  (positions ≤ bound; spans ≤ 4× bound, covering two bounded
  positions + bounded size + rotation diagonal headroom).
- Compatibility: persisted-document validation (`validate()`)
  deliberately remains finite-only. Legacy documents with extreme
  finite geometry (e.g. x=1.7e308) still load, validate, save, and
  archive round-trip (regression-tested); editing them to new
  extreme values, or grouping them into extreme derived frames, is
  rejected. No silent clamping anywhere. PR 3C's non-finite
  rejection remains as the safety net for derived results from
  bounded inputs (scale-ratio overflow etc.).
- Note: the PR 3C extreme-refit regression now asserts rejection at
  the input boundary (the authored 1.7e308/1.6e308 moves) instead of
  at final validation — same fixture, earlier layer.

## Performance carry-over (unchanged concerns, recorded per instruction)

- The 65 ms deep-boundary create measurement (PR 3A ledger) remains
  an open performance concern: accepted-path cost is dominated by
  repeated `parent_of` scans across preflight + refit + selection
  walks. PR 3B dedup evidence does not authorize a broader
  transaction-local index; that requires its own attribution.
- The 10k×100 snapshot reconstruction workload (2.07 s single run
  post-PR3C) carries into PR 4B replay metering; no safety check was
  weakened to recover the earlier timing.

## Integration manifest

Linear stack (each branch based on its predecessor; review in order):

| Order | Branch                                   | Head        | Contents                                  |
| ----- | ---------------------------------------- | ----------- | ----------------------------------------- |
| —     | `main`                                   | `7491fa9`   | Evidence commits `86d10fe`, `7491fa9`     |
| 1     | `fix/s02-revision-history-atomicity`     | `8e4399a`   | PR2 `7d3ff9e` + ledger                    |
| 2     | `fix/pr3a-intermediate-hierarchy-safety` | `d0345c3`   | PR3A `ba5a2ff`, PR3B `6bd8af8`, ledger    |
| 3     | `fix/pr3c-authoritative-validation`      | `dbaf0be`   | PR3C `a44fde3` + ledger                   |
| 4     | `fix/s06-multi-insert-placement`         | this commit | S06 `0b5296f`, S05 `e57d2bf`, this ledger |

Independent (NOT an ancestor of the stack — integrate explicitly,
do not omit): `fix/s01-unicode-hex-panic` at `8e48877` (fix + its
`core_tests.rs` regression test, inserted near the top of that file;
the stack appends tests at the end, so textual conflict risk is low
but must be checked at integration).

## Verification for S06/S05 (executed on branch head)

- `core_tests` 67/67 in debug and release (9 S06 + 3 S05 included).
- `cargo test --workspace --locked`: all suites pass.
- `cargo clippy --workspace --all-targets --locked -- -D warnings`:
  clean. `cargo fmt --all -- --check`: clean.
- `xtask check-schemas` / `check-versions`: pass.
- `cargo check -p vekta-wasm --target wasm32-unknown-unknown
  --locked`: passes. WASM _runtime_ qualification still NOT RUN;
  wasm32 compilation is not stack-safety evidence.
- Remaining Tier A items after this stack: S13 (provisional),
  S14, S17, S16 local-build leak, PR 4B replay metering/atomicity,
  PR 4C degraded recovery (design-gated). M03 remains NOT READY.

## PR 4B — Deterministic replay metering and atomicity (`39a0b86`, seeds `9072c97`)

- Branch: `fix/pr4b-bounded-atomic-recovery-replay` from `045d890`.
- Meter contract: `RecoveryWorkMeter` (limit 16,000,000 units,
  fail-closed `checked_add`, failed charges consume nothing, overflow
  is exhaustion — never acceptance). Charging points: journal parse
  bytes at 1/16 unit per byte; record validation 2/record + 4/command
  - 2/InsertSubtree-node; snapshot validation = initial document pass
    (nodes+edges+guides) + per-history-entry reservation (4× snapshot
    units + command/payload/inverse work, charged in the metadata loop
    before replay) + per-step growth delta (2× candidate units above
    snapshot scale) during inverse/forward/redo reconstruction; journal
    replay = candidate-clone admission (session work units) + per-record
    reservation (2× initial units + selection size) + growth delta.
    Hard caps (bytes, records, commands, nodes, depth) retained
    independently. One cumulative meter spans snapshot validation +
    journal replay within `from_recovery`; standalone
    `validate()`/`replay_recovery_records` create their own.
- Calibration (release, Ryzen 5 4600H, deterministic units):
  R1 (1k×1000) consumed 8,002,999 in 1.24–1.32 s (×3 identical);
  R2 (10k×100) 8,020,099 in 2.12 s (×2; metering overhead vs PR3C's
  2.07 s single run is within run variance); R3 (100k×10) 8,200,009
  in 3.79 s (×1); R1-cap (1k×10,000) now **rejected in 0.8 ms** at
  consumed 15,995,998 during the metadata loop (was: admitted,
  6.4 s validate under the old formula). The budget is a work bound,
  not a wall-clock guarantee; identical data accepts/rejects
  identically on any hardware (debug/release determinism asserted in
  tests).
- Atomicity: `replay_recovery_records` now applies to an isolated
  candidate session clone and commits only on full success (record
  validation, execution, revision continuity, budget, PR3C candidate
  validation). `from_recovery` replays into its disposable new
  session under the same cumulative meter (failure returns no
  session). Regression-tested complete-state preservation for:
  invalid final record after a good prefix, failed Undo record,
  and budget exhaustion mid-replay. Duplicate idempotence and
  conflict rejection retained (existing suites).
- Error taxonomy: new typed `CoreError::RecoveryBudgetExhausted`
  (distinct from corruption `RecoveryError`, revision-chain errors,
  and PR2 `RevisionExhausted`), preserved through
  `StorageError::Core` and WASM stringification. Native storage no
  longer quarantines budget-exhausted evidence (valid but
  over-budget data stays in place, byte-identical, deterministically
  re-reported; storage regression test added). Corrupt data keeps
  the existing quarantine behavior.
- Duplicate work (documented, retained): native `load_bundle_for_doc`
  validates+replays via `from_recovery`, then the WASM restore path
  parses and `from_recovery`s again. Both boundaries consume
  untrusted on-disk/transport data independently, so the duplicate
  is retained as defense; eliminating it requires an API redesign
  and is not done here.
- **Writer/reader blocker (explicit, §7):** ordinary editing grows
  the snapshot undo stack without bound (no pruning at checkpoint;
  journal compaction trims the journal, not snapshot history). At
  a 1k-node document, ~2,000 history entries exceed the 16M-unit
  reservation budget, i.e. a session the current writer can produce
  becomes a snapshot the reader rejects. This needs a bounded
  lifecycle policy (checkpoint history pruning/segmentation or a
  measured budget revision) **before M03**; PR 4B deliberately does
  not silently discard history or raise the limit to fit. PR 4C's
  degraded snapshot-only path is the user-visible mitigation and
  remains design-gated.
- Fuzz: seeds `seed-snapshot-history.json` (1,877 B) and
  `seed-journal-history.jsonl` (972 B) added to
  `fuzz/corpus/document_parsers/` (generated from a real session
  through public APIs). Local smoke run ENVIRONMENT-BLOCKED:
  Windows ASan runtime DLL not found (`STATUS_DLL_NOT_FOUND`) even
  with nightly sysroot on PATH; the Ubuntu CI fuzz-smoke job is the
  executing environment. Seeds are exercised there as corpus inputs.
- Verification (executed): `core_tests` 74/74 debug and release;
  `cargo test --workspace --locked` all suites pass (incl. new
  storage evidence test); clippy workspace `-D warnings` clean;
  fmt clean; xtask schemas pass; wasm32 check passes. WASM runtime
  recovery qualification NOT RUN.
- Carry-forwards retained in ledger: S06 historical
  checkpoint/journal geometry verification; S05 legacy-extreme
  renderer handling (derived magnitudes now bounded at authored
  paths; legacy persisted extremes remain loadable by design).
- Manifest update: stack order now main (`7491fa9`) → S02
  (`8e4399a`) → PR3A/3B (`d0345c3`) → PR3C (`dbaf0be`) → S06/S05
  (`045d890`) → PR4B (`39a0b86` + seeds `9072c97` + this entry).
  S01 (`8e48877`) remains independent, not an ancestor.
- Remaining Tier A after PR4B: S13 (provisional), S14, S17, S16
  local-build leak, writer/reader lifecycle policy (above), PR 4C
  degraded recovery (design-gated). M03 remains NOT READY.

## S13 — Recovery authorization (`0f95ef1`)

- `recovery_check_pending` no longer inserts the snapshot's historical
  `file_path` into the authorized-path set. Audit of all insertion
  sites: open dialog, save dialog, and post-save re-authorization of an
  already-verified path remain the only grants; save/open/reload verify
  as before; canonicalization + `.vekta` extension checks unchanged.
- Frontend separates informational from authorized paths: recovered
  documents start with no save target (file autosave cannot target the
  historical path; crash-recovery journaling unaffected), manual save
  on access-denied falls back to the native dialog exactly once, and
  snapshot/checkpoint metadata keeps the historical path for display.
- Native unit tests: dialog-granted path verifies; metadata-only path
  rejected; extension enforced on both grant and verify. End-to-end
  IPC actor reachability: NOT RUN (requires a running Tauri/WebView2
  harness) — recorded as such, per boundary-vs-evidence distinction.
  Frontend typecheck/lint/format clean.

## S14 — Asset staging crash consistency (`3aaceca`)

- State machine (documented in code): loader resolves current →
  newest valid backup → adopts newest valid completed staging →
  explicit error if any generation exists but none validates →
  legitimately empty only when nothing was ever staged. Empty staging
  swaps through backup like the non-empty path; stale generations are
  cleaned only after successful activation. Directory renames are
  atomic on-volume; power-loss durability of contents on Windows is
  explicitly not claimed.
- Validation before payload access: canonical lowercase 64-hex digest
  keys (traversal/non-canonical rejected before any path join),
  bounded index read (16 MiB), per-asset bound (128 MiB), aggregate
  bound (128 MiB), manifest sha/size agreement, regular-file-only
  (symlink/junction rejected).
- 9 fault-state storage tests pass (missing-current+backup recovery —
  the previously silent-empty window — corrupt backup/staging
  adoption, explicit error when expected assets are unrecoverable,
  traversal/uppercase digests, oversized index, aggregate budget,
  missing payload, incomplete staging, symlink, retirement). States
  are constructed filesystem snapshots of each interruption point;
  process-kill fault injection itself is NOT RUN.

## PR 4C design gate + RLC-01 registration (this commit)

- Design: `docs/testing/pr4c-degraded-recovery-design.md` — scene vs
  history validation split, fresh-identity flow into a new recovery
  generation with verified asset transfer and no inherited
  authorization, mandatory Save As, hash-verified original-evidence
  retirement only after independent durability + explicit user
  confirmation, and the full acceptance-test list. No implementation.
- **RLC-01 (P0/Tier A, PR 4D):** normal editing can grow snapshot
  history past the reader's replay budget (~2,000 entries at 1k
  nodes). PR 4C does not close it. Options compared in the design
  doc §8 (bounded retention at checkpoint recommended as the PR 4D
  direction, with a long-running-editing invariant test); simply
  raising the budget is rejected without measured justification.
- Manifest: stack now main (`7491fa9`) → S02 (`8e4399a`) → PR3A/3B
  (`d0345c3`) → PR3C (`dbaf0be`) → S06/S05 (`045d890`) → PR4B
  (`9096929`) → S13 (`0f95ef1`) → S14 (`3aaceca`) → PR4C design gate
  (this commit). S01 (`8e48877`) remains independent.
- Remaining Tier A: RLC-01/PR4D, PR 4C implementation, S17 preview
  boundary, S16 local-build WASM leak, Ubuntu fuzz execution, WASM
  runtime qualifications. M03 remains NOT READY.

## PR 4C implementation (`afb01b8` backend, `f80397c` frontend)

- Scene/history split in core: `validate_scene[_with_meter]` (identity +
  document invariants, no history) vs history reconstruction;
  `degraded_eligibility()` classifies intact / budget / history-invalid
  without invoking full-history validation as the eligibility gate.
- `degraded_snapshot(new_id)`: fresh identity, revision restarts at 0
  (monotonic within the new identity even from an exhausted original —
  tested editable after MAX), empty stacks, `file_path=None`,
  `saved_undo_depth=None` (dirty until explicit save), node/page/guide
  ids preserved.
- Native prep in `load_bundle_for_doc`: scene-invalid → existing
  corrupt path (never eligible); history/journal failure with valid
  scene → verified S14 asset load, stage under fresh id, rewritten
  snapshot written (no activation at prep time, so declining leaves
  only an inert orphan, cleaned on next prep via marker file).
  Original evidence byte-identical throughout (tested).
- Retirement: `retire_original_evidence` requires a fully-valid durable
  checkpoint under the new id AND byte-identical original snapshot
  (SHA-256 checked immediately before removal); frontend prompts only
  after first successful save, with explicit Keep/Remove choice.
- Tests: core eligibility/transform (scene-invalid, budget, corrupt
  history, intact, MAX→editable fresh identity); storage prep/orphan
  cleanup/scene-invalid quarantine/retirement refusals+success.
  Two pre-PR4C tests updated to the new contract (invalid history and
  over-budget now yield degraded bundles). Frontend dialog/retirement
  prompt: typecheck/lint only — Playwright runtime NOT RUN.

## PR 4D — RLC-01 bounded recovery lifecycle (`6fb24de` core, `ab0db86` frontend)

- Persisted-history pruning at snapshot capture (`to_recovery_snapshot`):
  oldest undo first (then redo) until reservation ≤ **8M units** (half
  the reader budget reserved for subsequent journal replay — filling to
  the full limit was caught by test and corrected). Live stacks
  untouched; `saved_undo_depth` shifts by the dropped count or becomes
  `None` when the saved position itself is pruned (never manufactured).
- Journal dependency: retained tail is exactly what post-checkpoint
  Undo/Redo replay consumes first; frontend tracks acked depths +
  checkpoint baselines (parsed from exported snapshots) and forces an
  ungated checkpoint at the drained-queue safe point when a flushed
  batch crosses the retained boundary. Residual window: a crash
  between journal append sync and that forced checkpoint can still
  strand an out-of-boundary Undo record — replay then fails atomically
  and PR 4C degraded recovery applies with disclosure; no silent loss.
- Sustained-editing evidence (release-profile equivalence class,
  debug-measured 70s/41s): 500-node doc, 8,000 then 14,000 real
  transactions — captured snapshots validate within budget at exactly
  the computed retained counts, saved checkpoint reachable iff not
  pruned away, restored latest document identical, journal Undo
  replay succeeds within retained depth and fails beyond it.
- RLC-01 status: **implemented and core/storage-verified; frontend
  boundary forcing NOT RUN end-to-end** (no Playwright execution in
  this environment for the undo-crossing flow). RLC-01 therefore
  remains open as a qualification item until that runtime test exists,
  even though the writer→reader invariant now holds by construction
  on the checkpoint path. PR 4C alone was never treated as closure.

## S17 — Preview hardening (`5cd034c`)

- Byte cap 16 MiB checked before parsing; command cap 256; allowlist
  exactly {SetNodeTransform, SetFill, ClearFill, ResizePage} with
  identifier existence and finite/min-size/magnitude geometry checks —
  all in core `ops::validate_preview_commands` (typed errors; WASM
  maps to JS). Reproduced fixtures now reject: 200k-command/21.4MB
  payload (byte cap), CreatePage-as-preview (allowlist). Valid
  previews unchanged (fill transient, transform incl. scaled-group
  children, revision/history untouched); selection change already
  cleared stale previews (verified). No clone optimization: measured
  host overhead (+~38% frame at 10k, ~9.2ms total) stays in frame
  budget; browser runtime NOT RUN.
- Note: `JsValue::from_str` panics on non-wasm32 hosts, so rejection
  coverage lives at the core boundary; WASM-entry tests assert Ok
  paths only. One test initially failed on selection-overlay
  rendering differences — fixture corrected to hold selection constant.

## S16 — Production WASM isolation (`5dc6697`)

- Fault-injection builds now target the separate gitignored
  `src/wasm-pkg-fault-injection/`; CI stages it over `src/wasm-pkg`
  only for the UI suite, then rebuilds production WASM and hard-fails
  on any `force_device_loss` in production `.d.ts`/`.js` (same assert
  in the release workflow). `tauri.conf.json` `beforeBuildCommand`
  now rebuilds release WASM first, closing the local `pnpm tauri
  build` contamination path. Frontend triggers gated behind
  `VITE_FAULT_INJECTION=1` (set only by CI staging).
- Local verification executed: clean release build → 0 exports;
  FI build → exports only in separate dir (prod untouched 0);
  simulated contamination copy → release rebuild → 0; production
  frontend build → 0 hits in JS+WASM (FI-mode build → triggers
  present, proving the gate); `pnpm tauri build --bundles nsis`
  succeeded through the new beforeBuildCommand; app binary and
  installer byte scans find 0 `force_device_loss` (installer scan is
  weak evidence — compressed payload — app-binary/dist scans are the
  strong ones). NSIS install + launch smoke: NOT RUN.

## Final manifest (stack order for integration)

main (`7491fa9`) → S02 (`8e4399a`) → PR3A/3B (`d0345c3`) → PR3C
(`dbaf0be`) → S06/S05 (`045d890`) → PR4B (`9096929`) → S13
(`0f95ef1`) → S14 (`3aaceca`) → PR4C design (`b446e86`) → PR4C impl
(`f80397c`) → PR4D (`ab0db86`) → S17 (`5cd034c`) → S16 (`5dc6697`) →
this ledger. **S01 (`8e48877`) remains independent and must be
integrated explicitly.**

## Outstanding qualifications (unchanged truth)

Ubuntu CI fuzz execution; WASM runtime stack + recovery
qualification; S13 end-to-end IPC; S14 process-kill interruption;
S05 legacy-extreme renderer handling; S06 historical
checkpoint/journal geometry; PR4B accounting coverage review;
peak-memory measurements; frontend boundary-forcing runtime test
(RLC-01 closure); NSIS install/launch smoke; S01 integration.
M03 remains NOT READY.

## PR4D.1 / PR4C review / PR4B accounting review / integration (final)

- PR4D.1 (`ca374c5`): checkpoint-before-crossing-append closes the
  append→compact window by construction (crossing batches are covered
  by a fresh checkpoint and acked locally; failed checkpointing aborts
  admission with records unacked). Storage protocol test proves
  checkpoint-first recovery reproduces the live document and that
  crossing without checkpointing degrades via PR4C instead of silently
  losing acknowledged edits; failed checkpoint replacement preserves
  prior snapshot+journal bytes. Frontend runtime/UI qualification of
  the forcing flow remains NOT RUN (no Tauri-driver harness), so
  RLC-01 stays open as a qualification item despite the construction.
- PR4C safety review regressions (`86809b0`): active orphan prep is
  never cleaned (marker + active-meta guards); asset transfer is
  doc-id scoped (never borrows another document's set) and corrupt
  required assets abort preparation with evidence preserved
  (quarantined byte-identical). Format limitation recorded: snapshot
  ↔ asset binding is doc-id directory scoping (no per-snapshot asset
  manifest in the format).
- PR4B accounting review (`d9cfc44`): per-node-id charges (32/id) for
  SetFill/ClearFill/Move/Delete/Reparent handlers whose ancestor and
  world-transform walks the base charge understated; exact-charge
  tests unchanged for single-id paths. Residual amplification
  (ancestor scans scaling with document size × depth per id) is
  bounded by snapshot-scale reservations and the local-trust model
  for recovery files; peak memory NOT MEASURED (no measurement dep
  added). Budget limit unchanged (16M) — calibration stands.
- Runtime qualifications executed this session: headed-Chromium
  forced GPU device-loss PASSED (real adapter; headless correctly
  skips, and the S15 CI job hard-fails on skip); legacy extreme
  geometry (1.7e308) loads, CPU-renders, and round-trips unclamped
  (GPU path NOT RUN); NSIS install → launch (window "Untitled -
  Vekta" verified; graceful close intercepted by close guard,
  force-killed after timeout) → uninstall clean (dir removed).
  Tauri/WebView2 IPC automation (S13 E2E, PR4D.1 frontend flow):
  NOT RUN — no tauri-driver available on this machine.
- Integration: dedicated branch `integrate/pre-m03-remediation`
  fast-forwards the full stack (S02 → PR3A/3B → PR3C → S06/S05 →
  PR4B → S13 → S14 → PR4C design → PR4C → PR4D → S17 → S16 → PR4D.1
  → S15 → matrix), then merges S01 (`eb15721`, clean ort merge).
  Combined diff vs `3b36bf3`: 28 files, +6,504/−188, 32 commits.
  Integrated-head verification: workspace tests pass (debug),
  release core 78/78 (incl. S01 regression), clippy clean, fmt
  clean, schemas/versions pass, wasm32 check pass, frontend
  typecheck/lint clean. No merge conflicts; no test weakening.
- Final M03 verdict: **NOT READY** — blockers per residual matrix:
  1.5b/1.5c confirm-or-disprove, 3.2 mutation-outcome journaling,
  4.2 compaction revision binding guard, 4.5 fingerprint race,
  5.3 confirmed keyboard P0s, RLC-01 frontend runtime qualification,
  9.2 M03 architecture entry criteria. Everything else is P1/P2,
  maintainer-owned repository operations, or outstanding external
  qualification (Ubuntu fuzz, WASM runtime stack, human testers).

## Residual remediation + final integration candidate

Branch `fix/residual-remediation` (based on `6a83951`) closed the
remaining code-level Tier A items in focused commits: 4.2 compaction
revision binding (`5a6f7d3`), 3.2 bounded ordered outcome/journal
queues (`da217d3`), 4.5 prepared-archive fingerprint (`979c510`),
1.5b/1.5c frame-traversing proportional resize + manifested-entry
enumeration (`1b3ffe0`), RLC-01 production boundary module with
Playwright coverage (`5f42f75`), 5.3 keyboard P0s (`f3f749d`),
1.5e/1.5j/4.4 no-op semantics + validation ordering + bounded
active-meta reads (`69f94a0`), 3.4 active-pointer guard (`a3fb09a`),
5.2 preview-then-commit color editing + DPR clamp (`380ee24`),
6.3/6.4/7.1/7.2 CI/toolchain/licensing/icons (`1780b74`), 8.1
release-channel classification (`83cdcd8`), 5.4 startup-failure
state (`0cd9855`), and 8.3/9.2 runbook + M03 architecture
preparation (`57389bc`), followed by an oxfmt formatting pass over
the config/seed files those commits touched (whitespace/key-order
only; YAML and JSON re-validated after formatting) and this ledger
update. Declared MSRV was corrected from the never-verified 1.94 to
1.100.1 at maintainer direction; the local stable toolchain is
exactly rustc 1.100.1 and every run below executed on it. Other
versioned toolchains were uninstalled per maintainer instruction;
nightly is retained for fuzz use only.

Verification executed on the residual code head (plus the
formatting-only changes above): `cargo test --workspace --locked`
PASS (core 82, storage 39, incl. sustained PR4D tests);
`cargo test -p vekta-core --release --locked` PASS (82/82);
fault-injection host tests PASS (incl.
`force_device_loss_without_gpu_backend_is_a_noop`); clippy
`-D warnings` PASS; `cargo fmt --check` PASS; schema drift PASS;
version alignment PASS (0.2.0-alpha.6); wasm32 check PASS;
`cargo deny check advisories licenses sources --deny yanked` PASS
(advisories ok, licenses ok, sources ok); frontend typecheck PASS,
lint PASS, format check PASS after the formatting pass (the initial
run flagged 6 files, all normalized without semantic change).
Production WASM release build followed by contamination scans:
`force_device_loss` absent from `vekta_wasm.d.ts`, `vekta_wasm.js`,
the `.wasm` binary, and `dist/` (0 hits). Production-build
Playwright suite: 30 passed, 1 skipped (headless device-loss —
correctly skips without a WebGPU adapter). Headed Chromium
forced GPU device-loss with the fault-injection build staged per
CI procedure: PASSED (real adapter, repeated loss → CPU fallback,
state preserved); production WASM/frontend were then rebuilt and
re-scanned clean. NSIS bundle built from the final head (3.49 MiB
installer); app-binary and installer scans find 0
`force_device_loss` hits. Final-head installer smoke: silent
install exit 0, launch verified (window "Untitled - Vekta"),
graceful close intercepted by the close guard and force-killed
(identical behavior to the prior qualified head), silent uninstall
exit 0, install directory removed.

Final integration candidate: branch
`integrate/pre-m03-remediation-final` containing the full stack
(`main` `7491fa9` → … → `integrate/pre-m03-remediation` `6a83951`
→ residual commits through this ledger update). No merge to
`main`, push, tag, or release was performed; those remain
maintainer-owned.

Final M03 verdict: **NOT READY** — narrowed to a single Tier A
blocker. Every confirmed code-level Tier A defect is now fixed and
verified above. Outstanding and explicitly NOT RUN: RLC-01 native
IPC runtime qualification (no tauri-driver harness on this
machine); hosted CI execution of the new MSRV job, decoupled NSIS
cadence, GPU qualification workflow, and Ubuntu fuzz smoke
(pending a maintainer push); S13 end-to-end IPC actor reachability;
S14 process-kill interruption; WASM runtime stack/recovery
qualification in browser beyond the headed device-loss pass;
GPU/driver-reset (TDR) qualification; and the human qualifications
waived under M02.5 (Narrator speech, physical mouse, external
tester), which remain outstanding and must not be fabricated.
Remaining matrix items are P1/P2 hardening (1.1-r, 1.5d/g/k/l/m,
2.1/2.3/2.4, 3.3 remainder, 4.3 kill tests, 4.6, 5.3 remainder,
5.4 remainder, 5.5, 6.5 corpus breadth) or maintainer-owned
repository operations (7.3, branch protection, merges, releases).

## Native Tauri WebDriver qualification (post-`dd0f703` follow-up)

The previously recorded "no tauri-driver on this machine" blocker
was outdated. Verified on this machine: **tauri-driver 2.2.0** and
**msedgedriver-tool 0.2.2** (`~/.cargo/.crates.toml`), with
**msedgedriver 158.0.4370.61** at `~/.cargo/bin/msedgedriver.exe`
(moved out of the home directory into Cargo's bin, verified by
path test) exactly matching the installed WebView2 runtime
**158.0.4370.61** (registry `pv`). No waiver was requested; native
verification was attempted and executed against the `dd0f703`
application binary (tauri-built release exe, SHA-256
`fb960ca9…59307`; note a plain `cargo build` binary lacks the
custom-protocol feature and loads the dev URL, so the tauri-built
artifact is required — recorded as a harness lesson, not an app
defect). Two further tooling facts were established by probing
tauri-driver 2.2.0: it converts only W3C `alwaysMatch`
`tauri:options`, and the binary field is named **`application`**
(not `binary`); other forms silently fall back to a plain Edge
`data:,` session with no app process.

Harness: `tests/native/native_runtime_qualification.py`
(Python/stdlib, WebDriver protocol against tauri-driver;
real pointer/key actions, in-webview JS, the app's own
`__TAURI_INTERNALS__.invoke` IPC surface — no production
bypasses or test-only filesystem IPC — and Windows UI Automation
for native file dialogs; WebView2 data isolated via
`LOCALAPPDATA`, recovery test docs tracked by directory diff and
removed afterwards). Final run: **26 scenarios PASS, 0 FAIL**
(`tests/native/native-qualification-results.json`). Dialog
automation operated via clipboard paste + ENTER fallback
(Value/Invoke patterns unavailable on those UIA elements here).

RLC-01 native evidence chain: sustained editing (1400 committed
draws) with persisted-history pruning observed (live undo 1400 vs
persisted 924; snapshot checkpoint revision 1080); 1400 undos
crossing the retained boundary forced checkpoint-first compaction
(snapshot revision 1080→2275 during the undo stream, persisted
undo→525/redo→875); 750 redos; ack/revision correspondence
(pending=0 after settle, snapshot 2800 ≤ live 3550, all 750
journal records parse); failed checkpoint admission by denying
WRITE on the recovery document directory (temp creation denied,
snapshot revision frozen at 2800 while live edits continued to
780 layers, then advanced to 3580 after ACL restore — no live
state loss); stale-generation append/compact, checkpoint revision
mismatch (`999999999999 != 3580`), and invalid-snapshot IPC calls
each rejected with the typed error and session state preserved
(revision unchanged); concurrent edits proceeded across every
25-transaction compaction with monotonic growth and no lost
edits (no separate timing fault injected — recorded as such);
process interruption by taskkill followed by restart recovered
**exactly** (revision 3610==3610, 810-layer order hash equal).
Peak memory during sustained editing: **159.5 MiB** working set
(app + direct WebView2 children summed).

Other native paths qualified in the same run: **S13** (sentinel
path planted into recovery snapshot+active metadata; after
Recover, header remains Untitled, sentinel byte-identical through
edit + autosave window, Ctrl+S opens the native Save As dialog
instead of writing — recovered metadata never authorizes);
**PR4C degraded recovery** (corrupt journal tail → Recover →
snapshot copy with revision restart at 0, empty undo, 810 layers
intact; mandatory Save As via native dialog created the
destination file, 50,773 bytes; the original-evidence retirement
prompt was **not observed** after that save and remains a
follow-up trigger check); **native save/reopen** (Save As dialog,
Ctrl+S authorized rewrite by mtime, Ctrl+O reopen with layer-hash
equality at the saved revision); **layer reorder** (HTML5 DnD
handlers driven with drop-hint clientY; order changed on drop and
restored on undo); **keyboard ownership** (Space activates the
focused Undo button without pan hijack; Space on canvas engages
pan via the `e.code === "Space"` path); **inspector preview**
(typing W previews with revision unchanged, Escape on the input
restores the authoritative value); **S05 legacy extreme**
(planted `1e308`-class node coordinate `1.7e308` loads and renders
with the GPU backend active, screenshot captured); **graceful
shutdown** — the earlier installer-smoke "force-kill" outcome is
now explained and distinguished: WM_CLOSE on a dirty document
shows the intended guard dialog, and completing the protocol
(Discard) retires recovery and exits cleanly; WM_CLOSE on a clean
saved document exits directly. The previous force-kill was a
harness omission (no dialog response), not a shutdown defect.

Explicitly still NOT RUN (not claimed): WASM-runtime hierarchy
safety spot-check in-browser (core host tests + fuzz seeds cover
the logic; no engine entry is exposed for UI-driven 257-deep
nesting); S06 historical-binary native compatibility (no old
binary on this machine; core v1/v2 fixtures cover loading);
S14 kill-during-save/asset-staging timing (simulated states plus
the N8 kill/restart above stand; mid-write interruption not
timed); GPU driver-reset (TDR) beyond forced device-loss;
Ubuntu/hosted fuzz and CI execution (pending maintainer push);
human Narrator/physical-mouse/external-tester qualifications
(waived under M02.5, outstanding, not fabricated).

Updated M03 verdict: **READY — subject to maintainer-owned push,
hosted CI execution on the pushed commit, and merge
authorization.** RLC-01 is closed with native evidence; no Tier A
blockers remain. `dd0f703` is preserved as the comparison
candidate; native infrastructure commits sit on
`test/native-runtime-qualification` above it. No merge, push,
tag, or release was performed.

**Final-head confirmation:** the complete local verification
suite was re-executed on the exact integration candidate head
(workspace tests, release core 82/82, clippy, fmt, schemas,
versions, wasm32, cargo-deny, frontend typecheck/lint/format,
Playwright 30 passed + 1 skipped, production WASM isolation
scans clean, NSIS build clean). The retirement-prompt follow-up
established that the prompt does appear after degraded Save As
(the earlier harness searched for the substring "retire", which
never occurs in the dialog text): original evidence stays
byte-identical, wrong-digest retirement is rejected natively,
Keep files preserves, and only explicit Remove deletes the
original. The native harness was rerun against the final-head
NSIS binary (SHA-256 `6462f2a1…ad5d1`, a source-identical rebuild
of `fb960ca9…59307`): **26/26 PASS**, peak working set 163.3 MiB.
Final candidate: `integrate/pre-m03-remediation-candidate`.
Hosted CI (Verify & Package, MSRV 1.100.1, Ubuntu fuzz smoke,
GPU Qualification) remains to execute on push — maintainer-owned.

## Post-merge addendum (PR #33, 2026-12-11)

PR #33 merged via merge commit `49bbd2b` (tree identical to
qualified head `1f09f65`). Repository object format verified
SHA-256 on both sides (64-hex identifiers correct). Hosted CI
executed and **PASS** on PR and main: Windows Verify & Package,
Rust MSRV (1.100.1), Bounded Rust Parser Fuzz (Ubuntu), Forced
GPU Device Loss (Playwright). Three genuine hosted-only defects
were found and fixed during verification, each with renewed
verification on the resulting head: (1) GPU workflow's
wasm-pack install action missing its `tool:` input; (2) FI
staging `Copy-Item` failing because gitignored `src/wasm-pkg/`
does not exist on fresh checkout (now created explicitly);
(3) headless shell exposing no WebGPU adapter (test skipped →
hard-fail by design), fixed with env-gated SwiftShader launch
flags set only by the GPU workflow (locally verified headless
pass before push). Post-merge WASM runtime spot check executed:
`tests/ui/deep-hierarchy-runtime.spec.ts` drives the shipping
engine to the 256 depth limit in Chromium with atomic rejection
and post-boundary responsiveness — **PASSED**. Retained tracked
qualifications: S14 timed kill-during-save/asset-staging
interruption, S06 historical-binary replay compatibility,
lifecycle concurrency races, continued WASM runtime spot checks.
Optional Cargo.toml optimizations (dev-profile graphics deps,
default-members, release LTO/strip/wasm-release profile,
dependency grouping) deferred to a separate post-merge change;
uuid `js` feature verified already enabled at the `vekta-core`
manifest level. M03 entry gates: **met** (see
`m03-architecture-preparation.md` status). No tags/releases
created; branches not auto-deleted; M03 feature work awaits
explicit maintainer authorization.

## Renderer lifecycle addendum (PR #46 merged, 2026-12-12)

PR #46 merged via merge commit `8dcb4c37` (tree identical to
qualified head `2899fca`); main CI on the merge commit **PASS**.
Window: deterministic GPU teardown implemented across
GPU↔CPU switching, reattachment, unmount, cancelled async init,
partial-init error paths, failed attach, and engine disposal —
`GpuRenderer::teardown()` (pipeline drop + `device.destroy()`,
idempotent) called from intent-fenced `GpuSurfaceState::teardown`
(intent flag set before destroy; fault injection deliberately
does not set it, so it still exercises unexpected-loss recovery;
stale callbacks fenced by backend identity). Loss detection is
event-driven (`vekta:gpu-device-lost` dispatched from the lost
callback on a browser task; frontend listener only reads state
and schedules bounded recovery — no synchronous engine mutation
during dispatch); the 500 ms poll is removed with render-path
detection retained and deduplicated by the bounded-attempt guard.
Device-lifecycle counters (created/attached/destroyed, always-on
atomics in the WASM engine) are passive production counters;
the `__vektaEngine` window hook used to read them in tests is
test-only (built only with `VITE_ENABLE_TEST_HOOKS=1`, verified
absent from production dist/binary) and is not a
fault-injection surface. Memory protocol v2 (`tests/native/
renderer_memory_qualification.py`): fresh CPU-only startup in a
separate process created 0 devices; 100 transitions + 10
cancelled inits end created=62/attached=62/destroyed=61/live=1
with live matching backend at every settled sample; GPU local
157MB fresh → 211MB after cycles (Chromium allocator/driver
retention, bounded in settled samples — not characterized as
proven cache behavior beyond the measurements); idle CPU 0.31%
of one core after settling; WASM linear memory unavailable (not
exposed by the engine). Native harness 26/26 on production
binary `70425175…`; hosted Verify/MSRV/Fuzz/GPU(both loss tests,
SwiftShader) PASS. **Retained follow-ups (narrow):** (1) deterministic
cancellation test narrowly between device acquisition and attach
(protocol covers rapid-toggle cancellation; the exact
post-acquisition/pre-attach window has no dedicated deterministic
test); (2) make lifecycle-counter availability mandatory in the
dedicated GPU job (today the browser spec falls back to
button-only assertions if the hook is absent; GPU workflow sets
it); (3) counter/hook/FI separation documented here; (4) WASM
linear-memory measurement unavailable. No claim is made that all
GPU memory retention is eliminated or that Chromium allocator
behavior is conclusively established. wgpu stays 30.0.2 /
vello_gpu 0.5.0.

## Phase −1 dependency consolidation (2026-12-11)

Dependabot PRs #34–#42 resolved in controlled sequence against
current main, each updated to the then-current base with fresh
CI before merge: actions (#35 `3062c867`, #34 `a0c42049`,
#39 `ea007ad3`, #36 `a8e0e958` — single-line SHA bumps, inputs/
outputs reviewed incl. attest v4 wrappers preserving
`subject-path`/`sbom-path`/`bundle-path` and download-artifact
v8 content-type unzip + digest-error defaults) and frontend
(#40 vite 8.4.2 `cb235a04`, #37 lucide-react 1.89.0 `692af799`,
#41 react-router 1.171.0 `2046d254`, #42 oxlint 1.97.0
`e1957e20`). PR #38 (wgpu 31.0.1) **closed-deferred**: vello_gpu
0.5.0 (latest) requires wgpu ^30.0.0; dual-major graph fails
E0308/E0063 in `vekta-render/src/gpu.rs` (Verify + MSRV red);
retain wgpu 30.0.2 behind a Dependabot semver-major ignore until
vello_gpu targets wgpu 31. Cargo maintenance (#43, merge
`717d897`): dev-profile `opt-level = 2` for
vello_cpu/vello_gpu/wgpu/kurbo/peniko measured (clean 5-package
89.1s→30.9s, incremental 3.6s→1.5s, render tests 16.3s→12.7s,
single-run, no regression observed), grouped
`workspace.dependencies`, wgpu ignore; default-members, release
LTO/strip and custom wasm profile remain deferred; uuid `js`
verified already enabled (`vekta-core` manifest). Consolidated
baseline local verification on main: workspace tests PASS
(core 82, storage 39), clippy/fmt/schemas/versions/wasm32 PASS,
cargo-deny PASS, frontend typecheck/lint/format PASS, Playwright
31 passed + 1 skipped, WASM isolation scans clean, NSIS build
clean, native harness **26/26 PASS** on binary `0BDDD64D…`
(peak 159.9 MiB). Qualified baseline commit recorded separately
in the Phase −1 completion report; hosted CI/GPU/NSIS-packaging
execution on the final head recorded there as well.
