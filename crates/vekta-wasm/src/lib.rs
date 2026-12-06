use std::collections::VecDeque;

use kurbo::Point;
use serde::{Deserialize, Serialize};
use vekta_core::{
    Document, EditorCommand, EditorSession, Node, NodeId, RecoveryRecord, RecoverySnapshot,
    RgbaColor, Transaction, parse_recovery_journal,
};
#[cfg(target_arch = "wasm32")]
use vekta_render::GpuRenderer;
use vekta_render::{CpuRenderer, RectPreview, Viewport};
#[cfg(target_arch = "wasm32")]
use vello::wgpu;
use wasm_bindgen::Clamped;
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement, ImageData};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActiveTool {
    Select,
    Rectangle,
}

#[derive(Debug, Clone)]
enum GestureState {
    Idle,
    CreatingRect {
        start_doc: Point,
        current_doc: Point,
    },
    DraggingNodes {
        node_ids: Vec<NodeId>,
        start_doc: Point,
        last_doc: Point,
        original_positions: Vec<(NodeId, f64, f64)>,
    },
}

#[cfg(target_arch = "wasm32")]
#[derive(Debug)]
struct GpuSurfaceState {
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    renderer: GpuRenderer,
}

/// Opaque initialized WebGPU surface + Vello GPU renderer produced asynchronously without
/// holding a mutable borrow on `VektaWasmEngine` across `.await` points.
#[wasm_bindgen]
#[derive(Debug)]
pub struct PreparedGpuSurface {
    #[cfg(target_arch = "wasm32")]
    state: GpuSurfaceState,
    #[cfg(target_arch = "wasm32")]
    width: u32,
    #[cfg(target_arch = "wasm32")]
    height: u32,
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
            .or_else(|| caps.formats.first().copied())
            .ok_or_else(|| JsValue::from_str("WebGPU surface reported no formats"))?;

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

        let renderer = GpuRenderer::new(device, queue)
            .map_err(|e| JsValue::from_str(&format!("Vello GPU init failed: {e}")))?;

        Ok(PreparedGpuSurface {
            state: GpuSurfaceState {
                surface,
                config,
                renderer,
            },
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
    active_tool: &'static str,
}

#[derive(Deserialize)]
struct RecoveryBundleInput {
    snapshot: RecoverySnapshot,
    journal_text: String,
}

/// Interactive Rust/WASM editor engine embedded in the Tauri webview.
/// All pointer hover, drag, hit-testing, and rendering happen directly here without desktop IPC.
#[wasm_bindgen]
pub struct VektaWasmEngine {
    session: EditorSession,
    viewport: Viewport,
    tool: ActiveTool,
    default_fill: RgbaColor,
    gesture: GestureState,
    backend: RenderBackend,
    cpu_renderer: CpuRenderer,
    pending_journal: VecDeque<RecoveryRecord>,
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
            .finish()
    }
}

#[wasm_bindgen]
impl VektaWasmEngine {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        Self {
            session: EditorSession::new_untitled(),
            viewport: Viewport::default(),
            tool: ActiveTool::Select,
            default_fill: RgbaColor::DEFAULT_RECT_FILL,
            gesture: GestureState::Idle,
            backend: RenderBackend::None,
            cpu_renderer: CpuRenderer::new(1, 1),
            pending_journal: VecDeque::new(),
        }
    }

    /// Synchronously attaches a prepared `vello_gpu` surface to this engine.
    pub fn attach_prepared_gpu(&mut self, prepared: PreparedGpuSurface) -> Result<(), JsValue> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = prepared;
            Err(JsValue::from_str(
                "WebGPU canvas is only supported in wasm32",
            ))
        }

        #[cfg(target_arch = "wasm32")]
        {
            self.viewport.width_px = prepared.width;
            self.viewport.height_px = prepared.height;
            self.backend = RenderBackend::Gpu(Box::new(prepared.state));
            self.render()?;
            Ok(())
        }
    }

    /// Attaches the `vello_cpu` Canvas2D fallback renderer to the provided canvas.
    pub fn attach_cpu_canvas(&mut self, canvas: HtmlCanvasElement) -> Result<(), JsValue> {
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
        self.backend = RenderBackend::None;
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
    pub fn fit_page(&mut self, css_width: f64, css_height: f64) -> Result<(), JsValue> {
        if let Ok(page) = self.session.document().active_page_node() {
            self.viewport
                .fit_page(page.width, page.height, css_width, css_height);
        }
        self.render()
    }

    pub fn set_tool(&mut self, tool: &str) {
        self.tool = match tool {
            "rectangle" => ActiveTool::Rectangle,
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
        if button != 0 {
            return serde_json::to_string(&PointerDownResult {
                selection_changed: false,
                cursor: "default",
            })
            .map_err(|e| JsValue::from_str(&e.to_string()));
        }

        let doc_pt = self.viewport.screen_css_to_doc(css_x, css_y);
        let mut selection_changed = false;
        let cursor;

        match self.tool {
            ActiveTool::Rectangle => {
                self.gesture = GestureState::CreatingRect {
                    start_doc: doc_pt,
                    current_doc: doc_pt,
                };
                cursor = "crosshair";
            }
            ActiveTool::Select => {
                if let Some(hit_id) = self
                    .session
                    .document()
                    .hit_test_active_page(doc_pt.x, doc_pt.y)
                {
                    if self.session.selection() != [hit_id] {
                        self.session.set_selection(vec![hit_id]);
                        selection_changed = true;
                    }
                    let mut orig = Vec::new();
                    if let Some(Node::Rect(r)) = self.session.document().nodes.get(&hit_id) {
                        orig.push((hit_id, r.x, r.y));
                    }
                    self.gesture = GestureState::DraggingNodes {
                        node_ids: vec![hit_id],
                        start_doc: doc_pt,
                        last_doc: doc_pt,
                        original_positions: orig,
                    };
                    cursor = "move";
                } else {
                    if !self.session.selection().is_empty() {
                        self.session.set_selection(Vec::new());
                        selection_changed = true;
                    }
                    self.gesture = GestureState::Idle;
                    cursor = "default";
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
        let doc_pt = self.viewport.screen_css_to_doc(css_x, css_y);
        match &mut self.gesture {
            GestureState::Idle => Ok(false),
            GestureState::CreatingRect { current_doc, .. } => {
                *current_doc = doc_pt;
                self.render()?;
                Ok(true)
            }
            GestureState::DraggingNodes { last_doc, .. } => {
                *last_doc = doc_pt;
                self.render()?;
                Ok(true)
            }
        }
    }

    pub fn pointer_up(&mut self, css_x: f64, css_y: f64) -> Result<String, JsValue> {
        let doc_pt = self.viewport.screen_css_to_doc(css_x, css_y);
        let gesture = std::mem::replace(&mut self.gesture, GestureState::Idle);
        let mut committed = false;
        let mut view_changed = false;

        match gesture {
            GestureState::Idle => {}
            GestureState::CreatingRect { start_doc, .. } => {
                let raw_w = (doc_pt.x - start_doc.x).abs();
                let raw_h = (doc_pt.y - start_doc.y).abs();
                let (x, y, width, height) = if raw_w < 4.0 && raw_h < 4.0 {
                    // Single click places a crisp 160x100 default rectangle centered at pointer
                    (start_doc.x - 80.0, start_doc.y - 50.0, 160.0, 100.0)
                } else {
                    (
                        start_doc.x.min(doc_pt.x),
                        start_doc.y.min(doc_pt.y),
                        raw_w.max(1.0),
                        raw_h.max(1.0),
                    )
                };

                let page_id = self.session.document().active_page;
                let tx = Transaction::new(
                    self.session.revision(),
                    "Create Rectangle",
                    vec![EditorCommand::CreateRectangle {
                        id: NodeId::new(),
                        page_id,
                        name: None,
                        x,
                        y,
                        width,
                        height,
                        fill: self.default_fill,
                    }],
                );
                let res = self
                    .session
                    .apply_transaction(tx)
                    .map_err(|e| JsValue::from_str(&e.to_string()))?;
                self.pending_journal.push_back(res.recovery_record);
                // Switch back to Select after creating a shape (standard vector tool behavior)
                self.tool = ActiveTool::Select;
                committed = true;
                view_changed = true;
            }
            GestureState::DraggingNodes {
                node_ids,
                start_doc,
                ..
            } => {
                let dx = doc_pt.x - start_doc.x;
                let dy = doc_pt.y - start_doc.y;
                if dx.abs() > 0.25 || dy.abs() > 0.25 {
                    let tx = Transaction::new(
                        self.session.revision(),
                        "Move Rectangle",
                        vec![EditorCommand::MoveNodes { node_ids, dx, dy }],
                    );
                    let res = self
                        .session
                        .apply_transaction(tx)
                        .map_err(|e| JsValue::from_str(&e.to_string()))?;
                    self.pending_journal.push_back(res.recovery_record);
                    committed = true;
                    view_changed = true;
                }
            }
        }

        let active_tool = match self.tool {
            ActiveTool::Select => "select",
            ActiveTool::Rectangle => "rectangle",
        };
        self.render()?;
        serde_json::to_string(&PointerUpResult {
            committed,
            view_changed,
            active_tool,
        })
        .map_err(|e| JsValue::from_str(&e.to_string()))
    }

    pub fn cancel_gesture(&mut self) -> Result<bool, JsValue> {
        let was_active = !matches!(self.gesture, GestureState::Idle);
        self.gesture = GestureState::Idle;
        if was_active {
            self.render()?;
        }
        Ok(was_active)
    }

    pub fn select_node(&mut self, node_id: Option<String>) -> Result<(), JsValue> {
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
        let res = self
            .session
            .apply_transaction(tx)
            .map_err(|e| JsValue::from_str(&e.to_string()))?;
        self.pending_journal.push_back(res.recovery_record);
        self.render()?;
        serde_json::to_string(&res.summary).map_err(|e| JsValue::from_str(&e.to_string()))
    }

    pub fn undo(&mut self) -> Result<String, JsValue> {
        let res = self
            .session
            .undo()
            .map_err(|e| JsValue::from_str(&e.to_string()))?;
        self.pending_journal.push_back(res.recovery_record);
        self.render()?;
        serde_json::to_string(&res.summary).map_err(|e| JsValue::from_str(&e.to_string()))
    }

    pub fn redo(&mut self) -> Result<String, JsValue> {
        let res = self
            .session
            .redo()
            .map_err(|e| JsValue::from_str(&e.to_string()))?;
        self.pending_journal.push_back(res.recovery_record);
        self.render()?;
        serde_json::to_string(&res.summary).map_err(|e| JsValue::from_str(&e.to_string()))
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

    pub fn ack_journal_revision(&mut self, document_id: &str, up_to_revision: u64) {
        if self.session.document().id.to_string() != document_id {
            return;
        }
        while let Some(front) = self.pending_journal.front() {
            if front.resulting_revision <= up_to_revision {
                self.pending_journal.pop_front();
            } else {
                break;
            }
        }
    }

    pub fn pending_journal_count(&self) -> usize {
        self.pending_journal.len()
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

    pub fn mark_saved(&mut self, saved_revision: u64, title: Option<String>) {
        self.session.mark_saved_at_revision(saved_revision, title);
    }

    pub fn load_document_json(&mut self, doc_json: &str, is_clean: bool) -> Result<(), JsValue> {
        let doc: Document = serde_json::from_str(doc_json)
            .map_err(|e| JsValue::from_str(&format!("invalid document JSON: {e}")))?;
        self.session = EditorSession::from_document(doc, is_clean);
        self.gesture = GestureState::Idle;
        self.pending_journal.clear();
        self.render()
    }

    pub fn load_recovery_json(&mut self, recovery_bundle_json: &str) -> Result<(), JsValue> {
        let bundle: RecoveryBundleInput = serde_json::from_str(recovery_bundle_json)
            .map_err(|e| JsValue::from_str(&format!("invalid recovery bundle: {e}")))?;
        let records = parse_recovery_journal(&bundle.journal_text)
            .map_err(|e| JsValue::from_str(&e.to_string()))?;
        self.session = EditorSession::from_recovery(bundle.snapshot, &records)
            .map_err(|e| JsValue::from_str(&e.to_string()))?;
        self.gesture = GestureState::Idle;
        self.pending_journal.clear();
        self.render()
    }

    pub fn new_untitled(&mut self) -> Result<(), JsValue> {
        self.session = EditorSession::new_untitled();
        self.gesture = GestureState::Idle;
        self.pending_journal.clear();
        self.render()
    }

    pub fn render(&mut self) -> Result<(), JsValue> {
        let (render_doc, preview) =
            Self::build_render_inputs(&self.session, &self.gesture, self.default_fill);
        let selection = self.session.selection();

        match &mut self.backend {
            RenderBackend::None => Ok(()),
            #[cfg(target_arch = "wasm32")]
            RenderBackend::Gpu(gpu) => {
                let frame = match gpu.surface.get_current_texture() {
                    wgpu::CurrentSurfaceTexture::Success(frame)
                    | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => frame,
                    wgpu::CurrentSurfaceTexture::Lost | wgpu::CurrentSurfaceTexture::Outdated => {
                        gpu.surface.configure(gpu.renderer.device(), &gpu.config);
                        match gpu.surface.get_current_texture() {
                            wgpu::CurrentSurfaceTexture::Success(frame)
                            | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => frame,
                            _ => return Ok(()),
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
                    .render_to_surface_view(
                        render_doc.as_ref(),
                        selection,
                        preview,
                        &self.viewport,
                        &view,
                        gpu.config.format,
                    )
                    .map_err(|e| JsValue::from_str(&format!("vello_gpu render error: {e}")))?;
                gpu.renderer.queue().present(frame);
                Ok(())
            }
            RenderBackend::Cpu(ctx) => {
                let (w, h, rgba) = self.cpu_renderer.render_rgba(
                    render_doc.as_ref(),
                    selection,
                    preview,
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

impl VektaWasmEngine {
    fn build_render_inputs<'a>(
        session: &'a EditorSession,
        gesture: &GestureState,
        default_fill: RgbaColor,
    ) -> (std::borrow::Cow<'a, Document>, Option<RectPreview>) {
        match gesture {
            GestureState::Idle => (std::borrow::Cow::Borrowed(session.document()), None),
            GestureState::CreatingRect {
                start_doc,
                current_doc,
            } => {
                let x = start_doc.x.min(current_doc.x);
                let y = start_doc.y.min(current_doc.y);
                let width = (current_doc.x - start_doc.x).abs().max(1.0);
                let height = (current_doc.y - start_doc.y).abs().max(1.0);
                (
                    std::borrow::Cow::Borrowed(session.document()),
                    Some(RectPreview {
                        x,
                        y,
                        width,
                        height,
                        fill: default_fill,
                    }),
                )
            }
            GestureState::DraggingNodes {
                start_doc,
                last_doc,
                original_positions,
                ..
            } => {
                let dx = last_doc.x - start_doc.x;
                let dy = last_doc.y - start_doc.y;
                let mut preview_doc = session.document().clone();
                for &(node_id, ox, oy) in original_positions {
                    if let Some(Node::Rect(rect)) = preview_doc.nodes.get_mut(&node_id) {
                        rect.x = ox + dx;
                        rect.y = oy + dy;
                    }
                }
                (std::borrow::Cow::Owned(preview_doc), None)
            }
        }
    }
}
