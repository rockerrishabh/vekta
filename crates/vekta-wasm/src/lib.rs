use std::collections::{BTreeMap, HashMap, VecDeque};
#[cfg(target_arch = "wasm32")]
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
#[cfg(target_arch = "wasm32")]
use std::sync::{Arc, Mutex};

use kurbo::{Affine, Point, Rect};
use serde::{Deserialize, Serialize};
use vekta_core::clipboard::{
    VektaClipboardPayload, build_duplicate_commands, build_paste_commands,
    copy_selection_to_clipboard, parse_clipboard_payload,
};
use vekta_core::math::{
    NodePose, local_affine, recover_local_pose, transformed_aabb, world_delta_to_local,
};
use vekta_core::ops::{
    AlignOption, DistributeAxis, SnapGuideLine, apply_preview_commands, build_align_commands,
    build_distribute_commands, build_group_selection_commands, build_inspector_transform_commands,
    build_resize_multi_commands, build_resize_node_commands, build_rotate_nodes_commands,
    build_ungroup_selection_commands, movable_selected_roots, snap_drag_delta,
    solve_single_obb_resize,
};
use vekta_core::{
    CommittedMutation, Document, EditorCommand, EditorSession, EditorViewState, GuideAxis,
    MAX_RECOVERY_BUNDLE_BYTES, MAX_SCENE_BYTES, Node, NodeId, PageSurface, RecoveryRecord,
    RecoveryRecordKind, RecoverySnapshot, RgbaColor, Transaction, TransactionSummary,
    parse_recovery_journal,
};
#[cfg(target_arch = "wasm32")]
use vekta_render::GpuRenderer;
use vekta_render::{
    CameraState, CpuRenderer, MAX_ZOOM, MIN_ZOOM, RectPreview, RenderOverlays, Viewport,
};
use wasm_bindgen::Clamped;
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement, ImageData};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActiveTool {
    Select,
    Rectangle,
    Frame,
    Hand,
}

#[derive(Debug, Clone)]
enum GestureState {
    Idle,
    Panning {
        last_css: Point,
    },
    CreatingShape {
        start_doc: Point,
        current_doc: Point,
        is_frame: bool,
    },
    Marquee {
        start_doc: Point,
        current_doc: Point,
        additive: bool,
        initial_selection: Vec<NodeId>,
    },
    DraggingNodes {
        start_doc: Point,
        current_doc: Point,
        has_dragged: bool,
        ctrl_bypass: bool,
        pending_narrow: Option<NodeId>,
        start_aabb: Rect,
        original_positions: Vec<(NodeId, f64, f64, Affine)>,
        snap_lines: Vec<SnapGuideLine>,
    },
    ResizingSingle {
        node_id: NodeId,
        handle_frac: (f64, f64),
        pose0: NodePose,
        parent_world: Affine,
        proportional_only: bool,
        last_commands: Vec<EditorCommand>,
    },
    ResizingMulti {
        roots: Vec<NodeId>,
        handle_frac: (f64, f64),
        start_aabb: Rect,
        proportional_only: bool,
        last_commands: Vec<EditorCommand>,
    },
    RotatingSelection {
        roots: Vec<NodeId>,
        pivot_doc: Point,
        start_angle_deg: f64,
        single_base_rot: Option<f64>,
        last_commands: Vec<EditorCommand>,
    },
    CreatingGuide {
        axis: GuideAxis,
        position: f64,
        over_canvas: bool,
    },
    DraggingGuide {
        guide_id: NodeId,
        axis: GuideAxis,
        start_position: f64,
        current_position: f64,
        delete_on_release: bool,
    },
}

/// Test/observability counters for Vekta-owned GPU devices created via
/// `prepare_gpu_surface` in this page session. Incremented on device
/// creation, successful attach, and explicit destruction (teardown or
/// the post-creation error path); `live = created - destroyed` counts
/// devices not yet destroyed (attached plus in-flight preparations).
#[cfg(target_arch = "wasm32")]
static GPU_DEVICES_CREATED: AtomicU64 = AtomicU64::new(0);
#[cfg(target_arch = "wasm32")]
static GPU_DEVICES_ATTACHED: AtomicU64 = AtomicU64::new(0);
#[cfg(target_arch = "wasm32")]
static GPU_DEVICES_DESTROYED: AtomicU64 = AtomicU64::new(0);

#[cfg(target_arch = "wasm32")]
#[derive(Debug)]
struct GpuSurfaceState {
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    renderer: GpuRenderer,
    lost_reason: Arc<Mutex<Option<String>>>,
    /// Set before any intentional `device.destroy()` so the lost
    /// callback distinguishes deliberate teardown from unexpected
    /// loss (fault injection deliberately leaves this unset).
    intentional_teardown: Arc<AtomicBool>,
    torn_down: bool,
}

#[cfg(target_arch = "wasm32")]
impl GpuSurfaceState {
    /// Idempotent deterministic teardown: mark intent first (so the
    /// ensuing Destroyed callback is suppressed), then destroy the
    /// device. Safe to call repeatedly and before dropping.
    fn teardown(&mut self) {
        if self.torn_down {
            return;
        }
        self.torn_down = true;
        self.intentional_teardown.store(true, Ordering::SeqCst);
        self.renderer.teardown();
        GPU_DEVICES_DESTROYED.fetch_add(1, Ordering::SeqCst);
    }
}

/// Opaque initialized WebGPU surface + Vello GPU renderer produced asynchronously without
/// holding a mutable borrow on `VektaWasmEngine` across `.await` points.
#[wasm_bindgen]
#[derive(Debug)]
pub struct PreparedGpuSurface {
    #[cfg(target_arch = "wasm32")]
    state: Option<GpuSurfaceState>,
    #[cfg(target_arch = "wasm32")]
    width: u32,
    #[cfg(target_arch = "wasm32")]
    height: u32,
}

/// Dropping a merely-prepared (never attached) surface — e.g. cancelled
/// async initialization freed by the frontend — deterministically
/// destroys its device. After a successful attach the state has been
/// taken, so this is a no-op and never touches the live device.
#[cfg(target_arch = "wasm32")]
impl Drop for PreparedGpuSurface {
    fn drop(&mut self) {
        if let Some(mut state) = self.state.take() {
            state.teardown();
        }
    }
}

/// Asynchronously initializes a `vello_gpu` WebGPU surface for `canvas`.
/// Keeping initialization separate from `VektaWasmEngine` prevents `wasm-bindgen`
/// `RefCell` aliasing errors if `ResizeObserver` or pointer events fire while awaiting GPU setup.
#[wasm_bindgen]
pub async fn prepare_gpu_surface(canvas: HtmlCanvasElement) -> Result<PreparedGpuSurface, JsValue> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = canvas;
        Err(JsValue::from_str(
            "WebGPU canvas is only supported in wasm32",
        ))
    }

    #[cfg(target_arch = "wasm32")]
    {
        let width = canvas.width().max(1);
        let height = canvas.height().max(1);

        let mut instance_desc = wgpu::InstanceDescriptor::new_without_display_handle();
        instance_desc.backends = wgpu::Backends::BROWSER_WEBGPU;
        let instance = wgpu::Instance::new(instance_desc);

        let surface = instance
            .create_surface(wgpu::SurfaceTarget::Canvas(canvas))
            .map_err(|e| JsValue::from_str(&format!("create WebGPU surface failed: {e}")))?;

        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(&surface),
                force_fallback_adapter: false,
                apply_limit_buckets: false,
            })
            .await
            .map_err(|e| JsValue::from_str(&format!("no WebGPU adapter available: {e}")))?;

        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("vekta_webgpu_device"),
                ..Default::default()
            })
            .await
            .map_err(|e| JsValue::from_str(&format!("request WebGPU device failed: {e}")))?;
        GPU_DEVICES_CREATED.fetch_add(1, Ordering::SeqCst);

        let lost_reason = Arc::new(Mutex::new(None));
        let intentional_teardown = Arc::new(AtomicBool::new(false));
        let lost_reason_callback = Arc::clone(&lost_reason);
        let intentional_callback = Arc::clone(&intentional_teardown);
        device.set_device_lost_callback(move |reason, message| {
            // Deliberate teardown (intent set before destroy) is not a
            // loss event: suppress recording/dispatch entirely. Fault
            // injection destroys without setting intent, so it still
            // flows through the unexpected-loss path below.
            if intentional_callback.load(Ordering::SeqCst) {
                return;
            }
            let text = format!("{reason:?}: {message}");
            if let Ok(mut slot) = lost_reason_callback.lock() {
                *slot = Some(text.clone());
            }
            // Event-driven notification across a safe async boundary:
            // the browser invokes this callback from its own task, never
            // while the engine is mutably borrowed, and the frontend
            // listener only reads state + schedules React work — it must
            // not synchronously call mutating engine methods.
            if let Some(win) = web_sys::window() {
                let init = web_sys::CustomEventInit::new();
                init.set_detail(&JsValue::from_str(&text));
                if let Ok(event) =
                    web_sys::CustomEvent::new_with_event_init_dict("vekta:gpu-device-lost", &init)
                {
                    let _ = win.dispatch_event(&event);
                }
            }
        });

        let caps = surface.get_capabilities(&adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| {
                matches!(
                    f,
                    wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Rgba8Unorm
                )
            })
            .or_else(|| caps.formats.first().copied());
        let format = match format {
            Some(format) => format,
            None => {
                // Device already created: destroy it before failing so
                // partially-initialized GPU resources never leak.
                device.destroy();
                GPU_DEVICES_DESTROYED.fetch_add(1, Ordering::SeqCst);
                return Err(JsValue::from_str("WebGPU surface reported no formats"));
            }
        };

        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            color_space: wgpu::SurfaceColorSpace::Auto,
            width,
            height,
            present_mode: wgpu::PresentMode::Fifo,
            alpha_mode: caps
                .alpha_modes
                .first()
                .copied()
                .unwrap_or(wgpu::CompositeAlphaMode::Auto),
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
        };
        surface.configure(&device, &config);

        let renderer = GpuRenderer::new(device, queue);

        Ok(PreparedGpuSurface {
            state: Some(GpuSurfaceState {
                surface,
                config,
                renderer,
                lost_reason,
                intentional_teardown,
                torn_down: false,
            }),
            width,
            height,
        })
    }
}

#[derive(Debug)]
enum RenderBackend {
    None,
    #[cfg(target_arch = "wasm32")]
    Gpu(Box<GpuSurfaceState>),
    Cpu(CanvasRenderingContext2d),
}

#[derive(Serialize)]
struct PointerDownResult {
    selection_changed: bool,
    cursor: &'static str,
}

#[derive(Serialize)]
struct PointerUpResult {
    committed: bool,
    view_changed: bool,
    camera_changed: bool,
    active_tool: &'static str,
}

#[derive(Serialize)]
struct MutationOutcome {
    summary: TransactionSummary,
    view: EditorViewState,
    recovery_record: RecoveryRecord,
    render_error: Option<String>,
}

#[derive(Serialize)]
struct CanvasCursorState {
    kind: &'static str,
    angle_deg: f64,
    tone: &'static str,
    surface_hex: String,
    css_cursor: String,
}

#[derive(Serialize)]
struct CameraSnapshot {
    pan_x: f64,
    pan_y: f64,
    zoom: f64,
    dpr: f64,
    css_width: f64,
    css_height: f64,
    min_zoom: f64,
    max_zoom: f64,
}

#[derive(Deserialize)]
struct RecoveryBundleInput {
    snapshot: RecoverySnapshot,
    journal_text: String,
}

/// Interactive Rust/WASM editor engine embedded in the Tauri webview.
/// All pointer hover, drag, hit-testing, and rendering happen directly here without desktop IPC.
/// Bounds for undrained mutation outcomes and unacked journal records
/// (3.2). The host drains/acks after every commit in normal flow, so
/// these only bind pathological accumulation.
const MAX_PENDING_JOURNAL_RECORDS: usize = 4096;
const MAX_PENDING_MUTATION_OUTCOMES: usize = 1024;

#[wasm_bindgen]
pub struct VektaWasmEngine {
    session: EditorSession,
    viewport: Viewport,
    page_cameras: HashMap<NodeId, CameraState>,
    camera_page_id: NodeId,
    space_pan: bool,
    tool: ActiveTool,
    default_fill: RgbaColor,
    gesture: GestureState,
    inspector_preview: Option<Vec<EditorCommand>>,
    backend: RenderBackend,
    cpu_renderer: CpuRenderer,
    pending_journal: VecDeque<RecoveryRecord>,
    pending_mutation_outcomes: VecDeque<MutationOutcome>,
    internal_clipboard: Option<VektaClipboardPayload>,
    last_paste_signature: Option<(String, NodeId, usize)>,
    /// Embedded archive assets (digest -> (mime, bytes)) retained from
    /// the last `load_archive_bytes` for faithful re-export.
    archive_assets: BTreeMap<String, (String, Vec<u8>)>,
}

impl Default for VektaWasmEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Debug for VektaWasmEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VektaWasmEngine")
            .field("revision", &self.session.revision())
            .field("pending_journal", &self.pending_journal.len())
            .field(
                "pending_mutation_outcomes",
                &self.pending_mutation_outcomes.len(),
            )
            .finish()
    }
}

#[wasm_bindgen]
impl VektaWasmEngine {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        let session = EditorSession::new_untitled();
        let active_page = session.active_page();
        let viewport = Viewport::default();
        let mut page_cameras = HashMap::new();
        page_cameras.insert(active_page, viewport.camera());
        Self {
            session,
            viewport,
            page_cameras,
            camera_page_id: active_page,
            space_pan: false,
            tool: ActiveTool::Select,
            default_fill: RgbaColor::DEFAULT_RECT_FILL,
            gesture: GestureState::Idle,
            inspector_preview: None,
            backend: RenderBackend::None,
            cpu_renderer: CpuRenderer::new(1, 1),
            pending_journal: VecDeque::new(),
            pending_mutation_outcomes: VecDeque::new(),
            internal_clipboard: None,
            last_paste_signature: None,
            archive_assets: BTreeMap::new(),
        }
    }

    /// Synchronously attaches a prepared `vello_gpu` surface to this engine.
    #[allow(unused_mut)]
    pub fn attach_prepared_gpu(&mut self, mut prepared: PreparedGpuSurface) -> Result<(), JsValue> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = prepared;
            Err(JsValue::from_str(
                "WebGPU canvas is only supported in wasm32",
            ))
        }

        #[cfg(target_arch = "wasm32")]
        {
            // Explicit ownership transfer: the prepared surface's Drop
            // must not destroy a successfully attached device.
            let Some(state) = prepared.state.take() else {
                return Err(JsValue::from_str(
                    "prepared GPU surface was already attached",
                ));
            };
            self.detach_backend();
            GPU_DEVICES_ATTACHED.fetch_add(1, Ordering::SeqCst);
            self.viewport.width_px = prepared.width;
            self.viewport.height_px = prepared.height;
            self.backend = RenderBackend::Gpu(Box::new(state));
            self.render()?;
            Ok(())
        }
    }

    /// Attaches the `vello_cpu` Canvas2D fallback renderer to the provided canvas.
    pub fn attach_cpu_canvas(&mut self, canvas: HtmlCanvasElement) -> Result<(), JsValue> {
        self.detach_backend();
        let width = canvas.width().max(1);
        let height = canvas.height().max(1);
        let ctx_obj = canvas
            .get_context("2d")
            .map_err(|e| JsValue::from_str(&format!("getContext(2d) failed: {e:?}")))?
            .ok_or_else(|| JsValue::from_str("canvas 2d context unavailable"))?;
        let ctx = ctx_obj
            .dyn_into::<CanvasRenderingContext2d>()
            .map_err(|_| JsValue::from_str("failed casting 2d context"))?;

        self.viewport.width_px = width;
        self.viewport.height_px = height;
        self.backend = RenderBackend::Cpu(ctx);
        self.render()?;
        Ok(())
    }

    pub fn detach_backend(&mut self) {
        // Intentional teardown first (suppresses the Destroyed lost
        // callback), then release ownership. Idempotent.
        #[cfg(target_arch = "wasm32")]
        if let RenderBackend::Gpu(gpu) = &mut self.backend {
            gpu.teardown();
        }
        self.backend = RenderBackend::None;
    }
}

/// Engine disposal destroys any still-attached GPU device (behind the
/// intentional-teardown fence) so freeing the engine never leaks a
/// live WebGPU device into the browser process.
#[cfg(target_arch = "wasm32")]
impl Drop for VektaWasmEngine {
    fn drop(&mut self) {
        if let RenderBackend::Gpu(gpu) = &mut self.backend {
            gpu.teardown();
        }
    }
}

#[wasm_bindgen]
impl VektaWasmEngine {
    /// Fault injection (feature `fault-injection` only, never in release
    /// builds): destroys the active WebGPU device so the real device-lost
    /// callback fires and the editor's bounded recovery path runs.
    /// Returns `true` when a GPU device was destroyed.
    #[cfg(feature = "fault-injection")]
    #[wasm_bindgen]
    pub fn force_device_loss(&self) -> bool {
        #[cfg(target_arch = "wasm32")]
        if let RenderBackend::Gpu(gpu) = &self.backend {
            gpu.renderer.device().destroy();
            return true;
        }
        false
    }

    #[wasm_bindgen]
    pub fn gpu_device_lost_reason(&self) -> Option<String> {
        #[cfg(target_arch = "wasm32")]
        if let RenderBackend::Gpu(gpu) = &self.backend {
            return gpu
                .lost_reason
                .lock()
                .map(|reason| reason.clone())
                .unwrap_or_else(|_| Some("device-loss status lock poisoned".to_string()));
        }
        None
    }

    /// JSON device-lifecycle counters for this page session:
    /// `{"created":N,"attached":N,"destroyed":N,"live":N}` where live
    /// counts created-but-not-destroyed devices (attached plus any
    /// in-flight preparation). Observability only; no behavior attached.
    #[wasm_bindgen]
    pub fn gpu_device_lifecycle_counts(&self) -> String {
        #[cfg(target_arch = "wasm32")]
        {
            let created = GPU_DEVICES_CREATED.load(Ordering::SeqCst);
            let attached = GPU_DEVICES_ATTACHED.load(Ordering::SeqCst);
            let destroyed = GPU_DEVICES_DESTROYED.load(Ordering::SeqCst);
            return format!(
                "{{\"created\":{created},\"attached\":{attached},\"destroyed\":{destroyed},\"live\":{}}}",
                created - destroyed
            );
        }
        #[allow(unreachable_code)]
        "{\"created\":0,\"attached\":0,\"destroyed\":0,\"live\":0}".to_string()
    }

    #[wasm_bindgen(getter)]
    pub fn backend_kind(&self) -> String {
        match self.backend {
            #[cfg(target_arch = "wasm32")]
            RenderBackend::Gpu(_) => "gpu".to_string(),
            RenderBackend::Cpu(_) => "cpu".to_string(),
            RenderBackend::None => "none".to_string(),
        }
    }

    /// Updates backing canvas dimensions and DPR, reconfiguring GPU surface if active.
    pub fn resize(&mut self, css_width: f64, css_height: f64, dpr: f64) -> Result<(), JsValue> {
        let safe_dpr = dpr.clamp(1.0, 4.0);
        let w = (css_width * safe_dpr).round().max(1.0) as u32;
        let h = (css_height * safe_dpr).round().max(1.0) as u32;

        self.viewport.dpr = safe_dpr;
        self.viewport.width_px = w;
        self.viewport.height_px = h;

        #[cfg(target_arch = "wasm32")]
        if let RenderBackend::Gpu(gpu) = &mut self.backend
            && (gpu.config.width != w || gpu.config.height != h)
        {
            gpu.config.width = w;
            gpu.config.height = h;
            gpu.surface.configure(gpu.renderer.device(), &gpu.config);
        }

        self.render()
    }

    /// Fits and centers the active page within the canvas CSS bounds.
    /// Infinite pages fit their content instead (there is no finite
    /// page rectangle); an empty infinite page falls back to a
    /// deterministic 800x600 framing at the origin.
    pub fn fit_page(&mut self, css_width: f64, css_height: f64) -> Result<(), JsValue> {
        self.sync_page_camera();
        if let Ok(page) = self.session.active_page_node() {
            match page.surface {
                PageSurface::LegacyBounded => {
                    self.viewport
                        .fit_page(page.width, page.height, css_width, css_height);
                }
                PageSurface::Infinite => {
                    let bounds = self
                        .roots_world_aabb(&page.children)
                        .unwrap_or_else(|| Rect::new(0.0, 0.0, 800.0, 600.0));
                    self.viewport.fit_rect(bounds, css_width, css_height, 8.0);
                }
            }
            self.save_active_camera();
        }
        self.render()
    }

    /// Fits all top-level content on the active page (either surface mode).
    pub fn fit_content(&mut self) -> Result<(), JsValue> {
        self.sync_page_camera();
        let (css_w, css_h) = self.viewport.css_size();
        if let Ok(page) = self.session.active_page_node() {
            let bounds = self
                .roots_world_aabb(&page.children)
                .unwrap_or_else(|| Rect::new(0.0, 0.0, 800.0, 600.0));
            self.viewport.fit_rect(bounds, css_w, css_h, 8.0);
            self.save_active_camera();
        }
        self.render()
    }

    /// Fits a single frame (by id) into the viewport.
    pub fn fit_frame(&mut self, frame_id_str: &str) -> Result<(), JsValue> {
        let frame_id: NodeId = serde_json::from_str(&format!("\"{frame_id_str}\""))
            .map_err(|e| JsValue::from_str(&format!("invalid frame_id: {e}")))?;
        self.sync_page_camera();
        let (css_w, css_h) = self.viewport.css_size();
        if let Some(bounds) = self.roots_world_aabb(&[frame_id]) {
            self.viewport.fit_rect(bounds, css_w, css_h, 8.0);
            self.save_active_camera();
        }
        self.render()
    }

    /// Switches the session's active page, saving/restoring per-page camera and selection without
    /// modifying `Document`, `revision`, `undo_depth`, or `dirty`.
    pub fn switch_page(&mut self, page_id_str: &str) -> Result<(), JsValue> {
        let page_id: NodeId = serde_json::from_str(&format!("\"{page_id_str}\""))
            .map_err(|e| JsValue::from_str(&format!("invalid page_id: {e}")))?;
        self.resolve_inspector_preview();
        self.session
            .switch_page(page_id)
            .map_err(|e| JsValue::from_str(&e.to_string()))?;
        self.sync_page_camera();
        self.render()
    }

    /// Fits and centers the active page using the current viewport CSS size (`Ctrl+0` / `Shift+1`).
    pub fn fit_active_page(&mut self) -> Result<(), JsValue> {
        let (css_w, css_h) = self.viewport.css_size();
        self.fit_page(css_w, css_h)
    }

    /// Updates Space-key pan override state without touching document state or history.
    pub fn set_space_pan(&mut self, active: bool) {
        self.space_pan = active;
    }

    /// Pans the canvas by `(dx_css, dy_css)` CSS pixels without affecting undo/dirty state.
    pub fn pan_by(&mut self, dx_css: f64, dy_css: f64) -> Result<(), JsValue> {
        self.sync_page_camera();
        self.viewport.pan_by_css(dx_css, dy_css);
        self.save_active_camera();
        self.render()
    }

    /// Zooms by multiplicative `factor` centered on canvas CSS point `(css_x, css_y)`.
    pub fn zoom_at(&mut self, css_x: f64, css_y: f64, factor: f64) -> Result<(), JsValue> {
        self.sync_page_camera();
        self.viewport.zoom_by_factor_at_css(css_x, css_y, factor);
        self.save_active_camera();
        self.render()
    }

    /// Current viewport zoom factor (1.0 = 100%) for chrome readouts.
    pub fn zoom_level(&self) -> f64 {
        self.viewport.zoom
    }

    /// Zooms to exact `zoom` centered on canvas CSS point `(css_x, css_y)`.
    pub fn zoom_to_at(&mut self, css_x: f64, css_y: f64, zoom: f64) -> Result<(), JsValue> {
        self.sync_page_camera();
        self.viewport.zoom_at_css(css_x, css_y, zoom);
        self.save_active_camera();
        self.render()
    }

    /// Steps zoom in (`direction > 0`) or out (`direction < 0`) around the canvas center (`Ctrl+=/−`).
    pub fn zoom_step(&mut self, direction: i32) -> Result<(), JsValue> {
        self.sync_page_camera();
        self.viewport.zoom_step_around_center(direction);
        self.save_active_camera();
        self.render()
    }

    /// Resets zoom to 100% (`1.0`) centered on the current viewport (`Ctrl+1`).
    pub fn zoom_100(&mut self) -> Result<(), JsValue> {
        self.sync_page_camera();
        self.viewport.zoom_100_around_center();
        self.save_active_camera();
        self.render()
    }

    /// Fits the current selection into the viewport (`Shift+2`); returns `false` if selection is empty.
    pub fn zoom_selection(&mut self) -> Result<bool, JsValue> {
        self.sync_page_camera();
        let Some(bounds) = self.selection_bounds_on_active_page() else {
            return Ok(false);
        };
        let (css_w, css_h) = self.viewport.css_size();
        self.viewport.fit_rect(bounds, css_w, css_h, 8.0);
        self.save_active_camera();
        self.render()?;
        Ok(true)
    }

    /// Returns the current camera pose and CSS viewport bounds as JSON.
    pub fn camera_state_json(&self) -> Result<String, JsValue> {
        let (css_width, css_height) = self.viewport.css_size();
        let snapshot = CameraSnapshot {
            pan_x: self.viewport.pan_x,
            pan_y: self.viewport.pan_y,
            zoom: self.viewport.zoom,
            dpr: self.viewport.dpr,
            css_width,
            css_height,
            min_zoom: MIN_ZOOM,
            max_zoom: MAX_ZOOM,
        };
        serde_json::to_string(&snapshot).map_err(|e| JsValue::from_str(&e.to_string()))
    }

    pub fn set_tool(&mut self, tool: &str) {
        self.tool = match tool {
            "rectangle" => ActiveTool::Rectangle,
            "frame" => ActiveTool::Frame,
            "hand" => ActiveTool::Hand,
            _ => ActiveTool::Select,
        };
        self.gesture = GestureState::Idle;
    }

    pub fn set_default_fill(&mut self, hex: &str) -> Result<(), JsValue> {
        self.default_fill =
            RgbaColor::from_hex(hex).map_err(|e| JsValue::from_str(&e.to_string()))?;
        Ok(())
    }

    pub fn pointer_down(&mut self, css_x: f64, css_y: f64, button: i16) -> Result<String, JsValue> {
        self.pointer_down_ex(css_x, css_y, button, false, false, false, 1)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn pointer_down_ex(
        &mut self,
        css_x: f64,
        css_y: f64,
        button: i16,
        shift: bool,
        ctrl: bool,
        alt: bool,
        click_count: u32,
    ) -> Result<String, JsValue> {
        let _ = alt;
        if button == 1 || (button == 0 && (self.space_pan || matches!(self.tool, ActiveTool::Hand)))
        {
            self.gesture = GestureState::Panning {
                last_css: Point::new(css_x, css_y),
            };
            return serde_json::to_string(&PointerDownResult {
                selection_changed: false,
                cursor: "grabbing",
            })
            .map_err(|e| JsValue::from_str(&e.to_string()));
        }

        if button != 0 {
            return serde_json::to_string(&PointerDownResult {
                selection_changed: false,
                cursor: "default",
            })
            .map_err(|e| JsValue::from_str(&e.to_string()));
        }

        // Gesture renders ignore the Inspector preview; resolve any
        // pending edit first so no presented frame shows stale fill.
        // (Pan above retains the preview, which panning renders apply.)
        self.resolve_inspector_preview();
        let doc_pt = self.viewport.screen_css_to_doc(css_x, css_y);
        let mut selection_changed = false;
        let cursor;

        match self.tool {
            ActiveTool::Rectangle => {
                self.gesture = GestureState::CreatingShape {
                    start_doc: doc_pt,
                    current_doc: doc_pt,
                    is_frame: false,
                };
                cursor = "crosshair";
            }
            ActiveTool::Frame => {
                self.gesture = GestureState::CreatingShape {
                    start_doc: doc_pt,
                    current_doc: doc_pt,
                    is_frame: true,
                };
                cursor = "crosshair";
            }
            ActiveTool::Hand => {
                // Normally handled by the early pan branch above; kept
                // exhaustive and harmless if reached.
                self.gesture = GestureState::Panning {
                    last_css: Point::new(css_x, css_y),
                };
                cursor = "grabbing";
            }
            ActiveTool::Select => {
                if let Some(control) = self.hit_test_selection_controls(doc_pt) {
                    match control {
                        HitControl::ResizeSingle {
                            node_id,
                            handle_frac,
                            pose0,
                            parent_world,
                            proportional_only,
                            cursor: hit_cursor,
                        } => {
                            self.gesture = GestureState::ResizingSingle {
                                node_id,
                                handle_frac,
                                pose0,
                                parent_world,
                                proportional_only,
                                last_commands: Vec::new(),
                            };
                            cursor = hit_cursor;
                        }
                        HitControl::ResizeMulti {
                            roots,
                            handle_frac,
                            start_aabb,
                            proportional_only,
                            cursor: hit_cursor,
                        } => {
                            self.gesture = GestureState::ResizingMulti {
                                roots,
                                handle_frac,
                                start_aabb,
                                proportional_only,
                                last_commands: Vec::new(),
                            };
                            cursor = hit_cursor;
                        }
                        HitControl::Rotate {
                            roots,
                            pivot_doc,
                            single_base_rot,
                        } => {
                            let start_angle_deg = (doc_pt.y - pivot_doc.y)
                                .atan2(doc_pt.x - pivot_doc.x)
                                .to_degrees();
                            self.gesture = GestureState::RotatingSelection {
                                roots,
                                pivot_doc,
                                start_angle_deg,
                                single_base_rot,
                                last_commands: Vec::new(),
                            };
                            cursor = "grabbing";
                        }
                    }
                } else if let Some((guide_id, axis, pos)) = self.hit_test_guide(doc_pt) {
                    self.gesture = GestureState::DraggingGuide {
                        guide_id,
                        axis,
                        start_position: pos,
                        current_position: pos,
                        delete_on_release: false,
                    };
                    cursor = match axis {
                        GuideAxis::Vertical => "col-resize",
                        GuideAxis::Horizontal => "row-resize",
                    };
                } else {
                    let active_page = self.session.active_page();
                    let scope_id = self.session.editing_scope();
                    let hit_opt = if ctrl {
                        self.session
                            .document()
                            .hit_test_deepest(active_page, doc_pt.x, doc_pt.y)
                    } else {
                        self.session
                            .document()
                            .hit_test_scope(scope_id, doc_pt.x, doc_pt.y)
                    };

                    let selected_roots = movable_selected_roots(
                        self.session.document(),
                        active_page,
                        self.session.selection(),
                    );
                    let hit_selected_root = !ctrl
                        && !shift
                        && click_count == 1
                        && selected_roots.iter().any(|&rid| {
                            self.session
                                .document()
                                .is_point_inside_visible_node(rid, doc_pt.x, doc_pt.y)
                        });

                    if !ctrl
                        && !shift
                        && click_count >= 2
                        && let Some(hit_id) = hit_opt
                        && matches!(
                            self.session.document().nodes.get(&hit_id),
                            Some(Node::Frame(_) | Node::Group(_))
                        )
                    {
                        let _ = self.session.enter_scope(hit_id);
                        let inner_hit = self
                            .session
                            .document()
                            .hit_test_scope(hit_id, doc_pt.x, doc_pt.y);
                        let next_sel = inner_hit.map_or_else(Vec::new, |id| vec![id]);
                        if self.session.selection() != next_sel.as_slice() {
                            self.session.set_selection(next_sel);
                        }
                        selection_changed = true;
                        self.gesture = GestureState::Idle;
                        cursor = "default";
                    } else if hit_selected_root {
                        // Pressing inside an already-selected movable layer (even behind an overlapping
                        // Frame) keeps it selected for dragging; if released without dragging (< 1.5 screen px),
                        // `pending_narrow` switches selection to the topmost eligible layer at that point.
                        let pending_narrow = hit_opt
                            .filter(|top_id| self.session.selection() != [*top_id].as_slice());
                        let mut orig = Vec::with_capacity(selected_roots.len());
                        for &rid in &selected_roots {
                            if let Some((ox, oy)) = node_local_origin(self.session.document(), rid)
                            {
                                let parent_world = self
                                    .session
                                    .document()
                                    .parent_world_transform(rid)
                                    .unwrap_or(Affine::IDENTITY);
                                orig.push((rid, ox, oy, parent_world));
                            }
                        }
                        if let Some(start_aabb) = self.roots_world_aabb(&selected_roots)
                            && !orig.is_empty()
                        {
                            self.gesture = GestureState::DraggingNodes {
                                start_doc: doc_pt,
                                current_doc: doc_pt,
                                has_dragged: false,
                                ctrl_bypass: ctrl,
                                pending_narrow,
                                start_aabb,
                                original_positions: orig,
                                snap_lines: Vec::new(),
                            };
                            cursor = "move";
                        } else {
                            self.gesture = GestureState::Idle;
                            cursor = "default";
                        }
                    } else if let Some(hit_id) = hit_opt {
                        let mut drag_allowed = true;
                        if shift {
                            let mut next_sel = self.session.selection().to_vec();
                            if let Some(idx) = next_sel.iter().position(|&id| id == hit_id) {
                                next_sel.remove(idx);
                                drag_allowed = false;
                            } else {
                                next_sel.push(hit_id);
                            }
                            self.session.set_selection(next_sel);
                            selection_changed = true;
                        } else if !self.session.selection().contains(&hit_id) || ctrl {
                            self.session.set_selection(vec![hit_id]);
                            selection_changed = true;
                        }
                        let pending_narrow = if !shift
                            && !ctrl
                            && self.session.selection().len() > 1
                            && self.session.selection().contains(&hit_id)
                        {
                            Some(hit_id)
                        } else {
                            None
                        };

                        if drag_allowed && !self.session.selection().is_empty() {
                            let roots = movable_selected_roots(
                                self.session.document(),
                                active_page,
                                self.session.selection(),
                            );
                            let mut orig = Vec::with_capacity(roots.len());
                            for &rid in &roots {
                                if let Some((ox, oy)) =
                                    node_local_origin(self.session.document(), rid)
                                {
                                    let parent_world = self
                                        .session
                                        .document()
                                        .parent_world_transform(rid)
                                        .unwrap_or(Affine::IDENTITY);
                                    orig.push((rid, ox, oy, parent_world));
                                }
                            }
                            if let Some(start_aabb) = self.roots_world_aabb(&roots)
                                && !orig.is_empty()
                            {
                                self.gesture = GestureState::DraggingNodes {
                                    start_doc: doc_pt,
                                    current_doc: doc_pt,
                                    has_dragged: false,
                                    ctrl_bypass: ctrl,
                                    pending_narrow,
                                    start_aabb,
                                    original_positions: orig,
                                    snap_lines: Vec::new(),
                                };
                                cursor = "move";
                            } else {
                                self.gesture = GestureState::Idle;
                                cursor = "default";
                            }
                        } else {
                            self.gesture = GestureState::Idle;
                            cursor = "default";
                        }
                    } else {
                        let initial_selection = if shift {
                            self.session.selection().to_vec()
                        } else {
                            if !self.session.selection().is_empty() {
                                self.session.set_selection(Vec::new());
                                selection_changed = true;
                            }
                            Vec::new()
                        };
                        self.gesture = GestureState::Marquee {
                            start_doc: doc_pt,
                            current_doc: doc_pt,
                            additive: shift,
                            initial_selection,
                        };
                        cursor = "crosshair";
                    }
                }
            }
        }

        self.render()?;
        serde_json::to_string(&PointerDownResult {
            selection_changed,
            cursor,
        })
        .map_err(|e| JsValue::from_str(&e.to_string()))
    }

    pub fn pointer_move(&mut self, css_x: f64, css_y: f64) -> Result<bool, JsValue> {
        self.pointer_move_ex(css_x, css_y, false, false, false)
    }

    pub fn pointer_move_ex(
        &mut self,
        css_x: f64,
        css_y: f64,
        shift: bool,
        ctrl: bool,
        alt: bool,
    ) -> Result<bool, JsValue> {
        let doc_pt = self.viewport.screen_css_to_doc(css_x, css_y);
        let active_page = self.session.active_page();
        let zoom = self.viewport.zoom;
        let guides_visible = self.session.guides_visible();
        let doc = self.session.document();

        match &mut self.gesture {
            GestureState::Idle => Ok(false),
            GestureState::Panning { last_css } => {
                let dx = css_x - last_css.x;
                let dy = css_y - last_css.y;
                *last_css = Point::new(css_x, css_y);
                self.viewport.pan_by_css(dx, dy);
                self.save_active_camera();
                self.render()?;
                Ok(true)
            }
            GestureState::CreatingShape { current_doc, .. } => {
                *current_doc = doc_pt;
                self.render()?;
                Ok(true)
            }
            GestureState::Marquee {
                start_doc,
                current_doc,
                additive,
                initial_selection,
            } => {
                *current_doc = doc_pt;
                let marquee_rect = Rect::from_points(*start_doc, *current_doc);
                let scope_id = self.session.editing_scope();
                let mut hit_ids = doc.hit_test_marquee(scope_id, marquee_rect);
                if *additive {
                    let mut combined = initial_selection.clone();
                    for id in hit_ids {
                        if let Some(pos) = combined.iter().position(|&existing| existing == id) {
                            combined.remove(pos);
                        } else {
                            combined.push(id);
                        }
                    }
                    hit_ids = combined;
                }
                self.session.set_selection(hit_ids);
                self.render()?;
                Ok(true)
            }
            GestureState::DraggingNodes {
                start_doc,
                current_doc,
                has_dragged,
                ctrl_bypass,
                start_aabb,
                original_positions,
                snap_lines,
                ..
            } => {
                *current_doc = doc_pt;
                *ctrl_bypass = ctrl;
                if !*has_dragged && (doc_pt - *start_doc).hypot() * zoom >= 1.5 {
                    *has_dragged = true;
                }
                if *has_dragged {
                    let roots: Vec<NodeId> =
                        original_positions.iter().map(|&(id, _, _, _)| id).collect();
                    let raw_dx = doc_pt.x - start_doc.x;
                    let raw_dy = doc_pt.y - start_doc.y;
                    let snap = snap_drag_delta(
                        doc,
                        active_page,
                        &roots,
                        *start_aabb,
                        raw_dx,
                        raw_dy,
                        zoom,
                        guides_visible,
                        ctrl,
                    );
                    *snap_lines = snap.guides;
                } else {
                    snap_lines.clear();
                }
                self.render()?;
                Ok(true)
            }
            GestureState::ResizingSingle {
                node_id,
                handle_frac,
                pose0,
                parent_world,
                proportional_only,
                last_commands,
            } => {
                let (anchor_frac, new_size) = solve_single_obb_resize(
                    *pose0,
                    *parent_world,
                    *handle_frac,
                    doc_pt,
                    shift || *proportional_only,
                    alt,
                );
                *last_commands = build_resize_node_commands(doc, *node_id, anchor_frac, new_size);
                self.render()?;
                Ok(true)
            }
            GestureState::ResizingMulti {
                roots,
                handle_frac,
                start_aabb,
                proportional_only,
                last_commands,
            } => {
                let box_pose = NodePose {
                    x: start_aabb.x0,
                    y: start_aabb.y0,
                    width: start_aabb.width(),
                    height: start_aabb.height(),
                    rotation_deg: 0.0,
                };
                let (anchor_frac, new_size) = solve_single_obb_resize(
                    box_pose,
                    Affine::IDENTITY,
                    *handle_frac,
                    doc_pt,
                    shift || *proportional_only,
                    alt,
                );
                let (nx, ny) =
                    vekta_core::math::resize_with_fixed_anchor(box_pose, anchor_frac, new_size);
                let new_aabb = Rect::new(nx, ny, nx + new_size.0, ny + new_size.1);
                *last_commands = build_resize_multi_commands(doc, roots, *start_aabb, new_aabb);
                self.render()?;
                Ok(true)
            }
            GestureState::RotatingSelection {
                roots,
                pivot_doc,
                start_angle_deg,
                single_base_rot,
                last_commands,
            } => {
                let cur_angle = (doc_pt.y - pivot_doc.y)
                    .atan2(doc_pt.x - pivot_doc.x)
                    .to_degrees();
                let raw_delta = cur_angle - *start_angle_deg;
                let delta_deg = if shift {
                    if let Some(base) = *single_base_rot {
                        let snapped_total = ((base + raw_delta) / 15.0).round() * 15.0;
                        snapped_total - base
                    } else {
                        (raw_delta / 15.0).round() * 15.0
                    }
                } else {
                    raw_delta
                };
                *last_commands = build_rotate_nodes_commands(doc, roots, *pivot_doc, delta_deg);
                self.render()?;
                Ok(true)
            }
            GestureState::CreatingGuide {
                axis,
                position,
                over_canvas,
            } => {
                *over_canvas = css_x >= 0.0 && css_y >= 0.0;
                *position = match axis {
                    GuideAxis::Vertical => doc_pt.x,
                    GuideAxis::Horizontal => doc_pt.y,
                };
                self.render()?;
                Ok(true)
            }
            GestureState::DraggingGuide {
                axis,
                current_position,
                delete_on_release,
                ..
            } => {
                *delete_on_release = match axis {
                    GuideAxis::Vertical => css_x < 0.0,
                    GuideAxis::Horizontal => css_y < 0.0,
                };
                *current_position = match axis {
                    GuideAxis::Vertical => doc_pt.x,
                    GuideAxis::Horizontal => doc_pt.y,
                };
                self.render()?;
                Ok(true)
            }
        }
    }

    pub fn pointer_up(&mut self, css_x: f64, css_y: f64) -> Result<String, JsValue> {
        self.pointer_up_ex(css_x, css_y, false, false, false)
    }

    pub fn pointer_up_ex(
        &mut self,
        css_x: f64,
        css_y: f64,
        shift: bool,
        ctrl: bool,
        alt: bool,
    ) -> Result<String, JsValue> {
        let doc_pt = self.viewport.screen_css_to_doc(css_x, css_y);
        let gesture = std::mem::replace(&mut self.gesture, GestureState::Idle);
        let mut committed = false;
        let mut committed_mutation = None;
        let mut view_changed = false;
        let mut camera_changed = false;

        match gesture {
            GestureState::Idle => {}
            GestureState::Panning { .. } => {
                camera_changed = true;
            }
            GestureState::CreatingShape {
                start_doc,
                is_frame,
                ..
            } => {
                let raw_w = (doc_pt.x - start_doc.x).abs();
                let raw_h = (doc_pt.y - start_doc.y).abs();
                let (default_w, default_h) = if is_frame {
                    (320.0, 240.0)
                } else {
                    (160.0, 100.0)
                };
                let (wx, wy, width, height) = if raw_w < 4.0 && raw_h < 4.0 {
                    (
                        start_doc.x - default_w * 0.5,
                        start_doc.y - default_h * 0.5,
                        default_w,
                        default_h,
                    )
                } else {
                    (
                        start_doc.x.min(doc_pt.x),
                        start_doc.y.min(doc_pt.y),
                        raw_w.max(1.0),
                        raw_h.max(1.0),
                    )
                };

                let page_id = self.session.active_page();
                let scope_id = self.session.editing_scope();
                let parent_id = if !self.session.document().is_effectively_locked(scope_id) {
                    scope_id
                } else {
                    page_id
                };
                let parent_world = self
                    .session
                    .document()
                    .world_transform(parent_id)
                    .unwrap_or(Affine::IDENTITY);
                let (lx, ly, lrot) = recover_local_pose(
                    parent_world.inverse() * local_affine(wx, wy, width, height, 0.0),
                    width,
                    height,
                );
                let new_id = NodeId::new();
                let mut commands = if is_frame {
                    vec![EditorCommand::CreateFrame {
                        id: new_id,
                        parent_id,
                        name: None,
                        x: lx,
                        y: ly,
                        width,
                        height,
                        rotation_deg: lrot,
                        fill: Some(RgbaColor::WHITE),
                        clip_content: true,
                    }]
                } else {
                    let mut cmds = vec![EditorCommand::CreateRectangle {
                        id: new_id,
                        page_id: parent_id,
                        name: None,
                        x: lx,
                        y: ly,
                        width,
                        height,
                        fill: self.default_fill,
                    }];
                    if lrot.abs() > 1e-6 {
                        cmds.push(EditorCommand::SetNodeTransform {
                            node_id: new_id,
                            x: lx,
                            y: ly,
                            width,
                            height,
                            rotation_deg: lrot,
                        });
                    }
                    cmds
                };
                let label = if is_frame {
                    "Create Frame"
                } else {
                    "Create Rectangle"
                };
                let tx = Transaction::new(
                    self.session.revision(),
                    label,
                    std::mem::take(&mut commands),
                );
                let res = self
                    .session
                    .apply_transaction(tx)
                    .map_err(|e| JsValue::from_str(&e.to_string()))?;
                committed_mutation = Some(res);
                self.tool = ActiveTool::Select;
                committed = true;
                view_changed = true;
            }
            GestureState::Marquee { .. } => {
                view_changed = true;
            }
            GestureState::DraggingNodes {
                start_doc,
                has_dragged,
                pending_narrow,
                start_aabb,
                original_positions,
                ..
            } => {
                let moved = has_dragged || (doc_pt - start_doc).hypot() * self.viewport.zoom >= 1.5;
                if !moved {
                    if let Some(narrow_id) = pending_narrow {
                        self.session.set_selection(vec![narrow_id]);
                        view_changed = true;
                    }
                } else if !original_positions.is_empty() {
                    let roots: Vec<NodeId> =
                        original_positions.iter().map(|&(id, _, _, _)| id).collect();
                    let raw_dx = doc_pt.x - start_doc.x;
                    let raw_dy = doc_pt.y - start_doc.y;
                    let snap = snap_drag_delta(
                        self.session.document(),
                        self.session.active_page(),
                        &roots,
                        start_aabb,
                        raw_dx,
                        raw_dy,
                        self.viewport.zoom,
                        self.session.guides_visible(),
                        ctrl,
                    );
                    if snap.dx.abs() > 1e-6 || snap.dy.abs() > 1e-6 {
                        let mut commands = Vec::with_capacity(original_positions.len());
                        for &(node_id, _, _, parent_world) in &original_positions {
                            if let Some(local_delta) =
                                world_delta_to_local(parent_world, snap.dx, snap.dy)
                            {
                                commands.push(EditorCommand::MoveNodes {
                                    node_ids: vec![node_id],
                                    dx: local_delta.x,
                                    dy: local_delta.y,
                                });
                            }
                        }
                        if !commands.is_empty() {
                            let tx = Transaction::new(
                                self.session.revision(),
                                "Move Selection",
                                commands,
                            );
                            let res = self
                                .session
                                .apply_transaction(tx)
                                .map_err(|e| JsValue::from_str(&e.to_string()))?;
                            committed_mutation = Some(res);
                            committed = true;
                            view_changed = true;
                        }
                    }
                }
            }
            GestureState::ResizingSingle {
                node_id,
                handle_frac,
                pose0,
                parent_world,
                proportional_only,
                ..
            } => {
                let (anchor_frac, new_size) = solve_single_obb_resize(
                    pose0,
                    parent_world,
                    handle_frac,
                    doc_pt,
                    shift || proportional_only,
                    alt,
                );
                let commands = build_resize_node_commands(
                    self.session.document(),
                    node_id,
                    anchor_frac,
                    new_size,
                );
                if !commands.is_empty() {
                    let tx =
                        Transaction::new(self.session.revision(), "Resize Selection", commands);
                    let res = self
                        .session
                        .apply_transaction(tx)
                        .map_err(|e| JsValue::from_str(&e.to_string()))?;
                    committed_mutation = Some(res);
                    committed = true;
                    view_changed = true;
                }
            }
            GestureState::ResizingMulti {
                roots,
                handle_frac,
                start_aabb,
                proportional_only,
                ..
            } => {
                let box_pose = NodePose {
                    x: start_aabb.x0,
                    y: start_aabb.y0,
                    width: start_aabb.width(),
                    height: start_aabb.height(),
                    rotation_deg: 0.0,
                };
                let (anchor_frac, new_size) = solve_single_obb_resize(
                    box_pose,
                    Affine::IDENTITY,
                    handle_frac,
                    doc_pt,
                    shift || proportional_only,
                    alt,
                );
                let (nx, ny) =
                    vekta_core::math::resize_with_fixed_anchor(box_pose, anchor_frac, new_size);
                let new_aabb = Rect::new(nx, ny, nx + new_size.0, ny + new_size.1);
                let commands = build_resize_multi_commands(
                    self.session.document(),
                    &roots,
                    start_aabb,
                    new_aabb,
                );
                if !commands.is_empty() {
                    let tx =
                        Transaction::new(self.session.revision(), "Resize Selection", commands);
                    let res = self
                        .session
                        .apply_transaction(tx)
                        .map_err(|e| JsValue::from_str(&e.to_string()))?;
                    committed_mutation = Some(res);
                    committed = true;
                    view_changed = true;
                }
            }
            GestureState::RotatingSelection {
                roots,
                pivot_doc,
                start_angle_deg,
                single_base_rot,
                ..
            } => {
                let cur_angle = (doc_pt.y - pivot_doc.y)
                    .atan2(doc_pt.x - pivot_doc.x)
                    .to_degrees();
                let raw_delta = cur_angle - start_angle_deg;
                let delta_deg = if shift {
                    if let Some(base) = single_base_rot {
                        ((base + raw_delta) / 15.0).round() * 15.0 - base
                    } else {
                        (raw_delta / 15.0).round() * 15.0
                    }
                } else {
                    raw_delta
                };
                let commands = build_rotate_nodes_commands(
                    self.session.document(),
                    &roots,
                    pivot_doc,
                    delta_deg,
                );
                if !commands.is_empty() {
                    let tx =
                        Transaction::new(self.session.revision(), "Rotate Selection", commands);
                    let res = self
                        .session
                        .apply_transaction(tx)
                        .map_err(|e| JsValue::from_str(&e.to_string()))?;
                    committed_mutation = Some(res);
                    committed = true;
                    view_changed = true;
                }
            }
            GestureState::CreatingGuide { axis, .. } => {
                let over_canvas = css_x >= 0.0 && css_y >= 0.0;
                if over_canvas {
                    let position = match axis {
                        GuideAxis::Vertical => doc_pt.x,
                        GuideAxis::Horizontal => doc_pt.y,
                    };
                    let page_id = self.session.active_page();
                    let tx = Transaction::new(
                        self.session.revision(),
                        "Create Guide",
                        vec![EditorCommand::CreateGuide {
                            id: NodeId::new(),
                            page_id,
                            axis,
                            position,
                        }],
                    );
                    let res = self
                        .session
                        .apply_transaction(tx)
                        .map_err(|e| JsValue::from_str(&e.to_string()))?;
                    committed_mutation = Some(res);
                    committed = true;
                    view_changed = true;
                }
            }
            GestureState::DraggingGuide {
                guide_id,
                axis,
                start_position,
                ..
            } => {
                let delete_on_release = match axis {
                    GuideAxis::Vertical => css_x < 0.0,
                    GuideAxis::Horizontal => css_y < 0.0,
                };
                let page_id = self.session.active_page();
                if delete_on_release {
                    let tx = Transaction::new(
                        self.session.revision(),
                        "Delete Guide",
                        vec![EditorCommand::DeleteGuide { page_id, guide_id }],
                    );
                    let res = self
                        .session
                        .apply_transaction(tx)
                        .map_err(|e| JsValue::from_str(&e.to_string()))?;
                    committed_mutation = Some(res);
                    committed = true;
                    view_changed = true;
                } else {
                    let position = match axis {
                        GuideAxis::Vertical => doc_pt.x,
                        GuideAxis::Horizontal => doc_pt.y,
                    };
                    if (position - start_position).abs() > 1e-4 {
                        let tx = Transaction::new(
                            self.session.revision(),
                            "Move Guide",
                            vec![EditorCommand::MoveGuide {
                                page_id,
                                guide_id,
                                position,
                            }],
                        );
                        let res = self
                            .session
                            .apply_transaction(tx)
                            .map_err(|e| JsValue::from_str(&e.to_string()))?;
                        committed_mutation = Some(res);
                        committed = true;
                        view_changed = true;
                    }
                }
            }
        }

        let active_tool = match self.tool {
            ActiveTool::Select => "select",
            ActiveTool::Rectangle => "rectangle",
            ActiveTool::Frame => "frame",
            ActiveTool::Hand => "hand",
        };
        if let Some(mutation) = committed_mutation {
            self.finalize_committed_mutation(mutation);
        } else {
            self.render()?;
        }
        serde_json::to_string(&PointerUpResult {
            committed,
            view_changed,
            camera_changed,
            active_tool,
        })
        .map_err(|e| JsValue::from_str(&e.to_string()))
    }

    /// Returns the appropriate CSS cursor while hovering idle at `(css_x, css_y)`.
    pub fn hover_cursor(&self, css_x: f64, css_y: f64) -> String {
        if self.space_pan {
            return "grab".to_string();
        }
        if matches!(self.tool, ActiveTool::Rectangle | ActiveTool::Frame) {
            return "crosshair".to_string();
        }
        let doc_pt = self.viewport.screen_css_to_doc(css_x, css_y);
        if let Some(control) = self.hit_test_selection_controls(doc_pt) {
            return match control {
                HitControl::ResizeSingle { cursor, .. }
                | HitControl::ResizeMulti { cursor, .. } => cursor.to_string(),
                HitControl::Rotate { .. } => "grab".to_string(),
            };
        }
        if let Some((_, axis, _)) = self.hit_test_guide(doc_pt) {
            return match axis {
                GuideAxis::Vertical => "col-resize".to_string(),
                GuideAxis::Horizontal => "row-resize".to_string(),
            };
        }
        let doc = self.session.document();
        let active_page = self.session.active_page();
        let roots = movable_selected_roots(doc, active_page, self.session.selection());
        if roots
            .iter()
            .any(|&rid| doc.is_point_inside_visible_node(rid, doc_pt.x, doc_pt.y))
        {
            return "move".to_string();
        }
        "default".to_string()
    }

    /// Computes full adaptive canvas cursor state (`kind`, `angle_deg`, `tone`, `surface_hex`,
    /// `css_cursor`) at canvas CSS coordinates `(css_x, css_y)` using only local scene data.
    pub fn canvas_cursor_json(&self, css_x: f64, css_y: f64) -> Result<String, JsValue> {
        let doc_pt = self.viewport.screen_css_to_doc(css_x, css_y);
        let doc = self.session.document();
        let active_page = self.session.active_page();
        let surface = doc.sample_surface_color_at(active_page, doc_pt.x, doc_pt.y);
        let tone = if surface.is_light() { "black" } else { "white" };

        let (kind, angle_deg, css_cursor): (&'static str, f64, String) = match &self.gesture {
            GestureState::Panning { .. } => ("hand_closed", 0.0, "grabbing".to_string()),
            _ if self.space_pan => ("hand_open", 0.0, "grab".to_string()),
            _ if matches!(self.tool, ActiveTool::Hand) => ("hand_open", 0.0, "grab".to_string()),
            GestureState::CreatingShape { .. } | GestureState::Marquee { .. } => {
                ("crosshair", 0.0, "crosshair".to_string())
            }
            GestureState::DraggingNodes { .. } => ("move", 0.0, "move".to_string()),
            GestureState::ResizingSingle {
                node_id,
                handle_frac,
                ..
            } => {
                let world_rot = doc
                    .world_transform(*node_id)
                    .map(|w| {
                        let [a, b, _, _, _, _] = w.as_coeffs();
                        b.atan2(a).to_degrees()
                    })
                    .unwrap_or(0.0);
                let angle = resize_angle_for_handle(*handle_frac, world_rot);
                (
                    "resize",
                    angle,
                    resize_cursor_for_handle(*handle_frac, world_rot).to_string(),
                )
            }
            GestureState::ResizingMulti { handle_frac, .. } => {
                let angle = resize_angle_for_handle(*handle_frac, 0.0);
                (
                    "resize",
                    angle,
                    resize_cursor_for_handle(*handle_frac, 0.0).to_string(),
                )
            }
            GestureState::RotatingSelection { pivot_doc, .. } => {
                let angle = ((doc_pt.y - pivot_doc.y)
                    .atan2(doc_pt.x - pivot_doc.x)
                    .to_degrees()
                    + 450.0)
                    % 360.0;
                ("rotate", angle, "grabbing".to_string())
            }
            GestureState::CreatingGuide { axis, .. } | GestureState::DraggingGuide { axis, .. } => {
                match axis {
                    GuideAxis::Vertical => ("col_resize", 0.0, "col-resize".to_string()),
                    GuideAxis::Horizontal => ("row_resize", 90.0, "row-resize".to_string()),
                }
            }
            GestureState::Idle => {
                if matches!(self.tool, ActiveTool::Rectangle | ActiveTool::Frame) {
                    ("crosshair", 0.0, "crosshair".to_string())
                } else if let Some(control) = self.hit_test_selection_controls(doc_pt) {
                    match control {
                        HitControl::ResizeSingle {
                            node_id,
                            handle_frac,
                            cursor,
                            ..
                        } => {
                            let world_rot = doc
                                .world_transform(node_id)
                                .map(|w| {
                                    let [a, b, _, _, _, _] = w.as_coeffs();
                                    b.atan2(a).to_degrees()
                                })
                                .unwrap_or(0.0);
                            (
                                "resize",
                                resize_angle_for_handle(handle_frac, world_rot),
                                cursor.to_string(),
                            )
                        }
                        HitControl::ResizeMulti {
                            handle_frac,
                            cursor,
                            ..
                        } => (
                            "resize",
                            resize_angle_for_handle(handle_frac, 0.0),
                            cursor.to_string(),
                        ),
                        HitControl::Rotate { pivot_doc, .. } => {
                            let angle = ((doc_pt.y - pivot_doc.y)
                                .atan2(doc_pt.x - pivot_doc.x)
                                .to_degrees()
                                + 450.0)
                                % 360.0;
                            ("rotate", angle, "grab".to_string())
                        }
                    }
                } else if let Some((_, axis, _)) = self.hit_test_guide(doc_pt) {
                    match axis {
                        GuideAxis::Vertical => ("col_resize", 0.0, "col-resize".to_string()),
                        GuideAxis::Horizontal => ("row_resize", 90.0, "row-resize".to_string()),
                    }
                } else {
                    let roots = movable_selected_roots(doc, active_page, self.session.selection());
                    if roots
                        .iter()
                        .any(|&rid| doc.is_point_inside_visible_node(rid, doc_pt.x, doc_pt.y))
                    {
                        ("move", 0.0, "move".to_string())
                    } else {
                        ("arrow", 0.0, "default".to_string())
                    }
                }
            }
        };

        serde_json::to_string(&CanvasCursorState {
            kind,
            angle_deg,
            tone,
            surface_hex: surface.to_hex(),
            css_cursor,
        })
        .map_err(|e| JsValue::from_str(&e.to_string()))
    }

    /// Applies an Inspector transform change for `node_id`, modifying only `Some` fields and
    /// routing `Group` resizing cleanly through child-scaling commands in one undo step.
    pub fn transform_node_from_inspector(
        &mut self,
        node_id_str: &str,
        x: Option<f64>,
        y: Option<f64>,
        width: Option<f64>,
        height: Option<f64>,
        rotation_deg: Option<f64>,
    ) -> Result<bool, JsValue> {
        let node_id: NodeId = serde_json::from_str(&format!("\"{node_id_str}\""))
            .map_err(|e| JsValue::from_str(&format!("invalid node_id: {e}")))?;
        let commands = build_inspector_transform_commands(
            self.session.document(),
            node_id,
            x,
            y,
            width,
            height,
            rotation_deg,
        );
        self.inspector_preview = None;
        if commands.is_empty() {
            return Ok(false);
        }
        let tx = Transaction::new(self.session.revision(), "Transform Node", commands);
        let res = self
            .session
            .apply_transaction(tx)
            .map_err(|e| JsValue::from_str(&e.to_string()))?;
        self.finalize_committed_mutation(res);
        Ok(true)
    }

    /// Allowlist + identifier/geometry validation for transient previews
    /// (S17). Only the four variants `apply_preview_commands` implements
    /// are accepted; structural/mutation commands are rejected before any
    /// preview state is stored. Geometry must be finite, at least
    /// `MIN_RECT_SIZE`, and within the supported magnitude envelope.
    fn validate_preview_commands(&self, commands: &[EditorCommand]) -> Result<(), JsValue> {
        vekta_core::ops::validate_preview_commands(self.session.document(), commands)
            .map_err(|e| JsValue::from_str(&e.to_string()))
    }

    /// Sets a transient Inspector transform preview for `node_id` and re-renders the canvas
    /// without mutating `Document`, `revision`, `undo_depth`, or `pending_journal`.
    pub fn preview_inspector_transform(
        &mut self,
        node_id_str: &str,
        x: Option<f64>,
        y: Option<f64>,
        width: Option<f64>,
        height: Option<f64>,
        rotation_deg: Option<f64>,
    ) -> Result<bool, JsValue> {
        let node_id: NodeId = serde_json::from_str(&format!("\"{node_id_str}\""))
            .map_err(|e| JsValue::from_str(&format!("invalid node_id: {e}")))?;
        let commands = build_inspector_transform_commands(
            self.session.document(),
            node_id,
            x,
            y,
            width,
            height,
            rotation_deg,
        );
        if commands.is_empty() {
            self.inspector_preview = None;
            self.render()?;
            return Ok(false);
        }
        self.validate_preview_commands(&commands)?;
        self.inspector_preview = Some(commands);
        self.render()?;
        Ok(true)
    }

    /// Sets transient Inspector preview commands (e.g. `SetFill`, `ClearFill`, `ResizePage`)
    /// from JSON and re-renders the canvas without touching history, revision, or recovery state.
    pub fn preview_inspector_commands_json(
        &mut self,
        commands_json: &str,
    ) -> Result<bool, JsValue> {
        vekta_core::ops::check_preview_json_len(commands_json.len())
            .map_err(|e| JsValue::from_str(&e.to_string()))?;
        let commands: Vec<EditorCommand> = serde_json::from_str(commands_json)
            .map_err(|e| JsValue::from_str(&format!("invalid preview commands JSON: {e}")))?;
        self.validate_preview_commands(&commands)?;
        if commands.is_empty() {
            self.inspector_preview = None;
            self.render()?;
            return Ok(false);
        }
        self.inspector_preview = Some(commands);
        self.render()?;
        Ok(true)
    }

    /// Resolves a pending Inspector preview by committing it as exactly
    /// one transaction (alpha.7 flicker fix). Selection-driven renders
    /// must never discard the preview and present the stale committed
    /// document for a frame before the frontend's blur-commit lands, so
    /// selection/page-switch/pointer entry points call this BEFORE
    /// changing selection or starting a gesture. Every pending edit is
    /// committed, explicitly canceled (Escape/undo paths clear without
    /// resolving), or rejected with an observable error — never silently
    /// dropped: an apply failure queues an `INSPECTOR_EDIT_REJECTED`
    /// mutation outcome for the host to surface, and selection still
    /// proceeds. Returns whether a transaction was committed.
    fn resolve_inspector_preview(&mut self) -> bool {
        let Some(commands) = self.inspector_preview.take() else {
            return false;
        };
        if commands.is_empty() {
            return false;
        }
        let tx = Transaction::new(self.session.revision(), "Inspector Edit", commands);
        match self.session.apply_transaction(tx.clone()) {
            Ok(res) => {
                self.finalize_committed_mutation(res);
                true
            }
            Err(error) => {
                self.queue_rejected_preview_outcome(
                    &tx,
                    format!("INSPECTOR_EDIT_REJECTED: {error}"),
                );
                false
            }
        }
    }

    /// Queues an observable rejection outcome for a preview that could
    /// not be committed. The placeholder summary/record carry
    /// resulting == base revision (no document change, nothing enters
    /// the journal); the host distinguishes rejections by the
    /// `INSPECTOR_EDIT_REJECTED:` render_error prefix.
    fn queue_rejected_preview_outcome(&mut self, tx: &Transaction, message: String) {
        let rev = self.session.revision();
        let summary = TransactionSummary {
            transaction_id: tx.transaction_id,
            base_revision: rev,
            resulting_revision: rev,
            label: "Inspector Edit (rejected)".to_string(),
            created_nodes: Vec::new(),
            modified_nodes: Vec::new(),
            deleted_nodes: Vec::new(),
        };
        let recovery_record = RecoveryRecord {
            document_id: self.session.document().id,
            transaction_id: tx.transaction_id,
            base_revision: rev,
            resulting_revision: rev,
            action: RecoveryRecordKind::ApplyTransaction {
                transaction: tx.clone(),
            },
        };
        if self.pending_mutation_outcomes.len() >= MAX_PENDING_MUTATION_OUTCOMES {
            self.pending_mutation_outcomes.pop_front();
        }
        self.pending_mutation_outcomes.push_back(MutationOutcome {
            summary,
            view: self.session.view_state(),
            recovery_record,
            render_error: Some(message),
        });
    }

    /// Clears any active transient Inspector preview and re-renders the committed document.
    pub fn clear_inspector_preview(&mut self) -> Result<bool, JsValue> {
        if self.inspector_preview.take().is_some() {
            self.render()?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    /// Renders the current canvas scene (including any active transient Inspector preview) using the
    /// CPU renderer and returns flat `[R, G, B, A, ...]` pixel bytes for deterministic verification.
    pub fn render_cpu_rgba_snapshot(&mut self) -> Vec<u8> {
        let (render_doc, overlays) = Self::build_render_inputs(
            &self.session,
            &self.gesture,
            self.inspector_preview.as_deref(),
            self.default_fill,
            &self.viewport,
        );
        let (_, _, rgba) = self.cpu_renderer.render_rgba_with_overlays(
            render_doc.as_ref(),
            self.session.active_page(),
            self.session.selection(),
            &overlays,
            &self.viewport,
        );
        rgba
    }

    pub fn start_ruler_guide(&mut self, axis: &str, css_x: f64, css_y: f64) -> Result<(), JsValue> {
        let parsed = match axis {
            "vertical" => GuideAxis::Vertical,
            _ => GuideAxis::Horizontal,
        };
        let doc_pt = self.viewport.screen_css_to_doc(css_x, css_y);
        let position = match parsed {
            GuideAxis::Vertical => doc_pt.x,
            GuideAxis::Horizontal => doc_pt.y,
        };
        self.session.set_guides_visible(true);
        self.gesture = GestureState::CreatingGuide {
            axis: parsed,
            position,
            over_canvas: css_x >= 0.0 && css_y >= 0.0,
        };
        self.render()
    }

    pub fn move_ruler_guide(&mut self, css_x: f64, css_y: f64) -> Result<(), JsValue> {
        let _ = self.pointer_move_ex(css_x, css_y, false, false, false)?;
        Ok(())
    }

    pub fn finish_ruler_guide(&mut self, css_x: f64, css_y: f64) -> Result<bool, JsValue> {
        let raw = self.pointer_up_ex(css_x, css_y, false, false, false)?;
        let res: serde_json::Value =
            serde_json::from_str(&raw).map_err(|e| JsValue::from_str(&e.to_string()))?;
        Ok(res["committed"].as_bool().unwrap_or(false))
    }

    pub fn enter_scope(&mut self, container_id: &str) -> Result<(), JsValue> {
        let id: NodeId = serde_json::from_str(&format!("\"{container_id}\""))
            .map_err(|e| JsValue::from_str(&format!("invalid container_id: {e}")))?;
        self.session
            .enter_scope(id)
            .map_err(|e| JsValue::from_str(&e.to_string()))?;
        self.render()
    }

    pub fn exit_scope(&mut self) -> Result<bool, JsValue> {
        let exited = self.session.exit_scope();
        if exited {
            self.render()?;
        }
        Ok(exited)
    }

    pub fn set_guides_visible(&mut self, visible: bool) -> Result<(), JsValue> {
        self.session.set_guides_visible(visible);
        self.render()
    }

    pub fn align_selection(&mut self, option: &str) -> Result<bool, JsValue> {
        let opt = match option {
            "left" => AlignOption::Left,
            "center_x" => AlignOption::CenterX,
            "right" => AlignOption::Right,
            "top" => AlignOption::Top,
            "middle_y" => AlignOption::MiddleY,
            "bottom" => AlignOption::Bottom,
            _ => {
                return Err(JsValue::from_str(&format!(
                    "unknown align option: {option}"
                )));
            }
        };
        let commands = build_align_commands(
            self.session.document(),
            self.session.active_page(),
            self.session.selection(),
            opt,
        );
        if commands.is_empty() {
            return Ok(false);
        }
        let label = format!("Align {}", option.replace('_', " "));
        let tx = Transaction::new(self.session.revision(), label, commands);
        let res = self
            .session
            .apply_transaction(tx)
            .map_err(|e| JsValue::from_str(&e.to_string()))?;
        self.finalize_committed_mutation(res);
        Ok(true)
    }

    pub fn distribute_selection(&mut self, axis: &str) -> Result<bool, JsValue> {
        let dist_axis = match axis {
            "horizontal" => DistributeAxis::Horizontal,
            "vertical" => DistributeAxis::Vertical,
            _ => {
                return Err(JsValue::from_str(&format!(
                    "unknown distribute axis: {axis}"
                )));
            }
        };
        let commands = build_distribute_commands(
            self.session.document(),
            self.session.active_page(),
            self.session.selection(),
            dist_axis,
        );
        if commands.is_empty() {
            return Ok(false);
        }
        let label = match dist_axis {
            DistributeAxis::Horizontal => "Distribute Horizontally",
            DistributeAxis::Vertical => "Distribute Vertically",
        };
        let tx = Transaction::new(self.session.revision(), label, commands);
        let res = self
            .session
            .apply_transaction(tx)
            .map_err(|e| JsValue::from_str(&e.to_string()))?;
        self.finalize_committed_mutation(res);
        Ok(true)
    }

    pub fn group_selection(&mut self) -> Result<bool, JsValue> {
        let (commands, _) = build_group_selection_commands(
            self.session.document(),
            self.session.active_page(),
            self.session.selection(),
        );
        if commands.is_empty() {
            return Ok(false);
        }
        let tx = Transaction::new(self.session.revision(), "Group", commands);
        let res = self
            .session
            .apply_transaction(tx)
            .map_err(|e| JsValue::from_str(&e.to_string()))?;
        self.finalize_committed_mutation(res);
        Ok(true)
    }

    pub fn ungroup_selection(&mut self) -> Result<bool, JsValue> {
        let (commands, released_children) = build_ungroup_selection_commands(
            self.session.document(),
            self.session.active_page(),
            self.session.selection(),
        );
        if commands.is_empty() {
            return Ok(false);
        }
        let tx = Transaction::new(self.session.revision(), "Ungroup", commands);
        let res = self
            .session
            .apply_transaction(tx)
            .map_err(|e| JsValue::from_str(&e.to_string()))?;
        if !released_children.is_empty() {
            self.session.set_selection(released_children);
        }
        self.finalize_committed_mutation(res);
        Ok(true)
    }

    /// Captures selected roots on the active page into versioned `vekta/clipboard.v1` JSON.
    pub fn copy_selection_json(&mut self) -> Result<Option<String>, JsValue> {
        let Some(payload) = copy_selection_to_clipboard(
            self.session.document(),
            self.session.active_page(),
            self.session.selection(),
        ) else {
            return Ok(None);
        };
        let serialized =
            serde_json::to_string(&payload).map_err(|e| JsValue::from_str(&e.to_string()))?;
        self.internal_clipboard = Some(payload);
        self.last_paste_signature = None;
        Ok(Some(serialized))
    }

    /// Pastes a serialized `vekta/clipboard.v1` JSON string (or falls back to the engine's
    /// internal clipboard when `clipboard_json` is `None`). Unsupported payloads cleanly return
    /// `Ok(false)` without mutating the document.
    pub fn paste_clipboard_json(
        &mut self,
        clipboard_json: Option<String>,
    ) -> Result<bool, JsValue> {
        let payload = match clipboard_json {
            Some(raw) => match parse_clipboard_payload(&raw) {
                Ok(parsed) => parsed,
                Err(_) => return Ok(false),
            },
            None => match &self.internal_clipboard {
                Some(cached) => cached.clone(),
                None => return Ok(false),
            },
        };

        let doc = self.session.document();
        let active_page = self.session.active_page();
        let scope = self.session.editing_scope();
        let destination_parent = if doc.parent_page_of(scope) == Some(active_page)
            && matches!(
                doc.nodes.get(&scope),
                Some(Node::Page(_) | Node::Frame(_) | Node::Group(_))
            ) {
            scope
        } else {
            active_page
        };
        if doc.is_effectively_locked(destination_parent) {
            return Ok(false);
        }

        let canonical_sig = serde_json::to_string(&payload).unwrap_or_default();
        let step = match &self.last_paste_signature {
            Some((prev_sig, prev_parent, prev_step))
                if *prev_sig == canonical_sig && *prev_parent == destination_parent =>
            {
                prev_step + 1
            }
            _ => 0,
        };
        let offset = (step as f64 * 10.0, step as f64 * 10.0);

        let (commands, pasted_roots) =
            build_paste_commands(doc, destination_parent, &payload, offset);
        if commands.is_empty() {
            return Ok(false);
        }

        let tx = Transaction::new(self.session.revision(), "Paste", commands);
        let res = self
            .session
            .apply_transaction(tx)
            .map_err(|e| JsValue::from_str(&e.to_string()))?;
        self.session.set_selection(pasted_roots);
        self.internal_clipboard = Some(payload);
        self.last_paste_signature = Some((canonical_sig, destination_parent, step));
        self.finalize_committed_mutation(res);
        Ok(true)
    }

    /// Duplicates movable selected roots immediately above each source in layer order with a
    /// `(+10, +10)` page-unit offset in one undoable transaction.
    pub fn duplicate_selection(&mut self) -> Result<bool, JsValue> {
        let (commands, duplicated_roots) = build_duplicate_commands(
            self.session.document(),
            self.session.active_page(),
            self.session.selection(),
        );
        if commands.is_empty() {
            return Ok(false);
        }
        let tx = Transaction::new(self.session.revision(), "Duplicate", commands);
        let res = self
            .session
            .apply_transaction(tx)
            .map_err(|e| JsValue::from_str(&e.to_string()))?;
        self.session.set_selection(duplicated_roots);
        self.finalize_committed_mutation(res);
        Ok(true)
    }

    pub fn create_page(
        &mut self,
        name: Option<String>,
        surface: Option<String>,
    ) -> Result<String, JsValue> {
        let page_id = NodeId::new();
        let (width, height, background, surface) =
            match surface.as_deref().unwrap_or("legacy_bounded") {
                "infinite" => (
                    0.0,
                    0.0,
                    Document::DEFAULT_CANVAS_BACKGROUND,
                    PageSurface::Infinite,
                ),
                _ => (
                    Document::DEFAULT_PAGE_WIDTH,
                    Document::DEFAULT_PAGE_HEIGHT,
                    RgbaColor::WHITE,
                    PageSurface::LegacyBounded,
                ),
            };
        let tx = Transaction::new(
            self.session.revision(),
            "Create Page",
            vec![EditorCommand::CreatePage {
                id: page_id,
                name,
                width,
                height,
                background,
                surface,
            }],
        );
        let res = self
            .session
            .apply_transaction(tx)
            .map_err(|e| JsValue::from_str(&e.to_string()))?;
        // Finalize (journal + outcome) BEFORE the fallible navigation:
        // a switch failure must never strand a committed mutation
        // without its recovery record (3.2).
        self.finalize_committed_mutation(res);
        self.session
            .switch_page(page_id)
            .map_err(|e| JsValue::from_str(&e.to_string()))?;
        Ok(page_id.to_string())
    }

    /// Creates a frame of the given size at a predictable visible
    /// location: centered on the current viewport, cascaded by +24px
    /// per existing sibling frame (mod 8) so repeated creations do not
    /// stack invisibly. The new frame becomes the selection.
    pub fn create_frame_preset(
        &mut self,
        width: f64,
        height: f64,
        name: Option<String>,
    ) -> Result<String, JsValue> {
        self.sync_page_camera();
        let (css_w, css_h) = self.viewport.css_size();
        let center = self.viewport.screen_css_to_doc(css_w * 0.5, css_h * 0.5);
        let parent_id = self.session.editing_scope();
        let sibling_frames = match self.session.document().nodes.get(&parent_id) {
            Some(Node::Page(p)) => p
                .children
                .iter()
                .filter(|id| matches!(self.session.document().nodes.get(id), Some(Node::Frame(_))))
                .count(),
            Some(Node::Frame(f)) => f
                .children
                .iter()
                .filter(|id| matches!(self.session.document().nodes.get(id), Some(Node::Frame(_))))
                .count(),
            Some(Node::Group(g)) => g
                .children
                .iter()
                .filter(|id| matches!(self.session.document().nodes.get(id), Some(Node::Frame(_))))
                .count(),
            _ => 0,
        };
        let offset = (sibling_frames % 8) as f64 * 24.0;
        let frame_id = NodeId::new();
        let tx = Transaction::new(
            self.session.revision(),
            "Create Frame",
            vec![EditorCommand::CreateFrame {
                id: frame_id,
                parent_id,
                name,
                x: center.x - width / 2.0 + offset,
                y: center.y - height / 2.0 + offset,
                width,
                height,
                rotation_deg: 0.0,
                fill: Some(RgbaColor::WHITE),
                clip_content: true,
            }],
        );
        let res = self
            .session
            .apply_transaction(tx)
            .map_err(|e| JsValue::from_str(&e.to_string()))?;
        self.finalize_committed_mutation(res);
        self.session.set_selection(vec![frame_id]);
        self.render()?;
        Ok(frame_id.to_string())
    }

    pub fn duplicate_page(&mut self, page_id_str: &str) -> Result<String, JsValue> {
        let source_id: NodeId = serde_json::from_str(&format!("\"{page_id_str}\""))
            .map_err(|e| JsValue::from_str(&format!("invalid page_id: {e}")))?;
        // Build the deterministic replacement map (preorder node ids,
        // then guide ids) from owned data before mutating the session.
        let (node_replacements, guide_replacements, new_page_id) = {
            let doc = self.session.document();
            let mut subtree_ids: Vec<NodeId> = Vec::new();
            let mut stack: Vec<NodeId> = vec![source_id];
            while let Some(id) = stack.pop() {
                subtree_ids.push(id);
                let children: Vec<NodeId> = match doc.nodes.get(&id) {
                    Some(Node::Page(p)) => p.children.clone(),
                    Some(Node::Frame(f)) => f.children.clone(),
                    Some(Node::Group(g)) => g.children.clone(),
                    _ => Vec::new(),
                };
                stack.extend(children.iter().rev().copied());
            }
            let node_replacements: Vec<(NodeId, NodeId)> = subtree_ids
                .iter()
                .map(|old| (*old, NodeId::new()))
                .collect();
            let guide_replacements: Vec<(NodeId, NodeId)> = match doc.nodes.get(&source_id) {
                Some(Node::Page(p)) => p.guides.iter().map(|g| (g.id, NodeId::new())).collect(),
                _ => Vec::new(),
            };
            let new_page_id = node_replacements
                .first()
                .map(|(_, new_id)| *new_id)
                .unwrap_or(source_id);
            (node_replacements, guide_replacements, new_page_id)
        };
        let tx = Transaction::new(
            self.session.revision(),
            "Duplicate Page",
            vec![EditorCommand::DuplicatePage {
                source_page_id: source_id,
                node_replacements,
                guide_replacements,
            }],
        );
        let res = self
            .session
            .apply_transaction(tx)
            .map_err(|e| JsValue::from_str(&e.to_string()))?;
        // Finalize BEFORE switching to the duplicate (same 3.2 contract
        // as create_page): a navigation failure must never strand the
        // committed duplication without its recovery record.
        self.finalize_committed_mutation(res);
        self.session
            .switch_page(new_page_id)
            .map_err(|e| JsValue::from_str(&e.to_string()))?;
        Ok(new_page_id.to_string())
    }

    pub fn delete_page(&mut self, page_id_str: &str) -> Result<(), JsValue> {
        let page_id: NodeId = serde_json::from_str(&format!("\"{page_id_str}\""))
            .map_err(|e| JsValue::from_str(&format!("invalid page_id: {e}")))?;
        let tx = Transaction::new(
            self.session.revision(),
            "Delete Page",
            vec![EditorCommand::DeletePage { page_id }],
        );
        let res = self
            .session
            .apply_transaction(tx)
            .map_err(|e| JsValue::from_str(&e.to_string()))?;
        self.finalize_committed_mutation(res);
        Ok(())
    }

    pub fn reorder_page(&mut self, page_id_str: &str, new_index: usize) -> Result<(), JsValue> {
        let page_id: NodeId = serde_json::from_str(&format!("\"{page_id_str}\""))
            .map_err(|e| JsValue::from_str(&format!("invalid page_id: {e}")))?;
        let tx = Transaction::new(
            self.session.revision(),
            "Reorder Page",
            vec![EditorCommand::ReorderPage { page_id, new_index }],
        );
        let res = self
            .session
            .apply_transaction(tx)
            .map_err(|e| JsValue::from_str(&e.to_string()))?;
        self.finalize_committed_mutation(res);
        Ok(())
    }

    pub fn reparent_nodes(
        &mut self,
        node_ids_json: &str,
        new_parent_id_str: &str,
        index: Option<usize>,
    ) -> Result<(), JsValue> {
        let node_ids: Vec<NodeId> = serde_json::from_str(node_ids_json)
            .map_err(|e| JsValue::from_str(&format!("invalid node_ids: {e}")))?;
        let new_parent_id: NodeId = serde_json::from_str(&format!("\"{new_parent_id_str}\""))
            .map_err(|e| JsValue::from_str(&format!("invalid new_parent_id: {e}")))?;
        let tx = Transaction::new(
            self.session.revision(),
            "Reorder / Reparent Layer",
            vec![EditorCommand::ReparentNodes {
                node_ids,
                new_parent_id,
                index,
            }],
        );
        let res = self
            .session
            .apply_transaction(tx)
            .map_err(|e| JsValue::from_str(&e.to_string()))?;
        self.finalize_committed_mutation(res);
        Ok(())
    }

    pub fn toggle_select_node(&mut self, node_id: &str, shift: bool) -> Result<(), JsValue> {
        let id: NodeId = serde_json::from_str(&format!("\"{node_id}\""))
            .map_err(|e| JsValue::from_str(&format!("invalid node_id: {e}")))?;
        self.resolve_inspector_preview();
        if shift {
            let mut sel = self.session.selection().to_vec();
            if let Some(pos) = sel.iter().position(|&existing| existing == id) {
                sel.remove(pos);
            } else {
                sel.push(id);
            }
            self.session.set_selection(sel);
        } else {
            self.session.set_selection(vec![id]);
        }
        self.render()
    }

    pub fn cancel_gesture(&mut self) -> Result<bool, JsValue> {
        let was_active =
            !matches!(self.gesture, GestureState::Idle) || self.inspector_preview.is_some();
        self.gesture = GestureState::Idle;
        self.inspector_preview = None;
        if was_active {
            self.render()?;
        }
        Ok(was_active)
    }

    pub fn select_node(&mut self, node_id: Option<String>) -> Result<(), JsValue> {
        self.resolve_inspector_preview();
        match node_id {
            Some(s) => {
                let id: NodeId = serde_json::from_str(&format!("\"{s}\""))
                    .map_err(|e| JsValue::from_str(&format!("invalid node_id: {e}")))?;
                self.session.set_selection(vec![id]);
            }
            None => self.session.set_selection(Vec::new()),
        }
        self.render()
    }

    pub fn apply_transaction_json(&mut self, tx_json: &str) -> Result<String, JsValue> {
        let tx: Transaction = serde_json::from_str(tx_json)
            .map_err(|e| JsValue::from_str(&format!("invalid transaction JSON: {e}")))?;
        self.inspector_preview = None;
        let res = self
            .session
            .apply_transaction(tx)
            .map_err(|e| JsValue::from_str(&e.to_string()))?;
        let summary = res.summary.clone();
        self.finalize_committed_mutation(res);
        serde_json::to_string(&summary).map_err(|e| JsValue::from_str(&e.to_string()))
    }

    pub fn undo(&mut self) -> Result<String, JsValue> {
        self.inspector_preview = None;
        let res = self
            .session
            .undo()
            .map_err(|e| JsValue::from_str(&e.to_string()))?;
        let summary = res.summary.clone();
        self.finalize_committed_mutation(res);
        serde_json::to_string(&summary).map_err(|e| JsValue::from_str(&e.to_string()))
    }

    pub fn redo(&mut self) -> Result<String, JsValue> {
        self.inspector_preview = None;
        let res = self
            .session
            .redo()
            .map_err(|e| JsValue::from_str(&e.to_string()))?;
        let summary = res.summary.clone();
        self.finalize_committed_mutation(res);
        serde_json::to_string(&summary).map_err(|e| JsValue::from_str(&e.to_string()))
    }

    pub fn view_state_json(&self) -> Result<String, JsValue> {
        serde_json::to_string(&self.session.view_state())
            .map_err(|e| JsValue::from_str(&e.to_string()))
    }

    /// Returns all currently unacknowledged recovery records as a JSON array without
    /// discarding them until `ack_journal_revision` is called by the host.
    pub fn unacked_journal_records_json(&self) -> Result<String, JsValue> {
        let slice: Vec<&RecoveryRecord> = self.pending_journal.iter().collect();
        serde_json::to_string(&slice).map_err(|e| JsValue::from_str(&e.to_string()))
    }

    /// Acknowledges journal records up to `up_to_revision` for the
    /// *current* document. Returns `false` (and acknowledges nothing)
    /// when `document_id` does not match the current document, so the
    /// host can fence stale acknowledgements instead of silently
    /// believing durable progress was recorded (M02.9 finding 4).
    pub fn ack_journal_revision(&mut self, document_id: &str, up_to_revision: u64) -> bool {
        if self.session.document().id.to_string() != document_id {
            return false;
        }
        while let Some(front) = self.pending_journal.front() {
            if front.resulting_revision <= up_to_revision {
                self.pending_journal.pop_front();
            } else {
                break;
            }
        }
        true
    }

    pub fn pending_journal_count(&self) -> usize {
        self.pending_journal.len()
    }

    pub fn undo_depth(&self) -> usize {
        self.session.undo_depth()
    }

    pub fn redo_depth(&self) -> usize {
        self.session.redo_depth()
    }

    pub fn take_mutation_outcome_json(&mut self) -> Result<Option<String>, JsValue> {
        // Serialize by reference first; pop only on success so a
        // serialization failure can never silently consume an outcome.
        let Some(front) = self.pending_mutation_outcomes.front() else {
            return Ok(None);
        };
        let json =
            serde_json::to_string(front).map_err(|error| JsValue::from_str(&error.to_string()))?;
        self.pending_mutation_outcomes.pop_front();
        Ok(Some(json))
    }

    pub fn export_document_json(&self) -> Result<String, JsValue> {
        serde_json::to_string(self.session.document())
            .map_err(|e| JsValue::from_str(&e.to_string()))
    }

    pub fn export_snapshot_json(
        &self,
        file_path: Option<String>,
        created_at_unix_ms: Option<u64>,
    ) -> Result<String, JsValue> {
        serde_json::to_string(
            &self
                .session
                .to_recovery_snapshot(file_path, created_at_unix_ms),
        )
        .map_err(|e| JsValue::from_str(&e.to_string()))
    }

    /// Parses a complete `.vekta` archive from raw bytes (browser
    /// import), retaining embedded assets for faithful re-export.
    /// Returns the open payload JSON shape used by the native flow:
    /// `{document_json, created_at_unix_ms, path, file_fingerprint}`.
    pub fn load_archive_bytes(&mut self, bytes: js_sys::Uint8Array) -> Result<String, JsValue> {
        let raw = bytes.to_vec();
        // Fingerprint before consuming the buffer: no full-archive clone
        // (M02.9 P5 copy elimination; the single to_vec copy from JS
        // remains inherent to the typed-array boundary).
        let fingerprint = vekta_core::sha256_hex(&raw);
        let pkg = vekta_core::read_vekta_archive(std::io::Cursor::new(raw))
            .map_err(|e| JsValue::from_str(&e.to_string()))?;
        let vekta_core::VektaPackage {
            manifest,
            document,
            assets,
        } = pkg;
        self.archive_assets = assets
            .into_iter()
            .map(|(digest, data)| {
                let mime = manifest
                    .assets
                    .get(&digest)
                    .map(|entry| entry.mime_type.clone())
                    .unwrap_or_else(|| "application/octet-stream".to_string());
                (digest, (mime, data))
            })
            .collect();
        let payload = serde_json::json!({
            "document_json": serde_json::to_string(&document)
                .map_err(|e| JsValue::from_str(&e.to_string()))?,
            "created_at_unix_ms": manifest.created_at_unix_ms,
            "path": "",
            "file_fingerprint": fingerprint,
        });
        serde_json::to_string(&payload).map_err(|e| JsValue::from_str(&e.to_string()))
    }

    /// Serializes the current document as a complete `.vekta` archive
    /// (browser download export), including any retained assets.
    pub fn export_archive_bytes(
        &mut self,
        created_at_ms: Option<f64>,
    ) -> Result<js_sys::Uint8Array, JsValue> {
        let now = js_sys::Date::now() as u64;
        let created = created_at_ms
            .filter(|v| *v >= 0.0)
            .map(|v| v as u64)
            .unwrap_or(now);
        let pkg = vekta_core::VektaPackage::from_document(
            self.session.document().clone(),
            env!("CARGO_PKG_VERSION"),
            created,
            now,
            self.archive_assets.clone(),
        );
        let mut buf = std::io::Cursor::new(Vec::new());
        vekta_core::write_vekta_archive(&mut buf, &pkg)
            .map_err(|e| JsValue::from_str(&e.to_string()))?;
        Ok(js_sys::Uint8Array::from(&buf.into_inner()[..]))
    }

    pub fn mark_saved(&mut self, saved_revision: u64, title: Option<String>) {
        self.session.mark_saved_at_revision(saved_revision, title);
    }

    pub fn load_document_json(&mut self, doc_json: &str, is_clean: bool) -> Result<(), JsValue> {
        self.replace_session_from_document_json(doc_json, is_clean)
            .map_err(|error| JsValue::from_str(&error))?;
        self.render()
    }

    pub fn load_recovery_json(&mut self, recovery_bundle_json: &str) -> Result<(), JsValue> {
        self.replace_session_from_recovery_json(recovery_bundle_json)
            .map_err(|error| JsValue::from_str(&error))?;
        self.render()
    }

    pub fn new_untitled(&mut self) -> Result<(), JsValue> {
        self.session = EditorSession::new_untitled();
        self.gesture = GestureState::Idle;
        self.inspector_preview = None;
        self.pending_journal.clear();
        self.pending_mutation_outcomes.clear();
        self.last_paste_signature = None;
        self.reset_cameras_for_session();
        self.render()
    }

    pub fn render(&mut self) -> Result<(), JsValue> {
        let (render_doc, overlays) = Self::build_render_inputs(
            &self.session,
            &self.gesture,
            self.inspector_preview.as_deref(),
            self.default_fill,
            &self.viewport,
        );
        let active_page = self.session.active_page();
        let selection = self.session.selection();

        match &mut self.backend {
            RenderBackend::None => Ok(()),
            #[cfg(target_arch = "wasm32")]
            RenderBackend::Gpu(gpu) => {
                if let Some(reason) = gpu
                    .lost_reason
                    .lock()
                    .map(|reason| reason.clone())
                    .unwrap_or_else(|_| Some("device-loss status lock poisoned".to_string()))
                {
                    return Err(JsValue::from_str(&format!(
                        "GPU_RECOVERY_REQUIRED: device lost: {reason}"
                    )));
                }
                let frame = match gpu.surface.get_current_texture() {
                    wgpu::CurrentSurfaceTexture::Success(frame)
                    | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => frame,
                    wgpu::CurrentSurfaceTexture::Lost | wgpu::CurrentSurfaceTexture::Outdated => {
                        gpu.surface.configure(gpu.renderer.device(), &gpu.config);
                        match gpu.surface.get_current_texture() {
                            wgpu::CurrentSurfaceTexture::Success(frame)
                            | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => frame,
                            wgpu::CurrentSurfaceTexture::Lost
                            | wgpu::CurrentSurfaceTexture::Outdated => {
                                return Err(JsValue::from_str(
                                    "GPU_RECOVERY_REQUIRED: surface remained lost after reconfigure",
                                ));
                            }
                            wgpu::CurrentSurfaceTexture::Timeout
                            | wgpu::CurrentSurfaceTexture::Occluded => return Ok(()),
                            wgpu::CurrentSurfaceTexture::Validation => {
                                return Err(JsValue::from_str(
                                    "GPU_RECOVERY_REQUIRED: surface validation failed",
                                ));
                            }
                        }
                    }
                    wgpu::CurrentSurfaceTexture::Timeout
                    | wgpu::CurrentSurfaceTexture::Occluded => {
                        return Ok(());
                    }
                    wgpu::CurrentSurfaceTexture::Validation => {
                        return Err(JsValue::from_str("surface validation error"));
                    }
                };
                let view = frame
                    .texture
                    .create_view(&wgpu::TextureViewDescriptor::default());
                gpu.renderer
                    .render_to_surface_view_with_overlays(
                        render_doc.as_ref(),
                        active_page,
                        selection,
                        &overlays,
                        &self.viewport,
                        &view,
                        gpu.config.format,
                    )
                    .map_err(|e| {
                        JsValue::from_str(&format!(
                            "GPU_RECOVERY_REQUIRED: vello_gpu render error: {e}"
                        ))
                    })?;
                gpu.renderer.queue().present(frame);
                Ok(())
            }
            RenderBackend::Cpu(ctx) => {
                let (w, h, rgba) = self.cpu_renderer.render_rgba_with_overlays(
                    render_doc.as_ref(),
                    active_page,
                    selection,
                    &overlays,
                    &self.viewport,
                );
                let img = ImageData::new_with_u8_clamped_array_and_sh(Clamped(&rgba), w, h)
                    .map_err(|e| JsValue::from_str(&format!("ImageData failed: {e:?}")))?;
                ctx.put_image_data(&img, 0.0, 0.0)
                    .map_err(|e| JsValue::from_str(&format!("putImageData failed: {e:?}")))?;
                Ok(())
            }
        }
    }
}

enum HitControl {
    ResizeSingle {
        node_id: NodeId,
        handle_frac: (f64, f64),
        pose0: NodePose,
        parent_world: Affine,
        proportional_only: bool,
        cursor: &'static str,
    },
    ResizeMulti {
        roots: Vec<NodeId>,
        handle_frac: (f64, f64),
        start_aabb: Rect,
        proportional_only: bool,
        cursor: &'static str,
    },
    Rotate {
        roots: Vec<NodeId>,
        pivot_doc: Point,
        single_base_rot: Option<f64>,
    },
}

impl VektaWasmEngine {
    fn finalize_committed_mutation(&mut self, mutation: CommittedMutation) {
        self.finalize_committed_mutation_with(mutation, |engine| {
            engine
                .render()
                .map_err(|error| error.as_string().unwrap_or_else(|| format!("{error:?}")))
        });
    }

    fn finalize_committed_mutation_with(
        &mut self,
        mutation: CommittedMutation,
        render: impl FnOnce(&mut Self) -> Result<(), String>,
    ) {
        let CommittedMutation {
            summary,
            recovery_record,
            view,
        } = mutation;
        // No-op commits (resulting == base) carry a placeholder record that
        // must never enter the journal pipeline (1.5e).
        if recovery_record.resulting_revision != recovery_record.base_revision {
            self.pending_journal.push_back(recovery_record.clone());
        }
        // Bounded queues (S17/3.2): the journal queue is acked promptly by
        // the native host; overflowing it with warnings beats unbounded
        // growth. The outcome queue dropping its oldest entry loses only
        // a diagnostic (its journal record stays queued above).
        let mut queue_warning: Option<String> = None;
        if self.pending_journal.len() > MAX_PENDING_JOURNAL_RECORDS {
            self.pending_journal.pop_front();
            queue_warning = Some(
                "recovery journal queue full; oldest unacked record discarded \
                 (native ack/flush is failing or browser mode has no durable sink)"
                    .to_string(),
            );
        }
        if self.pending_mutation_outcomes.len() >= MAX_PENDING_MUTATION_OUTCOMES {
            self.pending_mutation_outcomes.pop_front();
        }
        self.sync_page_camera();
        let render_error = match (render(self).err(), queue_warning) {
            (Some(render_err), Some(warning)) => Some(format!("{render_err}; {warning}")),
            (Some(render_err), None) => Some(render_err),
            (None, warning) => warning,
        };
        self.pending_mutation_outcomes.push_back(MutationOutcome {
            summary,
            view,
            recovery_record,
            render_error,
        });
    }

    fn replace_session_from_document_json(
        &mut self,
        doc_json: &str,
        is_clean: bool,
    ) -> Result<(), String> {
        if doc_json.len() > MAX_SCENE_BYTES as usize {
            return Err(format!(
                "document JSON exceeds the maximum size of {MAX_SCENE_BYTES} bytes"
            ));
        }
        let doc: Document = serde_json::from_str(doc_json)
            .map_err(|error| format!("invalid document JSON: {error}"))?;
        doc.validate().map_err(|error| error.to_string())?;
        self.session = EditorSession::from_document(doc, is_clean);
        self.gesture = GestureState::Idle;
        self.inspector_preview = None;
        self.pending_journal.clear();
        self.pending_mutation_outcomes.clear();
        self.last_paste_signature = None;
        self.reset_cameras_for_session();
        Ok(())
    }

    fn replace_session_from_recovery_json(
        &mut self,
        recovery_bundle_json: &str,
    ) -> Result<(), String> {
        if recovery_bundle_json.len() > MAX_RECOVERY_BUNDLE_BYTES {
            return Err(format!(
                "recovery bundle exceeds the maximum size of {MAX_RECOVERY_BUNDLE_BYTES} bytes"
            ));
        }
        let bundle: RecoveryBundleInput = serde_json::from_str(recovery_bundle_json)
            .map_err(|error| format!("invalid recovery bundle: {error}"))?;
        let records =
            parse_recovery_journal(&bundle.journal_text).map_err(|error| error.to_string())?;
        let session = EditorSession::from_recovery(bundle.snapshot, &records)
            .map_err(|error| error.to_string())?;
        self.session = session;
        self.gesture = GestureState::Idle;
        self.inspector_preview = None;
        self.pending_journal.clear();
        self.pending_mutation_outcomes.clear();
        self.last_paste_signature = None;
        self.reset_cameras_for_session();
        Ok(())
    }

    /// Returns the saved camera state for `page_id` if present.
    pub fn saved_page_camera(&self, page_id: NodeId) -> Option<CameraState> {
        if page_id == self.camera_page_id {
            Some(self.viewport.camera())
        } else {
            self.page_cameras.get(&page_id).copied()
        }
    }

    /// Switches session + camera tracking to `target_page` without mutating `Document`, revision, or undo history.
    pub fn switch_camera_page(&mut self, target_page: NodeId) -> bool {
        let prev_page = self.camera_page_id;
        if self.session.switch_page(target_page).is_err() {
            return false;
        }
        if prev_page != target_page && self.session.document().nodes.contains_key(&prev_page) {
            self.page_cameras.insert(prev_page, self.viewport.camera());
        }
        self.camera_page_id = target_page;
        if let Some(&saved) = self.page_cameras.get(&target_page) {
            self.viewport.set_camera(saved);
        } else if let Ok(page) = self.session.active_page_node() {
            let (css_w, css_h) = self.viewport.css_size();
            self.viewport
                .fit_page(page.width, page.height, css_w, css_h);
            self.page_cameras
                .insert(target_page, self.viewport.camera());
        }
        true
    }

    fn save_active_camera(&mut self) {
        self.page_cameras
            .insert(self.camera_page_id, self.viewport.camera());
    }

    fn sync_page_camera(&mut self) {
        let current = self.session.active_page();
        if current == self.camera_page_id {
            return;
        }
        if self
            .session
            .document()
            .nodes
            .contains_key(&self.camera_page_id)
        {
            self.page_cameras
                .insert(self.camera_page_id, self.viewport.camera());
        } else {
            self.page_cameras.remove(&self.camera_page_id);
        }
        self.camera_page_id = current;
        if let Some(&saved) = self.page_cameras.get(&current) {
            self.viewport.set_camera(saved);
        } else if let Ok(page) = self.session.active_page_node() {
            let (css_w, css_h) = self.viewport.css_size();
            self.viewport
                .fit_page(page.width, page.height, css_w, css_h);
            self.page_cameras.insert(current, self.viewport.camera());
        }
    }

    fn reset_cameras_for_session(&mut self) {
        self.page_cameras.clear();
        let active = self.session.active_page();
        self.camera_page_id = active;
        if let Ok(page) = self.session.active_page_node() {
            let (css_w, css_h) = self.viewport.css_size();
            self.viewport
                .fit_page(page.width, page.height, css_w, css_h);
        }
        self.page_cameras
            .insert(self.camera_page_id, self.viewport.camera());
    }

    fn selection_bounds_on_active_page(&self) -> Option<Rect> {
        let active_page = self.session.active_page();
        let doc = self.session.document();
        let mut union: Option<Rect> = None;
        for &id in self.session.selection() {
            if doc.parent_page_of(id) == Some(active_page)
                && let Some(node) = doc.nodes.get(&id)
                && !matches!(node, Node::Page(_))
                && let Ok(world) = doc.world_transform(id)
            {
                let (w, h) = node.size();
                let aabb = transformed_aabb(world, w, h);
                union = Some(match union {
                    Some(acc) => acc.union(aabb),
                    None => aabb,
                });
            }
        }
        union
    }

    fn roots_world_aabb(&self, roots: &[NodeId]) -> Option<Rect> {
        let doc = self.session.document();
        let mut union: Option<Rect> = None;
        for &id in roots {
            let node = doc.nodes.get(&id)?;
            let world = doc.world_transform(id).ok()?;
            let (w, h) = node.size();
            let aabb = transformed_aabb(world, w, h);
            union = Some(match union {
                Some(acc) => acc.union(aabb),
                None => aabb,
            });
        }
        union
    }

    fn hit_test_guide(&self, doc_pt: Point) -> Option<(NodeId, GuideAxis, f64)> {
        if !self.session.guides_visible() {
            return None;
        }
        let page = self.session.active_page_node().ok()?;
        let tol = 5.0 / self.viewport.zoom.max(1e-6);
        for g in &page.guides {
            let dist = match g.axis {
                GuideAxis::Vertical => (doc_pt.x - g.position).abs(),
                GuideAxis::Horizontal => (doc_pt.y - g.position).abs(),
            };
            if dist <= tol {
                return Some((g.id, g.axis, g.position));
            }
        }
        None
    }

    fn hit_test_selection_controls(&self, doc_pt: Point) -> Option<HitControl> {
        let doc = self.session.document();
        let active_page = self.session.active_page();
        let roots: Vec<NodeId> = movable_selected_roots(doc, active_page, self.session.selection())
            .into_iter()
            .filter(|&id| doc.is_effectively_visible(id))
            .collect();
        if roots.is_empty() {
            return None;
        }

        let proportional_only = doc.selection_requires_proportional_resize(&roots);
        let zoom = self.viewport.zoom.max(1e-6);
        let handle_tol_css = 6.5;

        let handle_fracs: &[(f64, f64)] = if proportional_only {
            &[(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)]
        } else {
            &[
                (0.0, 0.0),
                (0.5, 0.0),
                (1.0, 0.0),
                (1.0, 0.5),
                (1.0, 1.0),
                (0.5, 1.0),
                (0.0, 1.0),
                (0.0, 0.5),
            ]
        };

        if roots.len() == 1 {
            let id = roots[0];
            let pose0 = doc.node_pose(id)?;
            let world = doc.world_transform(id).ok()?;
            let parent_world = doc.parent_world_transform(id).ok()?;
            let [a, b, _, _, _, _] = world.as_coeffs();
            let world_rot = b.atan2(a).to_degrees();

            for &frac in handle_fracs {
                let pt_doc = world * Point::new(frac.0 * pose0.width, frac.1 * pose0.height);
                if (pt_doc - doc_pt).hypot() * zoom <= handle_tol_css {
                    return Some(HitControl::ResizeSingle {
                        node_id: id,
                        handle_frac: frac,
                        pose0,
                        parent_world,
                        proportional_only,
                        cursor: resize_cursor_for_handle(frac, world_rot),
                    });
                }
            }

            let local_pt = world.inverse() * doc_pt;
            let outside_box = local_pt.x < 0.0
                || local_pt.x > pose0.width
                || local_pt.y < 0.0
                || local_pt.y > pose0.height;
            if outside_box {
                for &(fx, fy) in &[(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)] {
                    let pt_doc = world * Point::new(fx * pose0.width, fy * pose0.height);
                    let dist_css = (pt_doc - doc_pt).hypot() * zoom;
                    if dist_css > handle_tol_css && dist_css <= 18.0 {
                        let pivot_doc = world * Point::new(pose0.width * 0.5, pose0.height * 0.5);
                        return Some(HitControl::Rotate {
                            roots: vec![id],
                            pivot_doc,
                            single_base_rot: Some(pose0.rotation_deg),
                        });
                    }
                }
            }
            None
        } else {
            let start_aabb = self.roots_world_aabb(&roots)?;
            for &frac in handle_fracs {
                let pt_doc = Point::new(
                    start_aabb.x0 + frac.0 * start_aabb.width(),
                    start_aabb.y0 + frac.1 * start_aabb.height(),
                );
                if (pt_doc - doc_pt).hypot() * zoom <= handle_tol_css {
                    return Some(HitControl::ResizeMulti {
                        roots,
                        handle_frac: frac,
                        start_aabb,
                        proportional_only,
                        cursor: resize_cursor_for_handle(frac, 0.0),
                    });
                }
            }
            if !start_aabb.contains(doc_pt) {
                for &(fx, fy) in &[(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)] {
                    let pt_doc = Point::new(
                        start_aabb.x0 + fx * start_aabb.width(),
                        start_aabb.y0 + fy * start_aabb.height(),
                    );
                    let dist_css = (pt_doc - doc_pt).hypot() * zoom;
                    if dist_css > handle_tol_css && dist_css <= 18.0 {
                        return Some(HitControl::Rotate {
                            roots,
                            pivot_doc: start_aabb.center(),
                            single_base_rot: None,
                        });
                    }
                }
            }
            None
        }
    }

    fn build_render_inputs<'a>(
        session: &'a EditorSession,
        gesture: &GestureState,
        inspector_preview: Option<&[EditorCommand]>,
        default_fill: RgbaColor,
        viewport: &Viewport,
    ) -> (std::borrow::Cow<'a, Document>, RenderOverlays) {
        let doc = session.document();
        let active_page = session.active_page();
        let roots = movable_selected_roots(doc, active_page, session.selection());
        let proportional_handles_only = doc.selection_requires_proportional_resize(&roots);
        let scope = session.editing_scope();
        let editing_scope = if scope != active_page {
            Some(scope)
        } else {
            None
        };

        let mut overlays = RenderOverlays {
            guides_visible: session.guides_visible(),
            editing_scope,
            proportional_handles_only,
            ..Default::default()
        };

        match gesture {
            GestureState::Idle | GestureState::Panning { .. } => {
                if let Some(commands) = inspector_preview
                    && !commands.is_empty()
                {
                    let mut preview_doc = doc.clone();
                    apply_preview_commands(&mut preview_doc, commands);
                    (std::borrow::Cow::Owned(preview_doc), overlays)
                } else {
                    (std::borrow::Cow::Borrowed(doc), overlays)
                }
            }
            GestureState::CreatingShape {
                start_doc,
                current_doc,
                is_frame,
            } => {
                let x = start_doc.x.min(current_doc.x);
                let y = start_doc.y.min(current_doc.y);
                let width = (current_doc.x - start_doc.x).abs().max(1.0);
                let height = (current_doc.y - start_doc.y).abs().max(1.0);
                overlays.preview = Some(RectPreview {
                    x,
                    y,
                    width,
                    height,
                    fill: if *is_frame {
                        RgbaColor::WHITE
                    } else {
                        default_fill
                    },
                });
                (std::borrow::Cow::Borrowed(doc), overlays)
            }
            GestureState::Marquee {
                start_doc,
                current_doc,
                ..
            } => {
                overlays.marquee = Some(Rect::from_points(*start_doc, *current_doc));
                (std::borrow::Cow::Borrowed(doc), overlays)
            }
            GestureState::DraggingNodes {
                start_doc,
                current_doc,
                has_dragged,
                ctrl_bypass,
                start_aabb,
                original_positions,
                snap_lines,
                ..
            } => {
                if !*has_dragged {
                    return (std::borrow::Cow::Borrowed(doc), overlays);
                }
                let roots: Vec<NodeId> =
                    original_positions.iter().map(|&(id, _, _, _)| id).collect();
                let raw_dx = current_doc.x - start_doc.x;
                let raw_dy = current_doc.y - start_doc.y;
                let snap = snap_drag_delta(
                    doc,
                    active_page,
                    &roots,
                    *start_aabb,
                    raw_dx,
                    raw_dy,
                    viewport.zoom,
                    session.guides_visible(),
                    *ctrl_bypass,
                );
                let mut preview_doc = doc.clone();
                for &(node_id, ox, oy, parent_world) in original_positions {
                    if let Some(delta) = world_delta_to_local(parent_world, snap.dx, snap.dy) {
                        set_node_local_origin(
                            &mut preview_doc,
                            node_id,
                            ox + delta.x,
                            oy + delta.y,
                        );
                    }
                }
                overlays.snap_lines = snap_lines.clone();
                (std::borrow::Cow::Owned(preview_doc), overlays)
            }
            GestureState::ResizingSingle { last_commands, .. }
            | GestureState::ResizingMulti { last_commands, .. }
            | GestureState::RotatingSelection { last_commands, .. } => {
                if last_commands.is_empty() {
                    return (std::borrow::Cow::Borrowed(doc), overlays);
                }
                let mut preview_doc = doc.clone();
                apply_preview_commands(&mut preview_doc, last_commands);
                (std::borrow::Cow::Owned(preview_doc), overlays)
            }
            GestureState::CreatingGuide {
                axis,
                position,
                over_canvas,
            } => {
                if *over_canvas {
                    overlays.guide_preview = Some((*axis, *position));
                }
                (std::borrow::Cow::Borrowed(doc), overlays)
            }
            GestureState::DraggingGuide {
                guide_id,
                axis,
                current_position,
                delete_on_release,
                ..
            } => {
                overlays.active_guide_id = Some(*guide_id);
                if !*delete_on_release {
                    overlays.guide_preview = Some((*axis, *current_position));
                }
                (std::borrow::Cow::Borrowed(doc), overlays)
            }
        }
    }
}

fn resize_angle_for_handle(frac: (f64, f64), world_rot_deg: f64) -> f64 {
    let base_angle = match frac {
        (fx, fy) if (fx - 0.5).abs() > 0.25 || (fy - 0.5).abs() > 0.25 => {
            (fy - 0.5).atan2(fx - 0.5).to_degrees()
        }
        _ => return 0.0,
    };
    (base_angle + world_rot_deg).rem_euclid(180.0)
}

fn resize_cursor_for_handle(frac: (f64, f64), world_rot_deg: f64) -> &'static str {
    let total = resize_angle_for_handle(frac, world_rot_deg);
    let sector = ((total + 22.5) / 45.0).floor() as i32 % 4;
    match sector {
        0 => "ew-resize",
        1 => "nwse-resize",
        2 => "ns-resize",
        _ => "nesw-resize",
    }
}

fn node_local_origin(doc: &Document, node_id: NodeId) -> Option<(f64, f64)> {
    match doc.nodes.get(&node_id)? {
        Node::Rect(r) => Some((r.x, r.y)),
        Node::Frame(f) => Some((f.x, f.y)),
        Node::Group(g) => Some((g.x, g.y)),
        Node::Page(_) => None,
    }
}

fn set_node_local_origin(doc: &mut Document, node_id: NodeId, x: f64, y: f64) {
    match doc.nodes.get_mut(&node_id) {
        Some(Node::Rect(r)) => {
            r.x = x;
            r.y = y;
        }
        Some(Node::Frame(f)) => {
            f.x = x;
            f.y = y;
        }
        Some(Node::Group(g)) => {
            g.x = x;
            g.y = y;
        }
        _ => {}
    }
}

#[cfg(test)]
mod validation_tests {
    use super::*;

    #[test]
    fn ack_journal_revision_reports_document_mismatch_without_acknowledging() {
        let mut engine = VektaWasmEngine::new();
        let page_id = engine.session.active_page();
        let mutation = engine
            .session
            .apply_transaction(Transaction::new(
                engine.session.revision(),
                "Create Rectangle",
                vec![EditorCommand::CreateRectangle {
                    id: NodeId::new(),
                    page_id,
                    name: None,
                    x: 10.0,
                    y: 10.0,
                    width: 40.0,
                    height: 40.0,
                    fill: RgbaColor::DEFAULT_RECT_FILL,
                }],
            ))
            .unwrap();
        engine.finalize_committed_mutation_with(mutation, |_| Ok(()));
        assert_eq!(engine.pending_journal_count(), 1);

        let doc_id = engine.session.document().id.to_string();
        // Mismatched document (stale session): rejected, nothing acked.
        assert!(!engine.ack_journal_revision("not-the-current-document", 1));
        assert_eq!(engine.pending_journal_count(), 1);
        // Matching document: acknowledged.
        assert!(engine.ack_journal_revision(&doc_id, 1));
        assert_eq!(engine.pending_journal_count(), 0);
    }

    #[test]
    fn committed_mutation_survives_render_failure_and_retry_does_not_repeat_edit() {
        let mut engine = VektaWasmEngine::new();
        let page_id = engine.session.active_page();
        let mutation = engine
            .session
            .apply_transaction(Transaction::new(
                engine.session.revision(),
                "Create Rectangle",
                vec![EditorCommand::CreateRectangle {
                    id: NodeId::new(),
                    page_id,
                    name: None,
                    x: 10.0,
                    y: 10.0,
                    width: 40.0,
                    height: 40.0,
                    fill: RgbaColor::DEFAULT_RECT_FILL,
                }],
            ))
            .unwrap();

        engine.finalize_committed_mutation_with(mutation, |_| {
            Err("injected render failure".to_string())
        });
        assert_eq!(engine.session.revision(), 1);
        assert_eq!(engine.session.undo_depth(), 1);
        assert_eq!(engine.pending_journal_count(), 1);

        engine.render().unwrap();
        assert_eq!(engine.session.revision(), 1);
        assert_eq!(engine.session.undo_depth(), 1);
        assert_eq!(engine.pending_journal_count(), 1);

        let outcome: serde_json::Value =
            serde_json::from_str(&engine.take_mutation_outcome_json().unwrap().unwrap()).unwrap();
        assert_eq!(outcome["view"]["revision"], 1);
        assert_eq!(outcome["recovery_record"]["resulting_revision"], 1);
        assert_eq!(outcome["render_error"], "injected render failure");

        engine.undo().unwrap();
        assert_eq!(engine.session.revision(), 2);
        assert_eq!(engine.session.undo_depth(), 0);
        assert_eq!(engine.pending_journal_count(), 2);
    }

    #[test]
    fn consecutive_undrained_outcomes_are_queued_in_order() {
        let mut engine = VektaWasmEngine::new();
        let page_id = engine.session.active_page();
        let rect_id = NodeId::new();
        for (label, commands) in [
            (
                "create",
                vec![EditorCommand::CreateRectangle {
                    id: rect_id,
                    page_id,
                    name: None,
                    x: 10.0,
                    y: 10.0,
                    width: 40.0,
                    height: 40.0,
                    fill: RgbaColor::DEFAULT_RECT_FILL,
                }],
            ),
            (
                "rename",
                vec![EditorCommand::RenameNode {
                    node_id: rect_id,
                    name: "second".to_string(),
                }],
            ),
        ] {
            let mutation = engine
                .session
                .apply_transaction(Transaction::new(engine.session.revision(), label, commands))
                .unwrap();
            engine.finalize_committed_mutation_with(mutation, |_| Ok(()));
        }
        assert_eq!(engine.pending_journal_count(), 2);

        let first: serde_json::Value =
            serde_json::from_str(&engine.take_mutation_outcome_json().unwrap().unwrap()).unwrap();
        assert_eq!(first["view"]["revision"], 1);
        let second: serde_json::Value =
            serde_json::from_str(&engine.take_mutation_outcome_json().unwrap().unwrap()).unwrap();
        assert_eq!(second["view"]["revision"], 2);
        assert!(engine.take_mutation_outcome_json().unwrap().is_none());
        // Journal records survive outcome draining until acked.
        assert_eq!(engine.pending_journal_count(), 2);
    }

    #[test]
    fn journal_queue_overflow_is_bounded_and_warns() {
        let mut engine = VektaWasmEngine::new();
        let page_id = engine.session.active_page();
        let rect_id = NodeId::new();
        let base = engine
            .session
            .apply_transaction(Transaction::new(
                engine.session.revision(),
                "create",
                vec![EditorCommand::CreateRectangle {
                    id: rect_id,
                    page_id,
                    name: None,
                    x: 10.0,
                    y: 10.0,
                    width: 40.0,
                    height: 40.0,
                    fill: RgbaColor::DEFAULT_RECT_FILL,
                }],
            ))
            .unwrap();

        for i in 0..(MAX_PENDING_JOURNAL_RECORDS + 8) {
            let mut mutation = base.clone();
            mutation.recovery_record.resulting_revision = 100 + i as u64;
            mutation.summary.resulting_revision = 100 + i as u64;
            engine.finalize_committed_mutation_with(mutation, |_| Ok(()));
        }
        assert_eq!(engine.pending_journal_count(), MAX_PENDING_JOURNAL_RECORDS);
        assert_eq!(
            engine.pending_mutation_outcomes.len(),
            MAX_PENDING_MUTATION_OUTCOMES
        );

        let mut last_error = None;
        while let Some(json) = engine.take_mutation_outcome_json().unwrap() {
            let outcome: serde_json::Value = serde_json::from_str(&json).unwrap();
            if let Some(render_error) = outcome["render_error"].as_str() {
                assert!(render_error.contains("queue full"), "got {render_error}");
                last_error = Some(render_error.to_string());
            }
        }
        assert!(last_error.is_some(), "overflow must be visibly warned");
    }

    #[test]
    fn noop_mutation_enqueues_no_journal_record() {
        let mut engine = VektaWasmEngine::new();
        let page_id = engine.session.active_page();
        let rect_id = NodeId::new();
        let mutation = engine
            .session
            .apply_transaction(Transaction::new(
                engine.session.revision(),
                "create",
                vec![EditorCommand::CreateRectangle {
                    id: rect_id,
                    page_id,
                    name: Some("before".to_string()),
                    x: 10.0,
                    y: 10.0,
                    width: 40.0,
                    height: 40.0,
                    fill: RgbaColor::DEFAULT_RECT_FILL,
                }],
            ))
            .unwrap();
        engine.finalize_committed_mutation_with(mutation, |_| Ok(()));
        assert_eq!(engine.pending_journal_count(), 1);
        let _ = engine.take_mutation_outcome_json().unwrap();

        // Same-name rename is a no-op: no revision, no journal record.
        let noop = engine
            .session
            .apply_transaction(Transaction::new(
                engine.session.revision(),
                "rename-same",
                vec![EditorCommand::RenameNode {
                    node_id: rect_id,
                    name: "before".to_string(),
                }],
            ))
            .unwrap();
        assert_eq!(noop.summary.resulting_revision, noop.summary.base_revision);
        engine.finalize_committed_mutation_with(noop, |_| Ok(()));
        assert_eq!(engine.pending_journal_count(), 1, "no-op must not enqueue");
        let outcome: serde_json::Value =
            serde_json::from_str(&engine.take_mutation_outcome_json().unwrap().unwrap()).unwrap();
        assert_eq!(outcome["view"]["revision"], 1);
    }

    #[test]
    fn invalid_document_load_preserves_the_active_document() {
        let mut engine = VektaWasmEngine::new();
        let original = Document::new_default("Active");
        let original_json = serde_json::to_string(&original).unwrap();
        engine
            .replace_session_from_document_json(&original_json, true)
            .unwrap();

        let active_document = serde_json::to_string(engine.session.document()).unwrap();
        let mut invalid = original;
        let page_id = invalid.pages[0];
        let Some(Node::Page(page)) = invalid.nodes.get_mut(&page_id) else {
            unreachable!();
        };
        page.children.push(NodeId::new());

        assert!(
            engine
                .replace_session_from_document_json(
                    &serde_json::to_string(&invalid).unwrap(),
                    true,
                )
                .is_err()
        );
        assert_eq!(
            serde_json::to_string(engine.session.document()).unwrap(),
            active_document
        );
    }

    #[test]
    fn invalid_recovery_history_preserves_the_active_document() {
        let mut engine = VektaWasmEngine::new();
        let original = Document::new_default("Active");
        engine
            .replace_session_from_document_json(&serde_json::to_string(&original).unwrap(), true)
            .unwrap();
        let active_document = serde_json::to_string(engine.session.document()).unwrap();

        let mut session = EditorSession::new_untitled();
        let page_id = session.active_page();
        session
            .apply_transaction(Transaction::new(
                session.revision(),
                "Create Rectangle",
                vec![EditorCommand::CreateRectangle {
                    id: NodeId::new(),
                    page_id,
                    name: None,
                    x: 10.0,
                    y: 10.0,
                    width: 40.0,
                    height: 40.0,
                    fill: RgbaColor::DEFAULT_RECT_FILL,
                }],
            ))
            .unwrap();
        let mut snapshot_json =
            serde_json::to_value(session.to_recovery_snapshot(None, None)).unwrap();
        snapshot_json["undo_stack"][0]["inverse"] = serde_json::json!([]);
        let bundle = serde_json::json!({
            "snapshot": snapshot_json,
            "journal_text": ""
        })
        .to_string();

        assert!(engine.replace_session_from_recovery_json(&bundle).is_err());
        assert_eq!(
            serde_json::to_string(engine.session.document()).unwrap(),
            active_document
        );
    }
}
