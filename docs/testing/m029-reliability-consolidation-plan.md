# M02.9 — Reliability and Architecture Consolidation (target: v0.2.0-alpha.8)

Status: investigation complete at source level; implementation NOT started.
Plan first, per maintainer direction. No new features, no schema changes,
no dependency upgrades in this milestone. All document/command/inverse/
journal/recovery invariants preserved.

Relationship to alpha.7: the fill/opacity flicker fix (PR #51) and the
Pages custom-domain fix are already implemented and must land before the
alpha.7 tag. Findings below that remain open after PR #51 land in
alpha.8 and are listed as known issues in the alpha.7 release notes if
alpha.7 tags first. If the A5 investigation (P0) attributes the failure
to the application rather than dialog automation, the alpha.7 tag is
blocked on that fix regardless of this sequencing.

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

| Run                                                         | Result                                                           |
| ----------------------------------------------------------- | ---------------------------------------------------------------- |
| Pre-fix binary (`370abcf`), full harness                    | 26/26 PASS                                                       |
| Fixed binary, full harness run 1                            | A5/A6 timeout → A7/A8 cascade; N10–N13 session failures (7 FAIL) |
| Fixed binary, full harness run 2                            | Same A5 cluster (7 FAIL)                                         |
| Fixed binary, full harness run 3                            | A5 cluster only (3 FAIL); N10 degraded Save-As passed            |
| Fixed binary, isolated probe (boot → Ctrl+Shift+S → UIA) ×2 | PASS both (file written, 655/652 bytes)                          |
| Fixed binary, probe replicating A1–A4 verbatim then A5      | PASS (file written, 926 bytes; dialog query+type both found it)  |
| Fixed binary, full harness run 4                            | Pending at time of writing                                       |

What this proves and does not prove: boundaries 2–6 work correctly when
exercised standalone, including after the exact A1–A4 sequence. It does
not prove boundaries 1–3 under full-harness session conditions (driver
session age, machine load from accumulated WebView2 orphans, antivirus
scanning of the fresh binary). Runs 1–3 are **not** independent
reproductions of an application fault: run 2 started in run 1's wedged
state, and none of them captured the UIA result dict on the failure path
(the harness records only the exception).

### P0 — instrumented capture (harness-only, no app change)

Before any app change, capture at each boundary in one full run:
dialog query result before typing; UIA `set`/`clicked` values recorded
even on timeout; filename Edit value read back after setting; header/
status text after keys (did the app surface an error?); existence check
across the target path **and** the dialog's default folder (misdirected
save detection); screenshot of the desktop dialog state on timeout.

Decision rules:

- Dialog found + path value correct + Save clicked, file absent, no app
  error → fault at boundaries 2–5 (app/host). Block alpha.7 tag; bisect.
- Dialog found + path value wrong/empty, or wrong dialog claimed →
  harness automation fault. Fix in P1; app code untouched.
- No dialog after keys → keystroke/focus or app command dispatch fault;
  capture activeElement + header to attribute.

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

## Dependency-ordered PR sequence

| PR  | Content                                                                                                 | Depends on                                            |
| --- | ------------------------------------------------------------------------------------------------------- | ----------------------------------------------------- |
| P0  | A5 instrumented capture (harness-only diagnostics run; decision recorded here)                          | —                                                     |
| P1  | Harness hardening (finding 7): exit codes, dialog ownership, value read-back, evidence on failure paths | P0                                                    |
| P2  | Browser save-state honesty (finding 2)                                                                  | —                                                     |
| P3  | Browser autosave fencing/serialization (3) + picker-cancel settlement (4)                               | P2 (same surface)                                     |
| P4  | Save pipeline: recursive-admission deadlock (1) + picker error boundary (5)                             | — (sequence after P2/P3 to avoid same-file conflicts) |
| P5  | Archive ingress bounds (8)                                                                              | —                                                     |
| P6  | Retirement ordering + conflict review fixes/tests (9)                                                   | P4                                                    |
| P7  | Inspector reselect residual tests (6)                                                                   | PR #51                                                |
| P8  | Module extractions (10), incremental                                                                    | P1–P7                                                 |

Sequencing rule: P0 first (it may reprioritize everything if the A5
fault is app-side). P2–P5 are independent of each other except for
same-file ordering in `EditorShell.tsx` (P2 → P3 → P4).

## M02.9 exit criteria

- A5 attributed with boundary evidence; if app-side, fixed and the
  native harness passes cleanly (stable count, exit code honest).
- Findings 1–5 fixed with regression tests; 6 locked by tests; 7–8
  hardened; 9 reviewed with tests; 10 at least the save-pipeline
  extraction landed.
- Full local + hosted suites green on the alpha.8 candidate, including
  renewed native qualification (26/26) and installed-app smoke.
- No schema, command, journal, or recovery-format changes.

Phase 4 (M03a shapes) remains blocked until these criteria are met.
