use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, RawWaker, RawWakerVTable, Waker};

use kurbo::{Point, Rect};
use vekta_core::{EditorCommand, EditorSession, NodeId, PageSurface, RgbaColor, Transaction};
use vekta_render::{CpuRenderer, GpuRenderer, MAX_ZOOM, MIN_ZOOM, Viewport, compare_rgba_images};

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
    // Legacy bounded page fixture: board/pasteboard assertions below
    // describe the legacy presentation (new defaults are infinite).
    let page_id = NodeId::new();
    session
        .apply_transaction(Transaction::new(
            session.revision(),
            "Legacy Page",
            vec![EditorCommand::CreatePage {
                id: page_id,
                name: Some("Legacy".to_string()),
                width: 1440.0,
                height: 900.0,
                background: RgbaColor::WHITE,
                surface: PageSurface::LegacyBounded,
            }],
        ))
        .unwrap();
    session.switch_page(page_id).unwrap();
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
    let (w, h, pixels) = cpu.render_rgba(session.document(), page_id, &[], None, &viewport);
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
    let page_id = session.active_page();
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
    let (_, _, cpu_rgba) = cpu.render_rgba(
        session.document(),
        page_id,
        session.selection(),
        None,
        &viewport,
    );

    let mut gpu = GpuRenderer::new(device, queue);
    let (_, _, gpu_rgba) = gpu
        .render_to_rgba_blocking(
            session.document(),
            page_id,
            session.selection(),
            None,
            &viewport,
        )
        .expect("render GPU");

    let diff = compare_rgba_images(&cpu_rgba, &gpu_rgba, 8);
    // Allow tiny edge AA variance across GPU/CPU rasterizers (<1% of pixels)
    let mismatch_ratio = diff.differing_pixels as f64 / diff.total_pixels as f64;
    assert!(
        mismatch_ratio < 0.01,
        "GPU vs CPU diff too high: {diff:?} (ratio {mismatch_ratio:.4})"
    );
}

#[test]
fn cursor_centered_zoom_invariant_at_100_and_200_percent_scaling() {
    for dpr in [1.0_f64, 2.0_f64] {
        let mut vp = Viewport {
            pan_x: -145.5,
            pan_y: 82.25,
            zoom: 1.35,
            dpr,
            width_px: (1280.0 * dpr) as u32,
            height_px: (800.0 * dpr) as u32,
        };

        let cursor_css = Point::new(731.25, 419.5);
        let initial_doc = vp.screen_css_to_doc(cursor_css.x, cursor_css.y);
        let expected_pixel = Point::new(cursor_css.x * dpr, cursor_css.y * dpr);

        for factor in [1.25, 1.8, 0.5, 0.75, 2.4] {
            vp.zoom_by_factor_at_css(cursor_css.x, cursor_css.y, factor);

            let doc_after = vp.screen_css_to_doc(cursor_css.x, cursor_css.y);
            assert!(
                (doc_after.x - initial_doc.x).abs() < 1e-9
                    && (doc_after.y - initial_doc.y).abs() < 1e-9,
                "dpr={dpr}: cursor doc point drifted from {initial_doc:?} to {doc_after:?}"
            );

            let pixel_after = vp.doc_to_pixel_affine() * initial_doc;
            assert!(
                (pixel_after.x - expected_pixel.x).abs() < 1e-7
                    && (pixel_after.y - expected_pixel.y).abs() < 1e-7,
                "dpr={dpr}: cursor physical pixel drifted from {expected_pixel:?} to {pixel_after:?}"
            );
        }
    }
}

#[test]
fn fit_rect_and_zoom_steps_respect_bounds() {
    let mut vp = Viewport {
        pan_x: 0.0,
        pan_y: 0.0,
        zoom: 1.0,
        dpr: 2.0,
        width_px: 2000,
        height_px: 1200,
    };

    // CSS bounds should be 1000x600 at dpr=2.0.
    assert_eq!(vp.css_size(), (1000.0, 600.0));

    let sel = Rect::new(300.0, 200.0, 400.0, 260.0);
    vp.fit_rect(sel, 1000.0, 600.0, 8.0);
    // Selection center should map to canvas CSS center (500, 300).
    let center_doc = vp.screen_css_to_doc(500.0, 300.0);
    assert!((center_doc.x - sel.center().x).abs() < 1e-9);
    assert!((center_doc.y - sel.center().y).abs() < 1e-9);
    assert!(vp.zoom <= 8.0 && vp.zoom >= MIN_ZOOM);

    vp.zoom_100_around_center();
    assert!((vp.zoom - 1.0).abs() < 1e-12);
    let center_after_100 = vp.screen_css_to_doc(500.0, 300.0);
    assert!((center_after_100.x - sel.center().x).abs() < 1e-9);

    for _ in 0..40 {
        vp.zoom_step_around_center(1);
    }
    assert!((vp.zoom - MAX_ZOOM).abs() < 1e-12);

    for _ in 0..40 {
        vp.zoom_step_around_center(-1);
    }
    assert!((vp.zoom - MIN_ZOOM).abs() < 1e-12);
}

#[test]
fn clipped_frame_and_visibility_render_accurately() {
    let mut session = EditorSession::new_untitled();
    // Legacy bounded white page fixture (see cpu_renderer test above).
    let page_id = NodeId::new();
    session
        .apply_transaction(Transaction::new(
            session.revision(),
            "Legacy Page",
            vec![EditorCommand::CreatePage {
                id: page_id,
                name: Some("Legacy".to_string()),
                width: 1440.0,
                height: 900.0,
                background: RgbaColor::WHITE,
                surface: PageSurface::LegacyBounded,
            }],
        ))
        .unwrap();
    session.switch_page(page_id).unwrap();
    let frame_id = NodeId::new();
    let clipped_child = NodeId::new();
    let hidden_child = NodeId::new();

    session
        .apply_transaction(Transaction::new(
            session.revision(),
            "Clipped Frame Test",
            vec![
                EditorCommand::CreateFrame {
                    id: frame_id,
                    parent_id: page_id,
                    name: Some("Clipped".into()),
                    x: 50.0,
                    y: 50.0,
                    width: 100.0,
                    height: 100.0,
                    rotation_deg: 0.0,
                    fill: Some(RgbaColor::WHITE),
                    clip_content: true,
                },
                EditorCommand::CreateRectangle {
                    id: clipped_child,
                    page_id: frame_id,
                    name: None,
                    x: 40.0,
                    y: 40.0,
                    width: 140.0,
                    height: 80.0,
                    fill: RgbaColor::rgb(220, 38, 38),
                },
                EditorCommand::CreateRectangle {
                    id: hidden_child,
                    page_id,
                    name: None,
                    x: 200.0,
                    y: 200.0,
                    width: 60.0,
                    height: 60.0,
                    fill: RgbaColor::rgb(16, 185, 129),
                },
                EditorCommand::SetVisibility {
                    node_id: hidden_child,
                    visible: false,
                },
            ],
        ))
        .unwrap();

    let viewport = Viewport {
        pan_x: 0.0,
        pan_y: 0.0,
        zoom: 1.0,
        dpr: 1.0,
        width_px: 300,
        height_px: 300,
    };
    let mut cpu = CpuRenderer::new(300, 300);
    let (w, _, pixels) = cpu.render_rgba(session.document(), page_id, &[], None, &viewport);

    // Inside frame (120, 120) -> frame (50..150), child (90..230, 90..170): red
    assert_eq!(sample_rgba(&pixels, w, 120, 120), [220, 38, 38, 255]);
    // Overflowing outside frame right edge (170, 120): clipped to white page!
    assert_eq!(sample_rgba(&pixels, w, 170, 120), [255, 255, 255, 255]);
    // Hidden child at (220, 220): omitted -> white page!
    assert_eq!(sample_rgba(&pixels, w, 220, 220), [255, 255, 255, 255]);
}

#[test]
fn overlays_render_guides_snap_lines_and_marquee_cleanly() {
    use vekta_core::{GuideAxis, SnapGuideLine};
    use vekta_render::RenderOverlays;

    let mut session = EditorSession::new_untitled();
    let page_id = session.active_page();
    let rect_id = NodeId::new();
    let guide_id = NodeId::new();

    session
        .apply_transaction(Transaction::new(
            session.revision(),
            "Overlay Scene Setup",
            vec![
                EditorCommand::CreateRectangle {
                    id: rect_id,
                    page_id,
                    name: None,
                    x: 80.0,
                    y: 80.0,
                    width: 100.0,
                    height: 60.0,
                    fill: RgbaColor::DEFAULT_RECT_FILL,
                },
                EditorCommand::CreateGuide {
                    id: guide_id,
                    page_id,
                    axis: GuideAxis::Vertical,
                    position: 50.0,
                },
            ],
        ))
        .unwrap();

    let viewport = Viewport {
        pan_x: 0.0,
        pan_y: 0.0,
        zoom: 1.0,
        dpr: 1.0,
        width_px: 300,
        height_px: 240,
    };

    let overlays = RenderOverlays {
        guides_visible: true,
        marquee: Some(Rect::new(20.0, 20.0, 40.0, 40.0)),
        snap_lines: vec![SnapGuideLine {
            axis: GuideAxis::Horizontal,
            position: 200.0,
            start: 10.0,
            end: 250.0,
        }],
        ..Default::default()
    };

    let mut cpu = CpuRenderer::new(300, 240);
    let (w, _, pixels) = cpu.render_rgba_with_overlays(
        session.document(),
        page_id,
        &[rect_id],
        &overlays,
        &viewport,
    );

    // Persistent vertical guide at x=50 is not pure white (cyan blended onto white)
    assert_ne!(sample_rgba(&pixels, w, 50, 150), [255, 255, 255, 255]);
    // Snap guide horizontal line at y=200 is not pure white (red/rose blended onto white)
    assert_ne!(sample_rgba(&pixels, w, 120, 200), [255, 255, 255, 255]);
    // Corner handle at (80, 80) has white fill inside selection accent stroke
    assert_eq!(sample_rgba(&pixels, w, 80, 80), [255, 255, 255, 255]);
}
