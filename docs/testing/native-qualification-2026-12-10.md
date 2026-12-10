# Native Windows qualification run — 2026-12-10

Automated native qualification of the M02.5 build on the development
machine, performed by driving the real Tauri/WebView2 application with
OS-level simulated pointer and keyboard input (Win32 `mouse_event` /
`SendKeys`), UIA inspection, and full-screen screenshots verified after
every step. This is **not** a physical-human mouse test and does not close
gate 3 (physical mouse) or gate 12 (external tester); it provides the
native automated evidence for gate 4 and live evidence for gates 6–7.

## Environment

- Build: debug `vekta-desktop.exe` from `feat/m025-qualification`
  (`0.2.0-alpha.5` source), temporary identifier `app.vekta.m025qual`
  (isolated app data, deleted after the run).
- OS: Windows 11 Pro, display 1920x1080 physical at 125% scale.
- Renderer: `vello_gpu` at launch (WebGPU in WebView2).
- Method: fixture drawn natively — `Rectangle 1` (R drag), overlapping
  `Frame 1` (F drag) — then driven through the Layers panel by pointer.

## Layer dragging (gate 4)

| Case                                         | Result          | Evidence                                                                                                                                                             |
| -------------------------------------------- | --------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Sibling reorder, gap release above `Frame 1` | Pass            | Order flipped to `Rectangle 1, Frame 1`; revision r2→r3; canvas stacking updated                                                                                     |
| Undo / Redo of the reorder                   | Pass            | r4 restored original order, r5 re-applied it                                                                                                                         |
| Reparent into frame (center drop)            | Pass            | `Rectangle 1` indented under `Frame 1`, one revision r5→r6; world position preserved exactly (frame 323.3058/215.157 + local −158.6777/−79.3388 = 164.6281/135.8182) |
| Descendant-cycle drop (frame onto its child) | Pass (rejected) | No mutation, revision stayed r6                                                                                                                                      |
| Locked layer drag                            | Pass (rejected) | Lock committed r7 and disabled Inspector fields; drag attempt left hierarchy and revision unchanged                                                                  |
| Visibility toggles in Layers panel           | Pass            | Eye icons hid/showed both rectangles live                                                                                                                            |
| Multi-selection reparent                     | Pass            | Shift+selected both rectangles ("2 items selected"), dragged into `Frame 1`: both indented under it in one revision r16→r17, selection bounds on canvas unchanged    |

## Keyboard and accessibility (UIA)

- Ctrl+ArrowDown on the focused `Rectangle 3` row moved it below
  `Rectangle 2` (one revision, r20), verified in both the panel and UIA.
- UIA tree inspection (the data Windows Narrator consumes) exposes four
  TreeItems named e.g. `Rectangle 2, rectangle`, `Frame 1, frame` with
  correct order and on-screen bounds. Narrator speech itself was not
  audited; a human Narrator pass remains open.

## Renderer recovery (gate 7, partial)

- Manual GPU→CPU switch via the top-bar renderer control mid-edit:
  label became `vello_cpu (Fallback)`; canvas, 2-item selection, and
  revision r17 unchanged. Switching back reattached `vello_gpu`, and Undo
  still worked afterwards (r18).
- Forced adapter failure at startup: relaunching with
  `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--disable-gpu` made WebGPU
  unavailable; the editor automatically fell back to
  `vello_cpu (Fallback)`, rendered correctly, and accepted edits.
- **Not covered:** mid-session WebGPU device-loss/surface-loss injection
  on the native build. There is no injection hook in the shipped engine,
  and none was added for this run. Gate 7 stays open for that case until
  a forced mid-session loss is exercised (Chromium coverage exists in
  Playwright; see `renderer-resilience.md`).

## Save, conflict, and crash recovery (gate 6, live)

- Native Save As through the OS dialog wrote `m025-qual.vekta` (1,017
  bytes); title/dirty state updated (clean at r18).
- External modification (file replaced on disk with the sample project),
  then an edit + Ctrl+S: save was **not** written; the
  "File changed outside Vekta" dialog offered Reload / Save As /
  Overwrite. Choosing Overwrite saved at r19; the file hash changed only
  after approval (`8C7948…` → `0CB19F…`).
- Crash recovery: with an unsaved edit open, the process was hard-killed
  (`Stop-Process -Force`) and relaunched. The "Recover unsaved work?"
  prompt appeared; Recover restored the unsaved rectangle at r21 with all
  prior layers intact, back on `vello_gpu`.

## Known cosmetic issue observed

- The conflict and recovery dialogs display the document path with a
  `\\?\` extended-path prefix artifact (e.g. "\\?\C:\Users\…"). Paths are
  canonicalized to extended-length form somewhere in the native layer and
  shown verbatim. Display-only; decisions and fingerprints are unaffected.
  **Fixed in alpha.6** by stripping the verbatim prefix at the native
  path-normalization choke point; paths already stored by older builds may
  still display the prefix until the document is next saved.

## Still required to close M02.5

1. Physical-human mouse layer-drag pass (gate 3) — checklist in
   `.github/ISSUE_TEMPLATE/windows-qualification.yml`.
2. Forced mid-session WebGPU device-loss/surface-loss on native
   WebView2 (remainder of gate 7).
3. Human Narrator speech pass over the UIA-verified tree (remainder of
   the accessibility gate).
4. One passing external Windows tester report against the published
   alpha.5 installer (gate 12).

## Addendum — same day, gate 7 remainder + installed alpha.5

### Installed release binary (alpha.5)

The machine's installed app was `0.2.0-alpha.4`
(`%LOCALAPPDATA%\Vekta\vekta-desktop.exe`, SHA-256 `ed06f51a…`). The
published alpha.5 installer (SHA-256 `8dfd5cfe…`, matching
`SHA256SUMS.txt` and both attestations verified against commit `34694dc`)
was installed silently over it; installed `FileVersion` then read
`0.2.0-alpha.5`. The release binary was driven natively with isolated
`APPDATA` (user's real recovery data untouched): draw rectangle + frame,
gap-drag reorder (r3, stacking updated), and renderer toggle
GPU→`vello_cpu (Fallback)`→GPU with selection/revision preserved. All
passed on the exact shipped binary.

### Forced mid-session GPU device loss (gate 7 remainder)

A feature-gated fault-injection hook (`force_device_loss`, wasm feature
`fault-injection`, absent from release builds) destroys the active WebGPU
device so the shipped lost-callback recovery path runs. Triggered by
Ctrl+Alt+Shift+L or `?inject-device-loss=1`.

- **Real Chrome (browse automation, real GPU):** draw + select +
  zoom to 125%. Loss #1 → reattached (`vello_gpu`), revision r1,
  `Rectangle 1`, zoom unchanged. Loss #2 → `vello_cpu (Fallback)`, same
  revision/layers/zoom. Post-recovery draw (r2) and Undo (r3) worked.
- **Native WebView2 debug build (OS automation):** same sequence —
  loss #1 reattached, loss #2 landed on CPU fallback with selection,
  transform (X 155.1075 / Y 183.4215), camera (ruler 200–1200), and r1
  unchanged; post-recovery draw + Undo worked.

The runs exposed a recovery dedupe flaw (identical reason string from a
second loss was ignored after reattach); fixed by resetting the dedupe
on successful GPU attach. Playwright carries the same scenario
(`forced GPU device loss recovers without losing edit state`) and skips
where headless Chromium has no WebGPU (CI), as documented in
`renderer-resilience.md`.

## Addendum 2 — real-Chrome drags (browse) + deep UIA audit

Driving the same frontend build in the user's real Chrome via the
`browse` extension (trusted CDP mouse/keyboard input on a real GPU):

- Draw `Rectangle 1` + overlapping `Frame 1` → order Frame, Rectangle (r2).
- Gap-drag `Rectangle 1` above `Frame 1` → order flipped (r3).
- Center-drag `Rectangle 1` onto `Frame 1` → reparented (`aria-level`
  2 under Frame, clipped child visible, r4).
- Descendant-cycle drag (Frame onto its child) → rejected, r4 unchanged.

Deep UIA audit on the native build (the tree Windows Narrator consumes):

- Keyboard ArrowDown in the Layers tree moved actual UIA focus from
  `Frame 1, frame` to `Rectangle 1, rectangle` (verified via
  `AutomationElement.FocusedElement`), complementing the earlier
  Ctrl+Arrow reorder check.
- All 39 buttons expose accessible names: File/Edit/View/Object menus,
  Undo/Redo, Autosave toggle, renderer (`vello_gpu`), Select/Rectangle/
  Frame tools, Add/Delete Page, per-layer Lock/Hide (`Lock Frame 1`,
  `Hide Rectangle 1`, …), zoom controls, and fill swatches named by hex
  (`Set fill #3B82F6`, …). TreeItems announce as e.g.
  `Rectangle 2, rectangle`.

These are still automated inputs, not a physical-human mouse or a
listened Narrator pass; gates 3 and 12 stay open.

## Still required to close M02.5

1. Physical-human mouse layer-drag pass (gate 3).
2. Human Narrator speech pass over the UIA-verified tree.
3. One passing external Windows tester report against a published
   installer (gate 12).
