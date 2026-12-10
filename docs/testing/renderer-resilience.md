# Renderer resilience

The WebGPU renderer reports device loss from `wgpu::Device::set_device_lost_callback`. The editor polls that status while GPU rendering is active and attempts one GPU reattachment. A repeated loss, an unrecoverable surface after reconfiguration, or a failed reattachment switches the existing WASM engine to the CPU canvas renderer. Reattachment changes only the presentation backend; the document session and viewport state remain in the engine.

Renderer mutation failures retain their committed mutation outcome and trigger the same bounded recovery path. Surface loss is reconfigured and retried once before it is treated as a recovery failure. The renderer control remains available to explicitly retry GPU after a CPU fallback.

Canvas and ruler gestures also cancel their active engine gesture if pointer capture is lost, the browser sends `pointercancel`, or the window loses focus. Normal pointer-up clears the active gesture before capture is released, so its follow-up `lostpointercapture` event cannot cancel a completed operation.

## Verification

- `pnpm run wasm:build` verifies the WebGPU device-loss API compiles to WASM.
- `pnpm run build` checks the generated WASM interface and frontend types.
- `pnpm exec playwright test tests/ui/editor-workflows.spec.ts` includes a backend reattachment workflow that checks rendered pixels, selection, revision, and Undo state.
- The same browser suite dispatches lost-pointer-capture and window-blur events during a canvas drag and verifies that neither interrupted gesture commits.

Forced mid-session device loss is now exercised via a feature-gated fault-injection hook (`force_device_loss`, present only in `fault-injection` builds, never in release binaries) that destroys the active WebGPU device so the real lost callback fires:

- Real Chrome (via browse automation): draw + select + zoom, force loss → GPU reattached, revision/selection/zoom unchanged; force loss again → CPU fallback with the same state intact; drawing and Undo still work afterwards.
- Native WebView2 debug build (OS automation, `?inject-device-loss=1` trigger): same sequence — first loss reattaches, second lands on `vello_cpu (Fallback)` with selection, transform, camera, and revision preserved; post-recovery editing works.
- Playwright: `forced GPU device loss recovers without losing edit state` runs the same scenario in Chromium where WebGPU is available and skips otherwise (CI's headless Chromium exposes no `navigator.gpu`, so the skip is expected there; the qualified proof is the Chrome + native runs above).

The fault-injection runs exposed and fixed a recovery dedupe flaw: after a successful reattachment, a second loss whose reason string was identical to the first was mistaken for the already-handled event and ignored. The dedupe now resets on successful GPU attach. See the addendum in `native-qualification-2026-12-10.md`.
