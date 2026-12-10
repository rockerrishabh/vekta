#![cfg(feature = "fault-injection")]

use vekta_wasm::VektaWasmEngine;

#[test]
fn force_device_loss_without_gpu_backend_is_a_noop() {
    let engine = VektaWasmEngine::new();
    assert!(!engine.force_device_loss());
    assert!(engine.gpu_device_lost_reason().is_none());
}
