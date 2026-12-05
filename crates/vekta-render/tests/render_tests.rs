use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, RawWaker, RawWakerVTable, Waker};

use vekta_core::{EditorCommand, EditorSession, NodeId, RgbaColor, Transaction};
use vekta_render::{CpuRenderer, GpuRenderer, Viewport, compare_rgba_images};
use vello::wgpu;

fn noop_block_on<F: Future>(fut: F) -> F::Output {
    fn clone(_: *const ()) -> RawWaker {
        RawWaker::new(std::ptr::null(), &VTABLE)
    }
    fn noop(_: *const ()) {}
    static VTABLE: RawWakerVTable = RawWakerVTable::new(clone, noop, noop, noop);

    let waker = unsafe { Waker::from_raw(RawWaker::new(std::ptr::null(), &VTABLE)) };
    let mut cx = Context::from_waker(&waker);
    let mut fut = pin!(fut);
    loop {
        match fut.as_mut().poll(&mut cx) {
            Poll::Ready(out) => return out,
            Poll::Pending => std::thread::yield_now(),
        }
    }
}

fn sample_rgba(buf: &[u8], width: u32, x: u32, y: u32) -> [u8; 4] {
    let idx = ((y * width + x) * 4) as usize;
    [buf[idx], buf[idx + 1], buf[idx + 2], buf[idx + 3]]
}

#[test]
fn cpu_renderer_draws_page_and_rectangle_accurately() {
    let mut session = EditorSession::new_untitled();
    let page_id = session.document().active_page;
    let rect_id = NodeId::new();
    let fill = RgbaColor::rgb(220, 38, 38);

    session
        .apply_transaction(Transaction::new(
            session.revision(),
            "Create Red Rect",
            vec![EditorCommand::CreateRectangle {
                id: rect_id,
                page_id,
                name: None,
                x: 100.0,
                y: 80.0,
                width: 120.0,
                height: 90.0,
                fill,
            }],
        ))
        .unwrap();

    let viewport = Viewport {
        pan_x: 20.0,
        pan_y: 20.0,
        zoom: 1.0,
        dpr: 1.0,
        width_px: 400,
        height_px: 300,
    };

    let mut cpu = CpuRenderer::new(400, 300);
    let (w, h, pixels) = cpu.render_rgba(session.document(), &[], None, &viewport);
    assert_eq!((w, h), (400, 300));

    // Pasteboard outside page (5, 5)
    assert_eq!(sample_rgba(&pixels, w, 5, 5), [24, 24, 27, 255]);
    // White page area (40, 40) -> doc (20, 20)
    assert_eq!(sample_rgba(&pixels, w, 40, 40), [255, 255, 255, 255]);
    // Inside red rectangle (20 + 150, 20 + 120) = (170, 140)
    assert_eq!(sample_rgba(&pixels, w, 170, 140), [220, 38, 38, 255]);
}

#[test]
fn gpu_and_cpu_renderers_match_within_tolerance_when_adapter_present() {
    let instance = wgpu::Instance::default();
    let adapter = noop_block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()));
    let Ok(adapter) = adapter else {
        eprintln!("Skipping GPU parity test: no wgpu adapter available in this environment");
        return;
    };
    let info = adapter.get_info();
    if !matches!(
        info.device_type,
        wgpu::DeviceType::DiscreteGpu | wgpu::DeviceType::IntegratedGpu
    ) {
        eprintln!(
            "Skipping GPU parity test on non-hardware adapter {:?} ({})",
            info.device_type, info.name
        );
        return;
    }
    let Ok((device, queue)) = noop_block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("vekta_test_device"),
        ..Default::default()
    })) else {
        eprintln!("Skipping GPU parity test: could not acquire wgpu device");
        return;
    };

    let mut session = EditorSession::new_untitled();
    let page_id = session.document().active_page;
    let rect_id = NodeId::new();
    session
        .apply_transaction(Transaction::new(
            session.revision(),
            "Create Blue Rect",
            vec![EditorCommand::CreateRectangle {
                id: rect_id,
                page_id,
                name: None,
                x: 60.0,
                y: 50.0,
                width: 180.0,
                height: 110.0,
                fill: RgbaColor::DEFAULT_RECT_FILL,
            }],
        ))
        .unwrap();

    let viewport = Viewport {
        pan_x: 32.0,
        pan_y: 24.0,
        zoom: 1.0,
        dpr: 1.0,
        width_px: 384,
        height_px: 256,
    };

    let mut cpu = CpuRenderer::new(384, 256);
    let (_, _, cpu_rgba) =
        cpu.render_rgba(session.document(), session.selection(), None, &viewport);

    let mut gpu = GpuRenderer::new(device, queue).expect("create GpuRenderer");
    let (_, _, gpu_rgba) = gpu
        .render_to_rgba_blocking(session.document(), session.selection(), None, &viewport)
        .expect("render GPU");

    let diff = compare_rgba_images(&cpu_rgba, &gpu_rgba, 8);
    // Allow tiny edge AA variance across GPU/CPU rasterizers (<1% of pixels)
    let mismatch_ratio = diff.differing_pixels as f64 / diff.total_pixels as f64;
    assert!(
        mismatch_ratio < 0.01,
        "GPU vs CPU diff too high: {diff:?} (ratio {mismatch_ratio:.4})"
    );
}
