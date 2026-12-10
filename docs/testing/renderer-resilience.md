# Renderer resilience

The WebGPU renderer reports device loss from `wgpu::Device::set_device_lost_callback`. The editor polls that status while GPU rendering is active and attempts one GPU reattachment. A repeated loss, an unrecoverable surface after reconfiguration, or a failed reattachment switches the existing WASM engine to the CPU canvas renderer. Reattachment changes only the presentation backend; the document session and viewport state remain in the engine.

Renderer mutation failures retain their committed mutation outcome and trigger the same bounded recovery path. Surface loss is reconfigured and retried once before it is treated as a recovery failure. The renderer control remains available to explicitly retry GPU after a CPU fallback.

Canvas and ruler gestures also cancel their active engine gesture if pointer capture is lost, the browser sends `pointercancel`, or the window loses focus. Normal pointer-up clears the active gesture before capture is released, so its follow-up `lostpointercapture` event cannot cancel a completed operation.

## Verification

- `pnpm run wasm:build` verifies the WebGPU device-loss API compiles to WASM.
- `pnpm run build` checks the generated WASM interface and frontend types.
- `pnpm exec playwright test tests/ui/editor-workflows.spec.ts` includes a backend reattachment workflow that checks rendered pixels, selection, revision, and Undo state.
- The same browser suite dispatches lost-pointer-capture and window-blur events during a canvas drag and verifies that neither interrupted gesture commits.

Forced WebGPU surface loss and device-loss testing on the qualified Windows/WebView2 build has not yet been performed. The M02.5 GPU recovery gate remains open until those failures are forced during editing and selection, camera, active page, undo history, and pending recovery records are verified.
