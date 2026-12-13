# M02.9 — Reliability and Architecture Consolidation (target: v0.2.0-alpha.8)

Status: investigation complete at source level; implementation NOT started.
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
