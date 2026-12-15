# M02.9 — Reliability and Architecture Consolidation (target: v0.2.0-alpha.8)

Status: **CLOSED 2026-12-15** upon publication of
`v0.2.0-alpha.8` (annotated tag on qualified candidate `c6ee4f5`;
see Appendix H closure record). All P0-P8 work landed (PRs
#52-#71); exit criteria met subject to the explicit maintainer N14
release-gate exception recorded in Appendix H (N14 remains FAIL of
record, coverage retained, revisit before stable). Historical RC
attempt 3 attribution remains UNRESOLVED (Appendix B) and is
preserved as such. **Phase 4 / M03a development is authorized**
from 2026-12-15.
Plan first, per maintainer direction. No new features, no schema changes,
no dependency upgrades in this milestone. All document/command/inverse/
journal/recovery invariants preserved.

**Release sequencing decision (maintainer, 2026-12-12): alpha.7 tag is
HELD.** Confirmed save deadlocks and browser data-loss risks are not
documentation-only known issues. Alpha.7 blockers: unattributed A5
failure (P0), recursive save-queue deadlock (#1/P4), native save-dialog
error handling (#5/P4), browser download falsely establishing saved
state (#2/P2), browser autosave lifecycle race (#3/P3), browser
file-picker lifecycle deadlock (#4/P3), unbounded browser archive
ingress (#8/P5). Once P0/P1/P4/P2/P3/P5 land, alpha.7 ships with renewed
qualification; alpha.8 completes the remaining consolidation (P6–P8).
Alternatively affected experimental browser functionality may be
temporarily disabled rather than shipping a known data-loss path — that
choice is recorded in P2/P3 acceptance if taken. No release tags before
explicit maintainer approval. Phase 4 remains blocked until M02.9 exit
criteria are met.

PR #51 final review outcome: `resolve_inspector_preview` no longer
discards failed commits silently. An apply failure queues an observable
`INSPECTOR_EDIT_REJECTED` outcome (frontend surfaces it as a rejected,
discarded edit; nothing is journaled), selection still proceeds, and
the preview is consumed exactly once. Duplicate frontend blur-commits
after engine resolve are core no-ops (tested). Outcomes from
engine-implicit commits are drained on canvas/Layers selection sync.
Escape/undo/redo/document-switch semantics are covered by acceptance
tests (oversized-dialog `Err(_) => false` pattern eliminated).

## A5 investigation (Save-As dialog timeouts in native harness)

Boundary map for a native Save-As (all must succeed for the file to exist):

1. **Dialog**: frontend `pickSaveVektaPath` (Tauri dialog IPC) opens the
   OS Save dialog; harness UIA script (`file_dialog.ps1`) finds the first
   `#32770` dialog with filename Edit (AutomationId 1001) anywhere on the
   desktop, sets the path (ValuePattern or clipboard+paste), sleeps
   400 ms, clicks Save or falls back to ENTER.
2. **Path authorization**: Rust host returns the chosen path as an
   authorized destination (`pick_save_vekta_path`).
3. **Frontend save pipeline**: `executeSerializedSave` (save queue) after
   `performSave` commits pending inspector edits.
4. **Serialization**: `export_document_json` + `export_snapshot_json`.
5. **Persistence IPC**: `save_vekta_document` → fenced save in
   `src-tauri/src/storage.rs` (pre-write fingerprint check, temp-file
   write, post-write fingerprint must match the temp file).
6. **Acknowledgement**: only on `saved` outcome does the frontend call
   `mark_saved` + `ack_journal_revision` and clear dirty state.

Evidence to date (fixed binary = PR #51 tree, SHA-256 `711EA09E…7A2`):

| Run                                                         | Result                                                                                   |
| ----------------------------------------------------------- | ---------------------------------------------------------------------------------------- |
| Pre-fix binary (`370abcf`), full harness                    | 26/26 PASS                                                                               |
| Fixed binary, full harness run 1                            | A5/A6 timeout → A7/A8 cascade; N10–N13 session failures (7 FAIL)                         |
| Fixed binary, full harness run 2                            | Same A5 cluster (7 FAIL)                                                                 |
| Fixed binary, full harness run 3                            | A5 cluster only (3 FAIL); N10 degraded Save-As passed                                    |
| Fixed binary, isolated probe (boot → Ctrl+Shift+S → UIA) ×2 | PASS both (file written, 655/652 bytes)                                                  |
| Fixed binary, probe replicating A1–A4 verbatim then A5      | PASS (file written, 926 bytes; dialog query+type both found it)                          |
| Fixed binary, full harness run 4                            | 25 scenarios, 1 FAIL: A5 20 s timeout; A8 hash-match PASS (late but correct persistence) |
| Final-review binary (`44BC0749…`), run 5 + watcher          | 26/26 PASS; watcher: dialog dismissed → file ~1 s later (see P0 result)                  |

What this proves and does not prove: boundaries 2–6 work correctly when
exercised standalone, including after the exact A1–A4 sequence. Run 4
further proves persistence eventually completes correctly under full
harness conditions (A8 hash match), narrowing the likely fault window
to dialog-side timing/ownership (boundary 1) or save latency under
load — but per maintainer direction this is NOT attribution yet: UIA
reporting "Save clicked" does not confirm dialog dismissal, returned
path, IPC admission, or persistence independently. Runs 1–3 are **not**
independent reproductions of an application fault: run 2 started in
run 1's wedged state, and none captured the UIA result dict on the
failure path. P0 proceeds regardless of run 4's partial pass — an
intermittent pass does not explain the earlier failures — and no
application-code bisect happens until evidence identifies an
application-side failure.

### P0 — instrumented capture: RESULT (watcher + full harness run 5)

Run 5 on the PR #51 final-review binary (SHA-256 `44BC0749…CE6C51`)
passed 26/26. The external watcher (dialog presence + target-file
existence/size, timestamped, no harness edits) recorded for A5:
dialog appeared 23:50:40 → dismissed 23:50:45 → target file existed
23:50:46 (~1 s after dismissal; nominal boundary latency ≈5 s total).
The degraded-recovery Save-As dialog at 00:02:24 → dismissed 00:02:32
behaved identically. Dialog dismissal, returned path, IPC admission,
and persistence outcome are thereby independently confirmed correct in
the passing run — not merely UIA's "Save clicked" claim.

**Attribution:** fault locus is **boundary 1 (harness dialog
automation timing/ownership)**, not the application — classified as a
strongly supported harness-side timing issue, with the residual
attribution uncertainty above explicitly retained. Evidence:
boundaries 2–6 proven correct standalone (×2), after exact A1–A4
replication (×1), late-but-correct under full-harness conditions
(run 4 A8 hash match at saved revision 7), and prompt with independent
watcher confirmation (run 5). No application-side failure was
identified, so no application bisect was performed (per direction).
Residual uncertainty, stated honestly: the precise delay locus _inside_
boundary 1 during failing runs 1–4 (dialog appear vs type/dismiss vs
clipboard race under load) was not observed — the watcher only
instrumented the passing run, and the harness discards the UIA result
on timeout. P1 therefore must make any recurrence self-attributing:
tie the dialog to the app-under-test window, read back the filename
Edit value before clicking, wait on observed dialog dismissal +
file appearance (not a fixed 20 s from the type call), and record the
UIA dict + timestamps on every path. The A5 file wait in P1 should be
generous and evidence-based rather than a fixed timeout that converts
slow-but-correct saves into failures.

Decision rules applied: correct path + dismissal + late/correct
persistence across runs ⇒ harness automation fault (boundary 1), fix
in P1, app code untouched. Had the watcher shown prompt dismissal with
correct path but absent file, boundaries 2–5 would have been indicted
and alpha.7 blocked on a bisect — that pattern was not observed.

## Findings

Verdicts: **Confirmed** = reachable by code inspection; **Partial** =
core mitigation exists, ingress/residual gap remains; **Mitigated by
PR #51** = addressed there, needs locking tests only.

### 1. Recursive save-queue admission can deadlock — CONFIRMED

- Source: `src/components/EditorShell.tsx` `enqueueSave` (l.451) and the
  access-denied retry in `executeSerializedSave` (l.903).
- Mechanism: the retry runs _inside_ the queued task and calls
  `executeSerializedSave` again, which enqueues a new task chained on
  `saveLockRef.current` — the outer run's own promise. Outer awaits
  inner; inner waits for outer to settle. Circular wait; the save lock
  never releases and all later saves hang. Trigger: manual save of a
  recovered-path document whose historical path now denies access (S13).
- Correction: resolve the retry outside the queue (return a retry
  signal; re-enqueue after the outer task settles), or loop within the
  same task without re-enqueueing.
- Acceptance: unit/integration test reproducing recovered-path
  access-denied manual save completes via dialog retry; subsequent saves
  proceed; no hanging promise (test timeout would catch regression).

### 2. Browser download establishes saved state without confirmed persistence — CONFIRMED

- Source: `EditorShell.tsx` browser branch of `executeSerializedSave`
  (`mark_saved` + `ack_journal_revision` immediately after
  `anchor.click()`).
- Mechanism: a download _initiated_ is not a file _persisted_; the user
  can cancel in the browser download UI, yet dirty state clears and the
  UI/journal claim saved. Native path correctly acks only after the
  fenced write returns.
- Correction: browser saves must not call `mark_saved`/journal ack on
  click alone. Honest model: keep the document dirty (or a distinct
  "downloaded at revision N" state that never displays as Saved) until
  a persistence confirmation exists; OPFS autosave remains the buffer.
  Product wording for the resulting UI state is part of P2.
- Acceptance: Playwright — Ctrl+S in browser does not clear dirty
  indicator or advance saved revision; download still works; reopening
  the downloaded file in a fresh context shows the edits.

#### Browser file-saving semantics (P2/P3 expansion, maintainer-confirmed defect)

Confirmed additional defect: Save and Save As currently execute the
same download branch, ignoring `forceSaveAs`. Correct semantics via
the File System Access API where supported:

- `showSaveFilePicker()` / `showOpenFilePicker()` where supported
  (secure contexts; Chromium-family). Retain the authorized
  `FileSystemFileHandle` for the current document (stored by document
  ID in IndexedDB; handles are structured-cloneable there).
- Save updates the existing authorized file; Save As requests a new
  destination; first Save of an untitled document behaves as Save As.
- `mark_saved` + journal ack only after the writable stream's
  `close()` resolves successfully (true persistence confirmation,
  mirroring the native fenced write).
- Save As cancel/failure preserves the original handle, document
  identity, and dirty state; nothing is mutated on cancel.
- Transient user activation: pickers are only invoked from user-gesture
  entry points (menu/keyboard within the activation window); autosave
  never invokes a picker. Permission states are queried
  (`queryPermission`) and re-requested (`requestPermission`) only
  inside activation; revocation surfaces as an explicit status error
  and falls back to Save As prompting on next manual save.
- External modification: before writing, fingerprint the target via
  `handle.getFile()` (size + lastModified, captured at save/open) and
  refuse to overwrite silently on mismatch — surface the same
  conflict choice as native (reload / save-as / overwrite), keeping
  dirty state. (Fingerprinting limits per finding 9 apply: detection,
  not atomic CAS.)
- Session-generation fencing: capture generation at save start;
  re-verify document identity + generation before `mark_saved` and
  after every await (picker, write); stale completions never ack.
- Stale handles never carry across New/Open/recovered transitions:
  the stored handle is keyed by document ID and dropped whenever the
  document identity changes.
- Unsupported browsers: explicitly labeled **Download Copy** fallback
  (menu label + status text make clear it is a copy, not a save);
  never marks saved, never acks the journal as persisted, dirty state
  preserved. OPFS/IndexedDB autosave stays independent of user-visible
  file saving in all paths.
- Archive bytes still come from the authoritative Rust implementation
  (`export_archive_bytes`); native Tauri saving is untouched.

Acceptance (Playwright, Chromium FSAccess-capable): stub/real
`showSaveFilePicker` flow — first Save prompts and persists (file
content reopens identical); repeated Save writes same handle without
prompting; Save As prompts and rebinds; cancel Save As preserves
handle+dirty; denied permission surfaces error without state change;
external modification detected (no silent overwrite); New/Open clears
handle binding; unsupported-browser fallback labeled Download Copy and
never clears dirty.

### 3. Browser autosave lacks generation fencing and serialization — CONFIRMED

- Source: `scheduleBrowserAutosave` + `saveBrowserAutosave` /
  `clearBrowserAutosave` (`src/lib/browserStorage.ts`), clear call in
  `executeNewSession`.
- Mechanism: timer captures no session generation. Sequence: edit →
  timer fires → OPFS write in flight → File→New clears storage → the
  in-flight write lands afterwards → next boot resurrects the pre-New
  document. Overlapping writes are likewise unserialized (debounce
  narrows but does not close the window).
- Correction: capture `sessionGenerationRef` at schedule time and
  re-check before write and after each await; serialize all browser
  storage ops on one promise chain; clear through the same chain.
- Acceptance: Playwright — edit, New within the debounce/in-flight
  window, reload: fresh document (not the cleared one); rapid
  edit→New→edit→reload restores only the last document.

### 4. Browser file-picker cancellation can hang the lifecycle queue — CONFIRMED

- Source: `pickBrowserFile` (resolver only settled by `onChange` or a
  subsequent pick) awaited by `executeOpenSession`, itself awaited
  inside `enqueueLifecycle` (`runIntentWithDirtyCheck`,
  `resumeConflictIntent`).
- Mechanism: cancelling the browser dialog fires no `change` event, so
  the promise never settles; the lifecycle lock is held forever and
  New/Open/Close/Save-As-from-conflict hang until reload. (Chromium
  fires a `cancel` event on file inputs; it is not wired — React types
  lack `onCancel`, so a native listener is required.)
- Correction: settle the resolver on the input's `cancel` event and on
  window blur/focus return heuristics as backstop; verify the lifecycle
  task always settles.
- Acceptance: Playwright — Open → cancel dialog → subsequent New/Open
  operations complete; no hanging lifecycle (bounded waits in test).

### 5. Native save-picker errors escape the save error boundary — CONFIRMED

- Source: `executeSerializedSave` l.821: `await pickSaveVektaPath(...)`
  sits above the `try` (l.832) that handles save IPC errors.
- Mechanism: a picker IPC rejection propagates out of the queued task;
  `saveLockRef` survives via `.catch(() => false)`, but the caller gets
  an unhandled rejection and no `setStatusError` — the user sees nothing.
- Correction: move the picker await inside the boundary (or wrap it)
  and surface failures via the existing status-error channel.
- Acceptance: forced picker rejection (mocked Tauri invoke in test
  build) shows a status error and the save queue remains usable.

### 6. Inspector RGB/alpha sync during reselection — MITIGATED BY PR #51

- PR #51 unified pending RGBA in `FillSection`, commits before Layers
  selection in the shell, and resolves previews in the engine before
  selection-driven renders. Residual risks to lock down with tests:
  rapid reselect _during_ native picker `input` events; cross-field
  edits (hex typed, then alpha typed without blur in between is
  unreachable by keyboard but reachable via programmatic focus);
  selection via keyboard navigation in Layers (same handler, covered).
- Acceptance: new Playwright cases for picker-input-then-reselect and
  reselect-during-preview across both renderers available in Chromium.

### 7. Native harness hardening — CONFIRMED (multiple)

- Source: `tests/native/native_runtime_qualification.py`,
  `file_dialog.ps1` (UIA_PS1).
- Defects: (a) `main()` returns exit 0 despite FAIL records — a red run
  looks green to any exit-code gate; (b) dialog search claims the first
  `#32770` dialog on the whole desktop (no ownership tie to the app
  under test); (c) clipboard+paste path never verifies the Edit value
  before clicking Save, with a fixed 400 ms sleep — load-sensitive;
  (d) on timeout the UIA result is discarded (evidence loss, see A5);
  (e) exception paths merge scenario records (counts vary 24–26);
  (f) isolation is by diff-tracking in the real recovery root while
  WebView2 data is redirected — collision risk with a concurrently
  running real instance; (g) evidence truncated at 2000 chars/record.
- Correction: exit code reflects FAIL/NOTRUN; tie dialog to the app
  window/process; read back Edit value and assert equality before
  clicking; record UIA dict on all paths; stable per-scenario records;
  refuse to start when a real app instance is running.
- Acceptance: harness exits non-zero on any FAIL (self-test with a
  forced failure); dialog ownership asserted in evidence; repeated
  clean runs produce stable scenario counts.

### 8. Browser archive import bounds — PARTIAL

- Core reader already enforces hard decompression caps
  (`MAX_TOTAL_ARCHIVE_BYTES` 512 MiB, per-entry caps via
  `read_zip_entry_bounded`, `crates/vekta-core/src/format.rs`).
- Remaining gap is ingress: the browser reads the entire selected file
  into JS memory (`file.arrayBuffer()`) with no pre-check, then
  `load_archive_bytes` copies it again (`raw.clone()`). A multi-GB
  selection can exhaust tab memory before Rust bounds apply.
- Correction: JS-side size pre-check with a clear error before reading;
  drop the redundant clone in the engine method. Failure stays surfaced
  via `setStatusError` (already wired).
- Acceptance: oversized-file Playwright fixture rejected with the
  bounds error and no crash/hang; normal sample import unaffected.

### 9. Recovery retirement ordering / external-file conflict review — REVIEW

- Rust fenced save is sound (pre-write fingerprint, temp write,
  post-write fingerprint must equal temp's). Retirement prompt fires
  only after a successful save + ack; hash-gated (harness N10b).
- Review items: `reloadFileConflict` retires the previous document's
  recovery (l.1360) _before_ `load_document_json` (l.1363) — if the
  load threw, the previous recovery would already be gone (narrow:
  native open pre-validates, so risk is low but ordering is still
  wrong); dismissing the retire prompt ("Keep files") leaves the
  degraded-original reference set — verify it cannot re-prompt
  spuriously or, conversely, strand evidence silently.
- Correction: load first, retire previous after successful load +
  session activation; add crash-window tests for retire-after-save.
- Acceptance: tests covering retire ordering and conflict-retry
  fencing pass; no behavior change on the happy paths.

### 10. Oversized modules — CONFIRMED (tech debt, last)

- `src/components/EditorShell.tsx` ~2,900 lines;
  `crates/vekta-wasm/src/lib.rs` ~3,450 lines; `InspectorPanel.tsx`
  ~1,530 lines.
- Correction (incremental, behavior-preserving extractions only, after
  findings 1–9): save pipeline module (queue, conflict, retry) out of
  EditorShell; browser platform operations module; engine preview/
  gesture split. Each extraction is its own PR with full suites green.
- Acceptance: no behavior change; files under agreed size budgets;
  suites green per extraction.

## Additional maintainer-directed items (plan amendments)

- **Browser storage-health reporting and dynamic fallback** (P3):
  capability detection currently checks API presence only. Health must
  be proven by an actual write/read/remove probe at boot and on first
  use, with runtime demotion OPFS → IndexedDB → memory-only when a
  write fails (quota, private mode), plus `navigator.storage.estimate`
  quota reporting in diagnostics. The header/diagnostics label must
  reflect the _effective_ backend, including mid-session demotion.
  Acceptance: forced OPFS failure (test seam) demotes visibly and
  editing/saving continues via downloads; estimate shown in diagnostics.
- **Consistent browser autosave preference enforcement** (P3): the
  Autosave toggle currently gates scheduling, but boot-time restore
  ignores the preference and New-document clearing is unconditional.
  Decide and enforce one rule everywhere (restore only when the
  preference is on; turning it off stops writes — and state whether it
  also clears the stored snapshot). Acceptance: preference off → no
  restore, no writes; preference on → restore with notice (existing).
- **Dirty-document guard with unconfirmed download persistence** (P2):
  guards (New/Open/Close) key off `dirty`. Until P2 lands, the browser
  branch clears dirty on download click, bypassing the guard for a
  file that may never persist. P2 must keep the guard honest: dirty
  remains set (or an explicit unsaved-download state) until persistence
  is confirmed, so Close/New/Open prompt accurately.
- **Actual session-generation advancement in browser transitions**
  (P3): native recovery ops are generation-fenced
  (`sessionGenerationRef`); browser document transitions (New, import,
  boot restore) must advance the same counter so P3 fencing can reject
  stale async completions. Today several browser branches never touch
  it. Acceptance: stale-generation browser writes are dropped (test).
- **Immutable, uniquely identified qualification evidence** (P1):
  `native-qualification-results.json` is overwritten per run with no run
  identity beyond the binary hash. Evidence must become append-only per
  run: unique run id (timestamp + short commit SHA), binary SHA-256,
  host/toolchain versions, and per-scenario records written once —
  never overwritten by a later run. Latest-run pointer may remain, but
  history is immutable.
- **Fingerprint fencing limitations, stated precisely** (P6):
  fenced save is _detection_, not prevention: an external writer racing
  between the pre-write fingerprint check and the rename can still lose
  or clobber; post-write verification detects mismatch after the fact
  and reports the document unsaved. It is **not** an atomic
  compare-and-swap against arbitrary external writers (no lock is held
  across the window on foreign files). Document this guarantee boundary
  in `release-integrity.md`/runbook terms and in P6 tests; do not claim
  CAS semantics.
- **Shared appearance contract before M03a** (gate, with P8): default
  fill/stroke/opacity/corner-radius values must have one source of
  truth consumed by engine and frontend. Today `DEFAULT_FALLBACK_SOLID`
  (59,130,246) is duplicated in `InspectorPanel.tsx` alongside the
  engine default fill and curated swatches. Phase 4 shapes must not
  fork these values. Acceptance: single core/frontend-shared constants
  module (generated or mirrored with a consistency test) before M03a.
- **1,000-line maintainability ratchet** (P8, enforced from P1):
  agreed threshold is 1,000 lines per implementation file. Files
  already over (EditorShell, InspectorPanel, wasm lib) may not grow —
  net-positive diffs to an over-threshold file fail a lightweight
  check (`xtask check-file-sizes` or CI script) unless the PR performs
  extraction. New files must land under threshold. P8 extraction PRs
  bring the three oversized files under threshold incrementally.

## Dependency-ordered PR sequence (revised)

| PR  | Content                                                                                               | Depends on                                   |
| --- | ----------------------------------------------------------------------------------------------------- | -------------------------------------------- |
| P0  | A5 instrumented capture (watcher + harness; decision recorded here)                                   | —                                            |
| P1  | Harness hardening (7): exit codes, dialog ownership, value read-back, immutable evidence              | P0                                           |
| P4  | Native save pipeline: recursive-admission deadlock (1) + picker error boundary (5)                    | P0                                           |
| P2  | Browser save-state correctness (2) + dirty-guard honesty                                              | P4 (sequenced first by maintainer direction) |
| P3  | Browser autosave fencing/serialization (3) + picker-cancel (4) + storage health/fallback + generation | P2                                           |
| P5  | Browser archive ingress bounds (8)                                                                    | —                                            |
| P6  | Retirement ordering (9) + fingerprint-guarantee documentation                                         | P4                                           |
| P7  | Inspector reselect residual tests (6)                                                                 | PR #51                                       |
| P8  | Module extractions (10) + appearance contract, incremental; 1,000-line ratchet enforced from P1       | P1–P7                                        |

Sequencing rule: correctness over avoiding minor same-file merge
conflicts — order is P0 → P1 → P4 → P2 → P3 → P5 → P6 → P7 → P8 per
maintainer direction. Alpha.7 blockers are P0 (attribution), P4, P2,
P3, P5; alpha.7 tags only after those land and qualification renews on
the exact candidate. P6–P8 may complete in alpha.8.

Non-negotiables: no new features; no unrelated dependency upgrades; no
speculative rewrites; no weakening validation/recovery invariants; no
silent failures or undocumented waivers; no tags before explicit
maintainer approval; Phase 4 blocked until exit criteria are met.

## M02.9 exit criteria

- A5 attributed with boundary evidence; if app-side, fixed and the
  native harness passes cleanly (stable count, exit code honest).
- Findings 1–5 fixed with regression tests; 6 locked by tests; 7–8
  hardened; 9 reviewed with tests; 10 at least the save-pipeline
  extraction landed.
- Browser storage health is probed and honestly reported with dynamic
  fallback; autosave preference enforced consistently; dirty guard
  accurate under unconfirmed downloads; browser session generation
  actually advances on transitions.
- Native qualification evidence is immutable and uniquely identified
  per run; harness exit code is honest.
- Fingerprint fencing guarantees documented at their true strength
  (detection, not atomic CAS).
- Shared appearance contract landed before M03a; 1,000-line ratchet
  enforced (no over-threshold file grows).
- Full local + hosted suites green on the alpha.8 candidate, including
  renewed native qualification (27/27 incl. N14 access-denied retry) and
  installed-app smoke.
- No schema, command, journal, or recovery-format changes.

Phase 4 (M03a shapes) remains blocked until these criteria are met.

## Appendix A — Grill-me decision record (2026-12-14)

Persisted from the grill-me review of the original proposal
"refactoring everything, removing unnecessary tests, things etc."
Planning is closed; execution proceeded under the boundaries below.
Settled decisions reopen only on new repository evidence that
materially invalidates them.

### Decision under review

- **Subject:** M02.9 P6–P8 scope: recovery/conflict correctness (P6),
  inspector regression coverage (P7), and targeted architecture
  consolidation with evidence-based test rationalisation (P8).
- **Decision:** Amend this plan only. No parallel milestone, no
  competing exit criteria, no new document as a parallel plan.
- **Date / by whom:** 2026-12-14, maintainer. Owner: maintainer,
  assisted by the coding agent. Solo-maintainer project; bus-factor-one
  is an accepted, recorded risk.

### Verdict

- [x] **Kill it — original proposal.** "Refactor everything and remove
      unnecessary tests" is rejected: no measurable goal, no deletion
      criterion, and it would have removed the baseline needed to prove a
      refactor behaviour-preserving. No blanket restructuring, arbitrary
      line-count reduction, test deletion, or evidence removal is
      authorised.
- [x] **Ship with changes — revised proposal.** The changes are the
      authorisation boundaries and prerequisites below.
- Proceeding against verdict? **No.**

### Approved scope (authorised 2026-12-14)

1. Two-working-day sustained-phase attribution review (bounded,
   targeted probes only; memo linked from this plan).
2. P6 correctness remediation: retirement ordering (Finding 9) and
   fingerprint-guarantee documentation at true strength (detection,
   not atomic CAS). Test-seam inventory first; smallest testable
   boundary; no production fault-injection interface added solely for
   tests.
3. P7 inspector reselect residual regression coverage (Finding 6).
4. P8 **read-only** responsibility inventory and verification mapping
   for the eight files over 1,000 lines; five core files
   (`command.rs`, `model.rs`, `session.rs`, `storage.rs`, `ops.rs`)
   are inventory-only except their existing P6/appearance obligations.
5. `xtask check-file-sizes` ratchet enforcement (1,000-line threshold,
   recorded baselines, nonzero exit) wired into required CI, before
   any production extraction.
6. Appearance contract restricted to the existing gate: default fill,
   default stroke, default opacity, default corner radius — one
   authoritative representation, no independently maintained semantic
   duplication, consistency regression test. Phase 4 appearance design
   (shape stroke semantics, fill rules, hit-testing) is excluded.

### Rejected original proposal

"Refactoring everything, removing unnecessary tests, things etc." in
its original form: blanket rewrites of all large files, deletion of
tests judged unnecessary without redundancy evidence, arbitrary
tightened line limits (500/800), a completion date derived from
inside-view estimates, and any claim of independent human review by
the producing agent. Each element was withdrawn under evidence during
the grill and is recorded here as rejected, not deferred.

### Authorisation boundaries

- **Zero native-affecting production extractions are authorised** until
  sustained-phase attribution, P6/P7 completion, the approved
  inventory, and exact per-extraction verification mappings exist.
  NOTRUN native scenarios are no-evidence, never PASS.
- The first mandatory P8 production extraction is the **save-pipeline
  extraction** from `EditorShell.tsx` (actual production path, not
  relocated dead code). A trivial split does not satisfy the tranche.
  The 10-working-day tranche clock starts only after P6/P7, baseline,
  inventory approval, and defined native verification.
- Test rationalisation beyond organisation/inventory is unauthorised:
  classification (RETAIN/CONSOLIDATE/PARAMETERIZE/RELOCATE/REPAIR/
  DEFER/REMOVE) requires proof another retained test covers the same
  invariant including failure conditions. Protected coverage (schema
  compat/migration, journal replay, undo/inverse completeness,
  validation, persistence/ack ordering, generation fencing, native
  and browser save semantics, S01–S17, renderer lifecycle) is never
  deleted to reduce count or runtime.
- Finding 10 is amended: **every extraction PR requires all required
  deterministic hosted suites green**; relevant targeted native
  scenarios run when native behaviour is affected; the **full native
  qualification runs at the integrated release boundary** (and after
  any cross-cutting native change that cannot be isolated).
- No schema, archive-format, command, journal, or public-protocol
  changes for cleanup. No git history rewrites, no evidence removal,
  no alpha.8 tag/publication, no Phase 4 work.
- Review: same-agent fresh-context review finds implementation mistakes
  but cannot establish independent completeness. The maintainer is the
  accountable reviewer: full production-diff read, assertion-diff
  inspection, invariant check against specifications, actual CI/native
  evidence inspection, 30–60 min normal budget (split the PR rather
  than skip review). The external-tester gate remains **waived, not
  passed**, for alpha.8 if no tester is available; it must be revisited
  before any stable release.
- Schedule: no external alpha.8 date commitment. No fabricated
  P50/P80. Optional scope slips first; the release date slips before
  any correctness gate is weakened.

### Success criteria (measurable)

- Sustained-phase attribution memo merged (classification + evidence).
- P6: retirement-ordering defect fixed; acceptance cases pass
  (load fail → not retired; activation fail → not retired; success →
  eligible; retirement fail → observable, evidence preserved; stale
  generation → rejected; external destination change → conflict
  guarantees intact).
- P7: picker-input-then-reselect and reselect-during-preview Playwright
  cases pass on available renderers.
- Ratchet: `cargo run -p xtask -- check-file-sizes` green on `main`
  with recorded baselines; over-threshold files cannot grow.
- Inventory: responsibility map, test-to-invariant classification, and
  exact per-extraction verification matrix approved before extraction.
- P8 exit (unchanged): save-pipeline extraction landed on the actual
  production path; appearance gate satisfied; full local + hosted
  suites green and renewed native qualification 27/27 on the alpha.8
  candidate.

### Load-bearing assumptions

| #   | Assumption                                                                | Type                         | If false                                                 | Validation                                  |
| --- | ------------------------------------------------------------------------- | ---------------------------- | -------------------------------------------------------- | ------------------------------------------- |
| 1   | Sustained-phase stall is attributable within a bounded review             | Estimate                     | Journal/recovery extraction stays blocked; schedule void | Attribution memo (App. B)                   |
| 2   | A testable seam for P6 exists or is small                                 | Unknown until seam inventory | P6 grows; re-estimate                                    | Seam inventory (App. C)                     |
| 3   | Deterministic suites can prove behaviour parity for mechanical extraction | Hope until mapping approved  | Extraction authorisation withheld                        | Per-extraction verification matrix (App. E) |
| 4   | Solo maintainer review (30–60 min/PR) catches inventory blind spots       | Accepted risk                | Correlated agent errors ship                             | Evidence pack + spec-based check per PR     |

### Residual risks (ranked)

1. **Unattributed sustained-phase failure** — latest run PASS 10 /
   NOTRUN 17 / INFRA 1 (`recovery pending stuck at 10 after 240s`).
   Likelihood unknown; impact high (blocks recovery extraction and
   alpha.8 qualification). Mitigation: bounded attribution review.
2. **Same-agent correlated blind spots** in inventory/review. Impact
   medium-high. Mitigation: maintainer spec-based review; deterministic
   suites as the uncorrelated floor.
3. **Bus-factor-one.** Impact high, likelihood n/a (structural).
   Mitigation: small revertible PRs, immutable evidence, no history
   rewrites.
4. **External-tester waiver** carried since M02.5. Impact medium.
   Mitigation: explicit waiver recording; mandatory revisit before
   stable.

### Cheapest next test

The attribution review itself: targeted probes across mutation
admission → pending-journal accounting → checkpoint scheduling →
native IPC → persistence/ack → WebDriver liveness. A timeout alone
does not establish infrastructure attribution; a later passing probe
does not erase the original failure.

### Kill / pivot criteria

- Attribution unresolved after 2 working days → record blocker, stop
  repeating identical probes, continue only non-dependent work.
- 10-working-day save-pipeline tranche ends without the approved
  boundary on the production path, green deterministic suites, and
  passing targeted native verification → stop optional extraction;
  one ≤5-day extension only with demonstrable progress. Never
  substitute easier extractions. If the save-pipeline extraction
  proves unsafe/disproportionate, amend the exit criterion by explicit
  decision — never silently declare P8 complete.
- Any application-side journal/recovery defect → mandatory remediation
  before affected extraction; alpha.8 qualification does not inherit
  the alpha.7 exception.

### Reversibility

Two-way door at PR granularity: each extraction is independently
revertible; archive/schema/journal compatibility is preserved; history
and evidence are never rewritten. Cost to reverse grows only if the
tranche gate (above) is bypassed — which this record forbids.

## Appendix B — Sustained-phase attribution review (2026-12-14, bounded)

Scope: source inspection + preserved evidence only. No full native
qualification reruns (per Appendix A execution budget).

### Evidence (preserved, immutable)

| Attempt                                                               | Source              | Signature                                                                                                                | Classification in evidence |
| --------------------------------------------------------------------- | ------------------- | ------------------------------------------------------------------------------------------------------------------------ | -------------------------- |
| 1 (`20261213T192438Z-ea532f4`)                                        | `ea532f4` (alpha.7) | A1–B0 PASS, then WebView2 session deleted during sustained draws; no WER entries; memory healthy                         | INFRA                      |
| 2 (`20261214T065611Z-ea532f4`)                                        | `ea532f4`           | Same signature at sustained start: WebDriver remote-closed                                                               | INFRA                      |
| 3 (`20261214T065839Z-dbfec47` tree, binary `CD0D548A` from `ea532f4`) | alpha.7 binary      | All 1,400 draws completed; `wait_settled` timed out: displayed `Recovery pending (10)` stuck for 240 s; N1–N14/M1 NOTRUN | INFRA (see below)          |

Attempts 1–2 (session/WebDriver death mid-draws) and attempt 3
(draws complete, pending-display stall) are **distinct signatures** and
are not merged into a single infrastructure bucket.

### Attempt 3: what the record does and does not prove

The attempt-3 commit message states a targeted 1,400-draw probe on the
same binary settles in ~1 s and records the stall as infrastructure-side
timing. **No preserved probe evidence exists in the repository**
(no probe script/output under `tests/` or `docs/`). Per the Appendix A
rule — a timeout alone does not establish infrastructure attribution,
and a passing later probe does not erase the original failure —
attempt 3 is therefore **not** confirmed infrastructure attribution.

### Code-inspection loci (reachable, trigger unobserved)

The stall readout is the header's React `recoveryPendingCount`, parsed
from DOM text by the harness (`native_runtime_qualification.py:482-487`),
not the engine's `pending_journal_count()` directly. In
`EditorShell.tsx` `flushRecoveryQueue` (lines 534–631):

1. **No reschedule after failure.** The catch path (622–630) records the
   error and pending count, then exits; the only retrigger is the next
   committed transaction (`handleTransactionCommitted`, line 1139).
   `wait_settled` makes no further edits, so a transient append/
   compaction IPC failure at the end of the draws would present exactly
   as a permanent stall.
2. **Crossed-batch exit.** If boundary-crossing compaction returns
   null (584–587), the loop breaks with `flushNeeded` set but exits;
   `maybeCompactRecovery` retries compaction at most once. A null from
   generation/engine change after the await (514) or compaction
   re-entrancy (497) is not rescheduled.
3. **Stale display on mismatch paths.** Batch appends that fail the
   generation/document recheck `continue` (608–614) without refreshing
   the pending count; if no further flush is needed the loop exits with
   the header showing the pre-ack count. Successful paths do refresh
   (598, 618).
4. **`ack_journal_revision` silently no-ops on document-id mismatch**
   (`crates/vekta-wasm/src/lib.rs:2619-2622`); guarded by the flush
   recheck, but combined with (3) leaves engine pending > 0 with no
   scheduled retry.

None of these is proven to be the attempt-3 trigger: the preserved
evidence contains no `recoveryError` text (rendered only as the pending
indicator's `title`, `EditorShell.tsx:2697`), no engine pending count,
no flush-queue state, and no native log at the stall.

### Classification

**UNRESOLVED** for attempt 3. Attempts 1–2 remain infrastructure-classified
session deaths for their own signatures. No application defect is
confirmed; equally, infrastructure attribution is not established for
the pending stall. Consequences per Appendix A: zero native-affecting
extractions authorised; recovery/journal/persistence extraction blocked
until a future instrumented probe captures, at stall: `recoveryError`,
engine `pending_journal_count()` via JS, and flush/compaction state.
That probe is a separate harness decision — this review does not
authorise rerunning the full suite hoping for a different outcome.

### Instrumented probe execution (2026-12-14, one bounded run)

A `--sustained-probe` mode was added to
`tests/native/native_runtime_qualification.py` (fresh boot, 1,400
draws, then 5 s sampling of DOM pending, recovery-error title, live
revision, persisted snapshot/journal revisions, active doc/generation;
classification distinguishes persisted-drained-but-display-pending from
actually-unflushed). Exactly one run was executed against a freshly
built release binary (run `20261214T091332Z-65c878d21047-pid23284`,
evidence preserved immutably in `tests/native/evidence/`).

**Outcome: INCONCLUSIVE (INFRA at boot).** The WebDriver session was
created and the webview body appeared, but no editor/dialog boot state
was reached within 90 s (`TimeoutError: timed out waiting for boot
state`), yielding zero samples. A direct binary launch afterwards stayed
alive without completing recovery-session activation within 20 s under
then-current machine load. No locus above was triggered, confirmed, or
excluded. Per the authorisation, the probe is not repeated and no
full-suite rerun was made: the extraction blocker is **retained**, the
evidence is preserved, and the four loci remain separate, source-proven
reachable paths with unobserved triggers. No deterministic application
defect was established by probe evidence, so no correctness fix was
authorised from this probe; any future fix to the no-reschedule paths
must be scoped and evidenced separately (it borders the blocked
save-pipeline extraction).

### Successful bounded probe in post-reboot environment (2026-12-14)

Executed under the follow-up authorisation (steps 1–5), after a machine
reboot (last boot 2026-12-14 15:56; ~3.6 GB free RAM at assessment).

- **Step 2 (direct startup, no WebDriver): PASS.** Correctly built
  release binary reached the editor (`Untitled - Vekta`) in <1 s,
  activated its recovery session (active.json + generation marker +
  snapshot), and retired cleanly on graceful close.
- **Step 3 (WebDriver independence): PASS, with a build-method finding.**
  Initial diagnostic showed the WebView2 page at
  `chrome-error://chromewebdata/` with `ERR_CONNECTION_REFUSED` to
  localhost: the manually `cargo build --release`-produced binary did
  not embed `dist/` assets (0 asset strings) and pointed at the dev
  URL. This explains both earlier inconclusive probe boots — they used
  manually built binaries. It is **not** an application startup defect
  and not harness flake: the canonical `pnpm tauri build` binary embeds
  assets correctly. With that binary, a WebDriver session reached the
  editor in 9 s (`tauri.localhost`, canvas present, header
  `Recovery synced`, WASM loaded).
- **Steps 4–5 (one bounded instrumented probe): PASS / SETTLED.**
  Run `20261214T114516Z-fd02777dc349-pid3344` (source `fd02777`, binary
  SHA-256 `e1dfbc7e…`, evidence + full samples preserved in
  `tests/native/evidence/`): 1,400 sustained draws (live revision
  1353); at draws-complete DOM pending was 6 with snapshot at 1076 and
  274 journal records; within one 5 s settle interval DOM pending
  reached **0**, snapshot compacted to **1353**, journal drained to
  **0**; recovery-error title was null at every sample (error path
  never taken) and the active generation never changed. SP0/SP1 PASS
  (harness exit 3 reflects NOTRUN padding in probe mode, not a probe
  failure).

Interpretation bounds: current-source correctness is now established
independently (deterministic queue evidence from PR #63 plus this
sampled native probe). This does **not** retrospectively attribute
historical attempt 3 — different binary, no accumulated full-suite
session load, and the queue fixes have since landed. The historical
verdict remains **UNRESOLVED** above. Evidence is returned for the
save-pipeline extraction authorisation decision; the ten-day tranche
has not been started by this probe.

## Appendix C — P6 seam inventory and remediation (2026-12-14)

### Seam inventory

| Boundary                                         | Existing seam                                                                                                    | P6 use                                                                                                                                                                  |
| ------------------------------------------------ | ---------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Frontend lifecycle (`EditorShell.tsx` callbacks) | No unit-test harness; Playwright drives the browser build where `isTauriRuntime()` gates retirement out entirely | Ordering extracted to pure helper `switchDocument` (`src/lib/recovery-switch.ts`); ordering locked by pure Playwright spec `tests/ui/recovery-switch.spec.ts` (6 tests) |
| WASM engine (`load_document_json`)               | Throws `JsValue`; no mock seam; Rust acceptance tests exercise the real engine                                   | No new production fault-injection interface added (per Appendix A)                                                                                                      |
| Native bridge (`src/lib/tauri-bridge.ts`)        | Thin `invoke` wrappers                                                                                           | One wrapper added: `recoveryRetirePreviousAfterSwitchNative`                                                                                                            |
| Native store (`src-tauri/src/storage.rs`)        | Deterministic `storage_tests.rs` harness (40 tests)                                                              | **Chosen seam**: `retire_document_after_switch` + `retire_after_switch_preserves_successor_and_fences_stale_generation`                                                 |

### Structural finding that shapes the fix

Active-recovery metadata is a **singleton** (`active.json`); activating
the successor session overwrites the previous document's generation
(`storage.rs:583-618`), and `retire_document` requires the generation
to still be the active one (`storage.rs:909-921`). Simply moving the
frontend retire call after activation would therefore always fail
generation fencing. P6 instead: (1) loads and activates first, then
(2) retires the previous document via `retire_document_after_switch` —
generation-verified when the document is still active, successor-meta
preserving when a switch completed — with the switch serialized by the
frontend lifecycle queue. Deterministic storage test proves successor
recovery/active metadata survive and stale generations stay fenced.

### Retirement call-site inventory (all paths reviewed)

| Site                                     | Finding                                                                                                                                                                                             | Action                                                          |
| ---------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------- |
| `reloadFileConflict` (`EditorShell.tsx`) | Finding 9: retire before load (was line 1568 pre-P6)                                                                                                                                                | Fixed via `switchDocument`                                      |
| `executeOpenSession`                     | Same ordering defect (was line 1463)                                                                                                                                                                | Fixed via `switchDocument`                                      |
| `executeNewSession`                      | Same class: retire before `new_untitled`/activate (was line 1284)                                                                                                                                   | Fixed via `switchDocument` (Tauri path; browser path unchanged) |
| `executeCloseApp`                        | Retire then confirm-close: intended clean-shutdown semantics                                                                                                                                        | Unchanged                                                       |
| Discard-recovery                         | Activate same document with fresh generation, then retire it                                                                                                                                        | Unchanged (order already safe under its generation)             |
| Degraded-original prompt ("Keep files")  | Clears `degradedOriginalRef` (now ≈line 3315): cannot re-prompt; evidence files remain on disk; dialog text states keeping is safe. "Remove" failure surfaces a status error and preserves evidence | Reviewed; no change in P6 scope                                 |

`recoveryRetireDocumentNative` (pre-switch retirement) remains in use
only where its ordering is correct (close/discard paths above).

### Acceptance evidence

- Load failure → retirement never attempted; activation failure →
  retirement never attempted; success (different document) → retire
  last; same document → skipped; stale → skipped; retire failure →
  returned in outcome for caller to surface — `recovery-switch.spec.ts`
  (6/6 pass, 2026-12-14).
- Successor preservation + stale fencing + empty-generation rejection
  — `retire_after_switch_preserves_successor_and_fences_stale_generation`
  (pass, 2026-12-14).
- External destination change → fingerprint recheck in
  `reloadFileConflict` still precedes the switch and returns without
  touching recovery (unchanged code path).
- Native end-to-end (N10b retirement prompt) remains a release-gate
  scenario; not run in this batch (Appendix B block).

Fingerprint guarantee boundary documented in
`docs/testing/scene-recovery-validation.md` ("detection, not
prevention; not atomic CAS").

## Appendix D — P7 inspector regression coverage (2026-12-14)

Added to `tests/ui/fill-opacity-selection.spec.ts` (now 7 tests; 7/7
pass 2026-12-14, Chromium CPU-renderer fixture — GPU frame proof remains
in `crates/vekta-wasm/tests/inspector_preview_selection_acceptance.rs`):

1. **Reselect during picker input** resolves the previewed color
   exactly once (revision +1, hex `#00FF00`, no double-commit on a late
   picker `change`).
2. **Programmatic cross-field focus**: hex typed, alpha focused
   programmatically — hex blur commits hex at the committed alpha
   (+1, alpha still 100), alpha edit commits separately (+1, combined
   `#00AA444D`); undo steps alpha → hex. This locks the unified-pending
   semantics in `InspectorPanel.tsx` `FillSection` (lines 1212–1338:
   blur/Enter on either field commits the combined pending RGBA;
   picker `input` previews bypass the dirty set and resolve through the
   engine preview path on selection).

## Appendix E — P8 read-only inventory and verification mapping (2026-12-14)

Execution status: **inventory only; no production extraction performed
or authorised by this appendix.** Line counts are the ratchet checker's
physical-line counts at baseline recording (Appendix F).

### Files over the 1,000-line limit (8)

| File                                | Lines | Responsibility map (principal blocks)                                                                                                                                                                                                                                                                               | P8 disposition                                                                                                                                                |
| ----------------------------------- | ----: | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `crates/vekta-wasm/src/lib.rs`      | 3,678 | Types/state 40–417; camera/views 521–750; tools+gestures 751–1853 (`pointer_down/move/up` bulk); inspector preview 1854–2032; rulers/scope/align/group/clipboard/pages 2033–2558; selection/undo/journal/archive bindings 2559–2762; render 2763–2857; second impl (hit-test/camera) 2881–3368; helpers+tests 3369+ | Primary target; candidate splits by block above; **blocked** by Appendix B                                                                                    |
| `src/components/EditorShell.tsx`    | 3,364 | Single `EditorShell` component (252–3364): queues 471–484; recovery flush/compaction 488–676; save pipeline `executeSerializedSave` 773–1032; autosave 1033–1105; transaction intake 1106–1256; lifecycle new/open/close/conflict 1279–1665; commands/clipboard/actions 1666–1738+; render JSX remainder            | Primary target; tranche 1 = save-pipeline extraction (below); **blocked** by Appendix B                                                                       |
| `crates/vekta-core/src/command.rs`  | 1,996 | `Transaction`/`EditorCommand`/inverses 16–240; depth/capacity guards 242–340; `apply_transaction_atomic` 341–1676; `apply_inverse_actions` 1677–1749; structural helpers 1750–1996                                                                                                                                  | Inventory-only: cohesive atomicity core; splitting by command kind would scatter the atomic boundary. Cohesive-exception candidate pending tranche-2 decision |
| `src/components/InspectorPanel.tsx` | 1,603 | `InspectorPanel` 70–198; `NodeInspector` 199–710; `PageInspector` 711–1004; `MultiSelectInspector` 1005–1184; `FillSection` 1187–1600 (incl. duplicated `DEFAULT_FALLBACK_SOLID` at 1185)                                                                                                                           | Primary target after tranche 1; appearance-contract duplication removal implemented 2026-12-14 (Appendix F)                                                   |
| `src-tauri/src/storage.rs`          | 1,558 | Errors/types 24–105; bounded IO/assets 106–249; archive save/open+fencing 250–517; `RecoveryStore` 518–1486 (sessions, snapshots, journal, compaction, retire, pending/degraded recovery); revision helper 1487+                                                                                                    | Inventory-only except P6 (done, Appendix C)                                                                                                                   |
| `crates/vekta-core/src/model.rs`    | 1,470 | IDs/colors 32–236 (incl. `DEFAULT_RECT_FILL` 59,130,246 at 126); node/page/frame/group/rect types 237–486; `Document` + validation 487–1450                                                                                                                                                                         | Inventory-only except appearance contract                                                                                                                     |
| `crates/vekta-core/src/session.rs`  | 1,311 | Degraded-recovery types 21–265; snapshot pruning/budgets 266–342; view types 343–452; `EditorSession` 453–1311 (apply/undo/redo/journal/snapshots)                                                                                                                                                                  | Inventory-only (cohesive-exception candidate)                                                                                                                 |
| `crates/vekta-core/src/ops.rs`      | 1,114 | Snap engine 17–300; command builders (align/distribute/resize/inspector/rotate) 301–731; preview validation/application 732–932; OBB resize/group builders 933–1114                                                                                                                                                 | Inventory-only                                                                                                                                                |

### Tranche-1 candidate: save-pipeline extraction (mapping, blocked)

Boundary to extract from `EditorShell.tsx` into the actual production
path (ownership: save-queue admission `enqueueSave` 473; serialized
execution `executeSerializedSave` 773–1032 incl. bounded recovered-path
retry, destination authorization, conflict handling, revision ack,
dirty transitions; browser FSAccess/download semantics; `performSave`
1270; conflict surface 1554–1575). Preconditions before authorisation:
Appendix B attribution resolved or invariably-scoped exemption recorded;
exact function-level mapping reviewed; maintainer evidence pack.

Verification mapping for tranche 1 (exact identifiers):

- Deterministic: `cargo test --workspace` (incl. `core_tests.rs` 87,
  `storage_tests.rs` 40); `cargo run -p xtask -- check-file-sizes`;
  `pnpm run typecheck`, `lint`, `format:check`, `build`.
- Playwright: `editor-workflows.spec.ts` (20), `browser-filesystem.spec.ts`
  (10), `recovery-boundary.spec.ts` (4), `web-platform.spec.ts` (3).
- Native targeted (release-gated while Appendix B unresolved):
  A5, A6, A8, N9, N10b, N14. Full native qualification only at the
  alpha.8 boundary (27/27 incl. N14) per amended Finding 10.

Later candidates (inventory-only until tranche 1 closes): wasm gesture/
render split (Playwright `gesture-multipointer`, `renderer-lifecycle`,
`infinite-canvas`; native A1–A4, N11); Inspector `FillSection` split
(Playwright `inspector-color`, `fill-opacity-selection`; native A4).

### Test-to-invariant classification (this batch)

**RETAIN all** existing coverage; no CONSOLIDATE/REMOVE candidate is
authorised or proven. Evidence basis: every Rust test name in
`core_tests.rs` (87) and `storage_tests.rs` (40 incl. the new P6 test)
maps to a named invariant group (schema/archive compatibility,
journal replay/chain/budgets, undo/inverse completeness, bounds/
depth/atomic rollback, S06 placement, revision-exhaustion, fenced
save, generation fencing, degraded recovery, asset staging S14);
Playwright suites map per-spec in Appendix E table above (72 tests
incl. 6 pure `recovery-switch` ordering tests and 2 new P7 tests);
native scenarios N0–N14/A1–A8/B0/M1 (27 records) retained with
immutable evidence. Absence of historical failure was not used as
redundancy evidence for any test.

### Reference class (P1–P5 actuals from git)

| PR  | Content              | Branch commits | Fix commits | Merged     |
| --- | -------------------- | -------------: | ----------: | ---------- |
| #52 | M02.9 plan           |              3 |           0 | 2026-12-13 |
| #53 | P1 harness hardening |             16 |          12 | 2026-12-13 |
| #54 | P4 save pipeline     |              9 |           6 | 2026-12-13 |
| #55 | P2 browser save      |              4 |           1 | 2026-12-13 |
| #56 | P5 archive ingress   |              1 |           1 | 2026-12-14 |
| #57 | RC evidence          |              2 |           0 | 2026-12-14 |

All P1–P5 work landed within a single 2-day calendar window with
interleaved branches and continuous maintainer+agent execution; no
active-effort records exist. Calendar duration is therefore not an
effort reference class, and **no calibrated forecast is issued**.
Conditional planning ranges from the grill record (16–32 working days
across P6–P8 + qualification, correlated, infra excluded) remain
planning bounds only; P6 actuals in this batch (storage change +
frontend ordering + 13 new tests) are recorded in Appendices C–D for
any future estimate to use. CI duration was not measured in this batch
(CI optimisation remains first-to-slip optional scope); no CI claim is
made.

## Appendix F - File-size ratchet implementation (2026-12-14)

- `xtask check-file-sizes`: scans hand-written production Rust/TS/TSX
  (`crates/*/src`, `src` excl. generated/wasm-pkg, `src-tauri/src`,
  `xtask/src`); 1,000-physical-line limit; baselines in
  `xtask/file-size-baseline.tsv` (`path, max_lines, rationale, owner,
  revisit` — the 8 files in Appendix E at their recorded ceilings).
  Over-ceiling growth, missing/stale baselines, and missing files all
  fail with nonzero exit. 5 deterministic unit tests in `xtask`.
- Wired into the required Verify workflow
  (`.github/workflows/ci.yml`: "Check production file sizes
  (1,000-line ratchet)").
- First green run 2026-12-14: **48 candidate files, 8 baseline
  exceptions, exit 0.** The ratchet applies from this change; no claim
  of earlier enforcement is made.
- Appearance contract **implemented** 2026-12-14 (separate PR): Rust
  core is authoritative (`RgbaColor::DEFAULT_RECT_FILL` plus
  `DEFAULT_STROKE = None`, `DEFAULT_OPACITY_ALPHA = 255`,
  `DEFAULT_CORNER_RADIUS = 0.0` in `model.rs`, re-exported from
  `vekta-core`); frontend consumes `src/lib/appearance.ts` and the
  independent `59,130,246` literal was removed from `InspectorPanel`.
  Consistency locked by Rust test
  `appearance_contract_defaults_are_the_single_source` and Playwright
  `appearance-contract.spec.ts` (parses the Rust source). Stroke and
  corner radius have no document-model attribute yet, so their defaults
  record current behaviour (no stroke, square corners) for M03a to
  consume; no Phase 4 design was introduced and no rendering,
  serialization, or compatibility behaviour changed.

## Appendix G - Production binary construction requirement (2026-12-14)

Native qualification/probe binaries **must** be built with the
canonical Tauri production build (`pnpm tauri build`/: `--no-bundle`
for a bare executable), which runs `beforeBuildCommand` and embeds
`frontendDist` assets. Plain `cargo build --release` does **not**
embed assets (verified: 0 asset strings; WebView2 falls back to the
dev URL and fails `ERR_CONNECTION_REFUSED`) and must not be accepted
as equivalent release-binary construction. This explains the two
inconclusive probe boots of 2026-12-14 (build method, not application
or harness failure) and is documented normatively in
`docs/testing/native-qualification.md`. Historical RC attempt 3
remains **UNRESOLVED**; nothing here attributes it to the corrected
recovery-queue defects.

## Appendix H - P8 save-pipeline extraction tranche record (2026-12-14)

Baseline locked at `dc5a052`. The save pipeline was extracted from
`EditorShell.tsx` into `src/lib/save-pipeline.ts` (`SavePipeline`),
wired through explicit injected dependencies (engine/generation
getters, fencing revalidation, native picker/save, browser FSAccess
operations, state setters bundled per-field in the shell, ack only
after durable persistence). The recovery-flush queue remains the
separate `RecoveryFlushQueue` coordinator. No schema/archive/recovery
format change; no file-size ceiling was raised for the extraction
(`EditorShell.tsx` shrank; the new module is under the limit).

Deterministic verification: `save-pipeline.spec.ts` 15/15 new
behaviour-preservation tests (native success ordering, picker cancel,
phase errors, conflict, recovery-warning, generation fencing, S13
manual retry + autosave silence, autosave eligibility, FSAccess
binding/fingerprint/cancel, Download Copy, single-owner queue,
performSave ordering); full workspace cargo tests, clippy, lint,
typecheck, format, and targeted Playwright (62 passed) green.

Native targeted verification (canonical binary, full harness run
`20261214T131103Z-dc5a052d941d-pid27504`, evidence preserved):
A5 PASS, A6 PASS, N9 PASS, N10b PASS, sustained phase completed
(25 PASS / 0 INFRA overall). **A8 BLOCKED and N14 FAIL are
reopened-dialog typing/readback automation failures** (5 attempts
exhausted; first-dialog typing passed in the same run, the S13 retry
dialog demonstrably appeared, sentinel file unchanged). Two
follow-up targeted probe attempts reproduces the same reopened-dialog
readback pathology (plus one ownership-refusal INFRA from leftover
test recovery, also preserved); foregrounding the app window did not
change it. This is an environment dialog-automation limitation, not
an extraction regression (picker invocation and retry loop are
unchanged and proven by the passing first-dialog/retry-appearance
evidence), but strictly the tranche criterion "required targeted
native verification passes" is **not fully met for A8/N14** in this
environment. Tranche completion therefore remains for maintainer
decision: accept the deterministic + first-dialog evidence, or extend
the tranche for re-verification in a quiesced desktop session. The
ten-day clock outcomes and any extension decision are recorded by
that decision, not by this extraction.

**Extension outcome (2026-12-15):** the maintainer approved one
bounded extension re-verifying only A8/N14 (original BLOCKED/FAIL
records preserved above). Canonical binary SHA-256
`0aae987dd78b04c1d801bac8217b1a02e3376729009608459959aafd2978df37`
(embedded assets verified). With the app window foregrounded and a
settled session before dialog interaction: **A8 PASS** (save and open
dialogs read back, reopened hash matches). **N14 still FAIL at the
third dialog only**: first-dialog readback ✓, bounded-retry dialog
appeared ✓, sentinel unchanged ✓, queue accepted the fresh Ctrl+S
(dlg3 opened) ✓ — but typing into the reopened dialog failed
readback after the harness's bounded attempts, so the final
file-write/mtime proof could not complete in this environment
(evidence `20261214T-targeted-a8n14-pid31328.json`). Per the
extension terms, native attempts stop here: no further retries. N14
remains automation-blocked (not an application defect on present
evidence — picker invocation, in-task retry, and queue responsiveness
are all positively demonstrated); closing the tranche requires an
explicit maintainer qualification exception for N14, or a future
re-verification in a demonstrably reliable dialog-automation
environment. Deterministic S13/retry/serialization coverage
(`save-pipeline.spec.ts`) and native N9 PASS remain the standing
regression evidence for the underlying behaviour.

**Maintainer qualification exception (2026-12-15):** the maintainer
grants an explicit exception for N14 at the P8 tranche boundary,
based on: deterministic S13/retry/serialization coverage
(`save-pipeline.spec.ts`, PR #63 queue tests), native N9 PASS, the
full-run evidence that the bounded-retry dialog appears and the
queue remains responsive (fresh Ctrl+S accepted), sentinel
integrity, and repeated reopened-dialog readback failures localized
to this environment's dialog automation. All original FAIL/BLOCKED
records are preserved; N14 is **not** classified PASS. The P8
extraction tranche is closed on this basis. This exception applies
only at the tranche boundary: N14 remains in the full alpha.8
native qualification scope and is **not** carried forward to the
release qualification gate.

**Alpha.8 RC qualification attempt (2026-12-15, candidate
`c6ee4f5`): NOT QUALIFIED — 27/27 not met.** Canonical
`pnpm tauri build` binary SHA-256
`c3620e82ffde87813e83a843f6dae4aa09cafac1e3dab3fcc883de5e083a95cc`
recorded in evidence; installer SHA-256
`fc14729f0a31164456c9d35f0ac7da16a3fff09ded754a9045f779032e7fe81d`.
Full native run `20261215T080953Z-c6ee4f51265c-pid24892` (evidence
preserved): **22 PASS / 2 FAIL / 2 BLOCKED / 1 NOTRUN / 0 INFRA**.
All recovery/journal scenarios pass (N1–N6, N8–N13 incl. sustained
1400 edits snapshot==live==1400, N4 pending=0 journal=0); installed
smoke passes (silent NSIS install of 0.2.0-alpha.8, launch to editor,
recovery activation + graceful retire, clean uninstall). The
non-passes are again dialog-automation class: A5 BLOCKED
(filename readback mismatch), A6 NOTRUN (consequential), A7 BLOCKED
(consequential close guard), A8 FAIL, N14 FAIL (reopened-dialog
typing; retry dialog appearance and sentinel integrity as before).
Because the tranche exception explicitly does not carry to the
release gate, alpha.8 is **not tagged** on this evidence. Closing
the release gate requires either a clean 27/27 run in a demonstrably
reliable dialog-automation environment (quiesced desktop, app
window foregrounded throughout) or a fresh explicit maintainer
decision at the release gate. Historical attempt 3 remains
UNRESOLVED and is unrelated to these dialog-automation results.

**Final RC run (2026-12-15, quiesced desktop, unchanged binary
`c3620e82…`): 26 PASS / 1 FAIL / 0 BLOCKED / 0 NOTRUN / 0 INFRA**
(run `20261215T084320Z-004fff910127-pid28552`, source `004fff9` —
docs-only delta from `c6ee4f5`, same binary). With unrelated
foreground windows minimized: A5, A6, A7, A8 all PASS (dialog
readback first attempt, reopened hash match). The sole failure is
N14, again only at the third dialog: dlg1 readback ✓, bounded-retry
dialog appeared ✓, retry cancelled ✓, fresh Ctrl+S accepted (dlg3
opened, queue responsive) ✓, sentinel unchanged ✓ — but typing into
the reopened dialog failed readback after 5 attempts
(`initial_name` pre-filled with the sentinel path), so the harness
file-write/mtime proof could not complete. No application-side
regression is established by this evidence; picker invocation, the
in-task S13 retry, and queue liveness are positively demonstrated
in the same run. Per the final-run authorisation, attempts stop
here: 27/27 is **not** met, alpha.8 is **not tagged**, and the
release gate returns to the maintainer for an explicit
qualification-exception decision covering N14 only (the tranche
exception does not itself carry forward). All runs' records are
preserved.

**Release-gate exception (2026-12-15, maintainer):** an explicit
exception is granted for N14 at the alpha.8 release gate. N14
remains **FAIL** in both RC runs (22/27 and 26/27 records preserved
verbatim); this exception does not reclassify it. Basis: the
failure is localized to typing into a reopened native save dialog
after cancellation (readback mismatch across all attempts in this
environment), while the application behaviours N14 exists to prove
are positively demonstrated — dlg1 readback and access-denied
trigger ✓, bounded in-task retry dialog appears ✓, retry cancel
returns without deadlock ✓, fresh Ctrl+S accepted ✓, sentinel file
unchanged ✓ — and are deterministically locked by
`save-pipeline.spec.ts` S13/serialization tests plus native N9 PASS.
The annotated tag `v0.2.0-alpha.8` is placed on qualified candidate
`c6ee4f5` (binary `c3620e82…95cc`); the release workflow's draft is
verified (installer, checksums, notes) before any publication by
the maintainer. N14 coverage is retained in the suite and this
exception must be revisited before any stable release. M02.9
formally closes upon maintainer publication of alpha.8; M03a
development is authorized thereafter.

**Closure record (2026-12-15):** `v0.2.0-alpha.8` was published by
the maintainer (draft verified in the previous paragraph; release
notes finalized by the maintainer). M02.9 is formally closed.
Exit-criteria disposition: Findings 1-10 resolved (P0-P8, PRs
#52-#65); browser storage/save semantics, fingerprint boundary,
appearance contract, file-size ratchet, immutable evidence, and
honest harness exits all landed; full RC qualification ran twice
(22/27, then 26/27 final) with installed-app smoke PASS — the sole
non-pass is N14 under the explicit release-gate exception above
(dialog-automation limitation; application behaviours positively
demonstrated). No schema, command, journal, or recovery-format
changes were made in this milestone. M03a (Phase 4) development is
authorized from this closure; the N14 exception and the historical
attempt-3 UNRESOLVED verdict carry forward as recorded risks,
with the exception to be revisited before any stable release.

**Draft verification (2026-12-15):** annotated tag
`v0.2.0-alpha.8` pushed on `c6ee4f5`; release workflow run
`49507982576` succeeded and produced a **draft prerelease**.
Verified: installer `Vekta_0.2.0-alpha.8_x64-setup.exe` SHA-256
`e1b8e0d9335266bd0d9e277aafb900ec6b59d7cfb1a22284b2b9c31215339356`
matches downloaded-file hash and `SHA256SUMS.txt`; SPDX SBOM and
SBOM/provenance attestations present; notes are the workflow's
auto-generated PR list (maintainer to review/edit before
publishing). The draft is **not published** by this record —
publication is the maintainer's deliberate step per the release
runbook, after which M02.9 formally closes. Full native qualification is
deferred to the alpha.8 release candidate as planned.
