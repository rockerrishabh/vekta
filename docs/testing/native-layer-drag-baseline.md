# Native Windows layer-drag baseline

Status: diagnostic trace and a narrow UI fix. Native qualification remains open.

## Build and environment

- Comparison release: `v0.2.0-alpha.4`. The installed executable reported this version and its downloaded installer checksum matched the published checksum. The installed executable was not used for the instrumented trace.
- Source: `0fa3c34478aa91fa3d3f4ab157e762630e1a569cc795f9c2209eee951b522a63` (`0.2.0-alpha.4`).
- Trace build: debug build from that source with temporary drag logging and a temporary Tauri identifier. It is not the untouched alpha.4 release binary.
- OS/runtime: Windows 11 Pro, build 26300; WebView2 Runtime `158.0.4370.61`; display 1920x1080 at 100% scale (96 DPI).
- Renderer: `vello_gpu`.
- The Tauri window sets `dragDropEnabled` to `false`; this is intentional because Tauri documents disabling its native file-drop handler as required for frontend HTML5 drag-and-drop on Windows.
- Native input path: OS-level simulated pointer drag through the app's native WebView2 window. This is not a physical-human mouse test.
- Document: disposable, unsaved two-layer scene containing overlapping `Frame 1` and `Rectangle 1`.

The separate Chromium Playwright test `pnpm exec playwright test --grep 'dragging layers reorders stacking order'` passed. It is recorded only as a control; it does not qualify the native WebView2 path.

## Instrumented native attempts

The initial layer-panel order was `Rectangle 1`, then `Frame 1`, at revision r2. The source row for `Frame 1` had parent `7f8a3e09-5b16-4891-ae52-22c08fa417b3` and underlying index 0.

| Attempt |               Pointer release | Observed event path                                                                                       | Result                                                                                                                                                                                         |
| ------- | ----------------------------: | --------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| A       | screenshot pixel `(126, 214)` | `dragstart`; `dragover` on the source row and `Rectangle 1` (`after`, then `before`); **no `drop` event** | No resolve/Rust call; revision stayed r2 and visible order did not change.                                                                                                                     |
| B       | screenshot pixel `(126, 223)` | `dragstart`; `dragover`; `drop` on `Rectangle 1`, position `before` (`clientX=114`, `clientY=172`)        | Resolved to the page parent above, target index 1. Rust call returned normally; revision changed r2→r3. Layer-panel order became `Frame 1`, then `Rectangle 1`, with visible stacking updated. |

The first observed divergence is between `dragover` and `drop`: attempt A reached the intended row's `before` zone in `dragover`, but the WebView did not deliver `drop`, so resolution and the Rust command were never reached. In attempt B, `drop` was delivered and both resolution and mutation completed. The nine-pixel difference is in the automation screenshot's release coordinate; it is not evidence of a physical-mouse threshold because the screenshot and WebView client coordinate spaces have not been independently calibrated.

## Qualification limits and next action

- This isolates a native automation failure boundary, but does not prove whether the cause is pointer delivery, hit-testing, or the application's drop target.
- The trace is from an instrumented debug build, not the installed alpha.4 executable.
- Physical-mouse behavior remains unverified. Nested frames, multi-selection, locked nodes, and invalid descendant drops remain unqualified.

## Follow-up fix

The Layers panel now cancels `dragover` across the full drop area. If the release lands outside a row, it resolves the nearest visible row and computes the same before/inside/after hint from the pointer position. This closes the unhandled gap between a row's `dragover` target and the panel-level release target without changing row-based drops.

Regression coverage drops `Rectangle 1` just above `Frame 1`'s row and verifies the order changes with exactly one revision increment. The focused Chromium reorder and gap-release tests pass, as do the existing stacking, undo/redo, and reparent-in-frame checks in the reorder test. The fixed build now passes this sibling gap-drop flow through native WebView2 automation; physical-mouse qualification and the wider drag cases remain open.

Additional Chromium regression coverage verifies that a two-layer selection reparents together in one revision without changing either sampled canvas position, and that locked-layer and descendant-cycle drops leave the revision unchanged. The four focused drag workflows pass with `pnpm exec playwright test tests/ui/editor-workflows.spec.ts --grep "dragging layers reorders stacking order|layer drops released|multi-selection reparenting|locked layers and descendant-cycle"`. These tests remain browser-only evidence; they do not close native WebView2 or physical-mouse qualification.

## Fixed-build native automation

- Build: `E:\vekta\target-dragfix\debug\vekta-desktop.exe`, debug identifier `app.vekta.dragfix`, built from the changed source. This is not the installed alpha.4 executable.
- Input path: Windows Computer Use pointer automation against the native WebView2 window; this is automated input, not a physical-human mouse.
- Renderer/runtime: `vello_gpu`; Windows 11 Pro build 26300; WebView2 Runtime `158.0.4370.61`; display 1920x1080 at 100% scale (96 DPI).
- Fixture: an unsaved page with overlapping sibling layers `Frame 1` and `Rectangle 1`, initially ordered `Frame 1`, `Rectangle 1` at r4.

Dragging `Rectangle 1` from screenshot coordinate `(140, 261)` and releasing in the panel gap immediately above `Frame 1` at `(160, 216)` changed the order to `Rectangle 1`, `Frame 1` and advanced the revision r4→r5. One Undo restored the original order at r6; one Redo restored the reordered state at r7. Saving and reopening the document preserved `Rectangle 1`, `Frame 1` at r7.

A nearby automated release at `(150, 214)` did not change the revision. The fixed build had no per-event drag instrumentation, so this run cannot establish whether that attempt missed `drop` or resolved to a no-op. The successful gap release confirms the requested sibling reorder through native WebView2 automation, but does not close the physical-mouse gate or qualify the remaining drag cases.
