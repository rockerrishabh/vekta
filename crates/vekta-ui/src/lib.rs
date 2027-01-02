//! Vekta editor chrome built on `egui` / `eframe 0.38.1` (`ADR-0002`).
//!
//! This is the **only** crate in the workspace allowed to depend on `egui`.
//! The canvas renderer (`vekta-render`) owns its own `wgpu 30` pipelines and is
//! embedded via a registered native texture (with automatic `vello_cpu` fallback
//! on WebGL2 / non-compute adapters).

use eframe::egui;
use vekta_color::Color;
use vekta_core::{Command, CommandBus, Document, NodeId, NodeKind, Rect};
use vekta_render::{Camera, PenPreview, RenderOverlays, VelloCpuRenderer, VelloGpuRenderer, wgpu};
use vekta_tools::{DragState, PenDraft, ResizeHandle, Tool, scale_rect_within};
use web_time::Instant;

/// Editor color theme (`ADR-0009`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditorTheme {
    /// Figma-style neutral dark default.
    Dark,
    /// Light mode.
    Light,
    /// High-contrast accessibility mode.
    HighContrast,
}

/// Fluent-ready UI string key lookup (English v0.x baseline).
fn tr(key: &str) -> &'static str {
    match key {
        "tool.select" => "Select (V)",
        "tool.frame" => "Frame (F)",
        "tool.rect" => "Rect (R)",
        "tool.ellipse" => "Ellipse (O)",
        "tool.polygon" => "Poly",
        "tool.star" => "Star",
        "tool.line" => "Line (L)",
        "tool.arrow" => "Arrow (⇧L)",
        "tool.pen" => "Pen (P)",
        "tool.hand" => "Hand (H)",
        "action.undo" => "Undo",
        "action.redo" => "Redo",
        "action.delete" => "Delete",
        "panel.layers" => "Layers",
        "panel.design" => "Design",
        "section.position" => "Position & Size",
        "section.appearance" => "Appearance",
        "palette.title" => "Command Palette (Ctrl+/)",
        _ => "?",
    }
}

enum CanvasBackend {
    Gpu {
        renderer: Box<VelloGpuRenderer>,
        tex_id: Option<egui::TextureId>,
        label: String,
    },
    Cpu {
        renderer: Box<VelloCpuRenderer>,
        texture: Option<egui::TextureHandle>,
        label: String,
    },
}

/// Main Vekta editor application state.
pub struct VektaApp {
    doc: Document,
    bus: CommandBus,
    camera: Camera,
    tool: Tool,
    drag: DragState,
    selected: Vec<NodeId>,
    pen_draft: Option<PenDraft>,
    theme: EditorTheme,
    layer_filter: String,
    palette_open: bool,
    palette_query: String,
    backend: CanvasBackend,
    status: String,
    last_frame: Instant,
    frame_times: Vec<f64>,
}

impl VektaApp {
    /// Construct the editor from `eframe::CreationContext`, choosing `vello 0.12.1`
    /// GPU rendering on compute-capable adapters and `vello_cpu 0.5.0` fallback
    /// on WebGL2 / non-compute environments.
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let backend = Self::init_backend(cc);
        let status = match &backend {
            CanvasBackend::Gpu { label, .. } => format!("Ready · {label}"),
            CanvasBackend::Cpu { label, .. } => format!("Ready · {label}"),
        };
        Self {
            doc: Document::starter(),
            bus: CommandBus::new(),
            camera: Camera::default(),
            tool: Tool::Select,
            drag: DragState::None,
            selected: Vec::new(),
            pen_draft: None,
            theme: EditorTheme::Dark,
            layer_filter: String::new(),
            palette_open: false,
            palette_query: String::new(),
            backend,
            status,
            last_frame: Instant::now(),
            frame_times: Vec::with_capacity(60),
        }
    }

    fn init_backend(cc: &eframe::CreationContext<'_>) -> CanvasBackend {
        if let Some(rs) = &cc.wgpu_render_state {
            let info = rs.adapter.get_info();
            if info.backend != wgpu::Backend::Gl
                && let Ok(renderer) = VelloGpuRenderer::new(&rs.device)
            {
                return CanvasBackend::Gpu {
                    renderer: Box::new(renderer),
                    tex_id: None,
                    label: format!("vello GPU ({:?})", info.backend),
                };
            }
            return CanvasBackend::Cpu {
                renderer: Box::new(VelloCpuRenderer::new()),
                texture: None,
                label: format!("vello_cpu fallback ({:?})", info.backend),
            };
        }
        CanvasBackend::Cpu {
            renderer: Box::new(VelloCpuRenderer::new()),
            texture: None,
            label: "vello_cpu fallback".to_string(),
        }
    }

    fn is_selected(&self, id: NodeId) -> bool {
        self.selected.contains(&id)
    }

    fn select_only(&mut self, id: NodeId) {
        self.selected.clear();
        self.selected.push(id);
    }

    fn toggle_select(&mut self, id: NodeId) {
        if let Some(pos) = self.selected.iter().position(|&s| s == id) {
            self.selected.remove(pos);
        } else {
            self.selected.push(id);
        }
    }

    fn prune_selection(&mut self) {
        self.selected.retain(|id| self.doc.nodes.contains_key(*id));
    }

    fn unlocked_selected(&self) -> Vec<NodeId> {
        self.selected
            .iter()
            .copied()
            .filter(|id| self.doc.nodes.get(*id).is_some_and(|n| !n.locked))
            .collect()
    }

    fn set_tool(&mut self, tool: Tool) {
        if self.tool == Tool::Pen && tool != Tool::Pen {
            self.pen_draft = None;
            if matches!(self.drag, DragState::PenHandle) {
                self.drag = DragState::None;
            }
        }
        self.tool = tool;
    }

    fn commit_pen_draft(&mut self) {
        let Some(draft) = self.pen_draft.take() else {
            return;
        };
        if let Some(node) = draft.build_node(self.doc.nodes.len()) {
            let name = node.name.clone();
            if let Ok(Some(id)) = self.bus.execute(
                &mut self.doc,
                format!("Create {name}"),
                Command::CreateNode { node },
            ) {
                self.select_only(id);
                self.tool = Tool::Select;
                self.status = format!("Created {name}");
            }
        } else {
            self.status = "Pen path cancelled (need 2+ points)".to_string();
        }
        if matches!(self.drag, DragState::PenHandle) {
            self.drag = DragState::None;
        }
    }

    fn delete_selected(&mut self) {
        self.prune_selection();
        let ids = self.unlocked_selected();
        if ids.is_empty() {
            return;
        }
        self.selected.retain(|id| !ids.contains(id));
        let count = ids.len();
        let cmds = ids
            .into_iter()
            .map(|id| Command::DeleteNode { id })
            .collect();
        let label = if count == 1 {
            "Delete".to_string()
        } else {
            format!("Delete {count} layers")
        };
        if self.bus.execute_batch(&mut self.doc, label, cmds).is_ok() {
            self.status = if count == 1 {
                "Deleted layer".to_string()
            } else {
                format!("Deleted {count} layers")
            };
        }
    }

    fn apply_theme(&self, ctx: &egui::Context) {
        let mut visuals = match self.theme {
            EditorTheme::Dark => egui::Visuals::dark(),
            EditorTheme::Light => egui::Visuals::light(),
            EditorTheme::HighContrast => {
                let mut v = egui::Visuals::dark();
                v.panel_fill = egui::Color32::BLACK;
                v.widgets.noninteractive.fg_stroke.color = egui::Color32::WHITE;
                v.widgets.inactive.bg_stroke = egui::Stroke::new(1.0, egui::Color32::WHITE);
                v
            }
        };
        if self.theme == EditorTheme::Dark {
            visuals.panel_fill = egui::Color32::from_rgb(32, 33, 38);
        }
        ctx.set_visuals(visuals);
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        ctx.input(|i| {
            if i.modifiers.command && i.key_pressed(egui::Key::Slash) {
                self.palette_open = !self.palette_open;
                self.palette_query.clear();
            }
            if i.modifiers.command && i.key_pressed(egui::Key::Z) {
                if i.modifiers.shift {
                    self.do_redo();
                } else {
                    self.do_undo();
                }
            }
            if !ctx.egui_wants_keyboard_input() {
                if i.modifiers.command && i.key_pressed(egui::Key::A) {
                    self.selected = self
                        .doc
                        .active_roots()
                        .iter()
                        .copied()
                        .filter(|id| {
                            self.doc
                                .nodes
                                .get(*id)
                                .is_some_and(|n| n.visible && !n.locked)
                        })
                        .collect();
                    self.status = format!("Selected {} layers", self.selected.len());
                } else if i.key_pressed(egui::Key::V) {
                    self.set_tool(Tool::Select);
                } else if i.key_pressed(egui::Key::F) {
                    self.set_tool(Tool::Frame);
                } else if i.key_pressed(egui::Key::R) {
                    self.set_tool(Tool::Rect);
                } else if i.key_pressed(egui::Key::O) {
                    self.set_tool(Tool::Ellipse);
                } else if i.key_pressed(egui::Key::L) {
                    if i.modifiers.shift {
                        self.set_tool(Tool::Arrow);
                    } else {
                        self.set_tool(Tool::Line);
                    }
                } else if i.key_pressed(egui::Key::P) {
                    self.set_tool(Tool::Pen);
                } else if i.key_pressed(egui::Key::H) {
                    self.set_tool(Tool::Hand);
                } else if i.key_pressed(egui::Key::Enter) && self.pen_draft.is_some() {
                    self.commit_pen_draft();
                } else if i.key_pressed(egui::Key::Escape) {
                    if self.pen_draft.take().is_some() {
                        self.drag = DragState::None;
                        self.tool = Tool::Select;
                        self.status = "Cancelled Pen path".to_string();
                    } else {
                        self.selected.clear();
                    }
                } else if i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace) {
                    self.delete_selected();
                }
            }
        });
    }

    fn do_undo(&mut self) {
        if let Ok(label) = self.bus.undo(&mut self.doc) {
            self.prune_selection();
            self.status = format!("Undo: {label}");
        }
    }

    fn do_redo(&mut self) {
        if let Ok(label) = self.bus.redo(&mut self.doc) {
            self.prune_selection();
            self.status = format!("Redo: {label}");
        }
    }

    fn draft_rect(&self) -> Option<Rect> {
        match &self.drag {
            DragState::Create {
                tool,
                start_wx,
                start_wy,
                cur_wx,
                cur_wy,
            } if !tool.is_line_tool() => {
                let x = start_wx.min(*cur_wx);
                let y = start_wy.min(*cur_wy);
                let w = (*cur_wx - *start_wx).abs();
                let h = (*cur_wy - *start_wy).abs();
                Some(Rect::new(x, y, w, h))
            }
            _ => None,
        }
    }

    fn draft_line(&self) -> Option<((f32, f32), (f32, f32))> {
        match &self.drag {
            DragState::Create {
                tool,
                start_wx,
                start_wy,
                cur_wx,
                cur_wy,
            } if tool.is_line_tool() => Some(((*start_wx, *start_wy), (*cur_wx, *cur_wy))),
            _ => None,
        }
    }

    fn marquee_rect(&self) -> Option<Rect> {
        match &self.drag {
            DragState::Marquee {
                start_wx,
                start_wy,
                cur_wx,
                cur_wy,
                ..
            } => Some(Rect::new(
                *start_wx,
                *start_wy,
                *cur_wx - *start_wx,
                *cur_wy - *start_wy,
            )),
            _ => None,
        }
    }

    fn pen_preview(&self) -> Option<PenPreview> {
        let draft = self.pen_draft.as_ref()?;
        if draft.is_empty() {
            return None;
        }
        let snap_radius = 10.0 / self.camera.zoom;
        let snap_close = draft
            .cursor
            .is_some_and(|(cx, cy)| draft.can_close_at(cx, cy, snap_radius));
        Some(PenPreview {
            network: draft.network.clone(),
            cursor: draft.cursor,
            pending_out_tangent: draft.pending_out_tangent,
            snap_close,
        })
    }

    fn handle_cursor_icon(handle: ResizeHandle) -> egui::CursorIcon {
        match handle {
            ResizeHandle::NorthWest | ResizeHandle::SouthEast => egui::CursorIcon::ResizeNwSe,
            ResizeHandle::NorthEast | ResizeHandle::SouthWest => egui::CursorIcon::ResizeNeSw,
            ResizeHandle::North | ResizeHandle::South => egui::CursorIcon::ResizeVertical,
            ResizeHandle::East | ResizeHandle::West => egui::CursorIcon::ResizeHorizontal,
        }
    }

    fn render_canvas(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let avail = ui.available_size();
        let (rect, resp) = ui.allocate_exact_size(avail, egui::Sense::click_and_drag());
        let ppp = ui.ctx().pixels_per_point();
        let width_px = (rect.width() * ppp).round().max(1.0) as u32;
        let height_px = (rect.height() * ppp).round().max(1.0) as u32;
        let handle_hit_world = 7.0 / self.camera.zoom;
        let snap_radius_world = 10.0 / self.camera.zoom;
        let shift = ui.ctx().input(|i| i.modifiers.shift);

        // Hover updates (cursor icon + Pen rubber-band preview)
        if resp.hovered()
            && let Some(pos) = ui.ctx().pointer_hover_pos()
        {
            let sx = (pos.x - rect.min.x) * ppp;
            let sy = (pos.y - rect.min.y) * ppp;
            let (wx, wy) = self.camera.screen_to_world(sx, sy);

            if self.tool == Tool::Pen {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
                if let Some(draft) = self.pen_draft.as_mut() {
                    draft.cursor = Some((wx, wy));
                }
            } else if self.tool == Tool::Select
                && matches!(self.drag, DragState::None)
                && let Some(bounds) = self.doc.selection_bounds(&self.selected)
                && let Some(handle) = ResizeHandle::hit_test(bounds, wx, wy, handle_hit_world)
            {
                ui.ctx().set_cursor_icon(Self::handle_cursor_icon(handle));
            } else if self.tool == Tool::Hand || matches!(self.drag, DragState::Pan { .. }) {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
            }

            let scroll = ui.ctx().input(|i| i.smooth_scroll_delta.y);
            if scroll.abs() > 0.1 {
                self.camera.zoom_at(sx, sy, (1.003_f32).powf(scroll));
            }
        }

        // Pointer drag start
        if resp.drag_started()
            && let Some(pos) = ui.ctx().pointer_interact_pos()
        {
            let sx = (pos.x - rect.min.x) * ppp;
            let sy = (pos.y - rect.min.y) * ppp;
            let (wx, wy) = self.camera.screen_to_world(sx, sy);
            let middle = ui
                .ctx()
                .input(|i| i.pointer.button_down(egui::PointerButton::Middle));
            if middle || self.tool == Tool::Hand {
                self.drag = DragState::Pan {
                    last_x: sx,
                    last_y: sy,
                };
            } else if self.tool == Tool::Pen {
                let draft = self.pen_draft.get_or_insert_with(PenDraft::new);
                if draft.add_or_close_point(wx, wy, snap_radius_world) {
                    self.commit_pen_draft();
                } else {
                    self.drag = DragState::PenHandle;
                }
            } else if self.tool == Tool::Select {
                if let Some(orig_group) = self.doc.selection_bounds(&self.selected)
                    && let Some(handle) =
                        ResizeHandle::hit_test(orig_group, wx, wy, handle_hit_world)
                {
                    let items: Vec<(NodeId, Rect)> = self
                        .unlocked_selected()
                        .into_iter()
                        .filter_map(|id| self.doc.nodes.get(id).map(|n| (id, n.bounds)))
                        .collect();
                    if !items.is_empty() {
                        let unlocked_ids: Vec<NodeId> = items.iter().map(|(id, _)| *id).collect();
                        let group = self
                            .doc
                            .selection_bounds(&unlocked_ids)
                            .unwrap_or(orig_group);
                        self.drag = DragState::Resize {
                            handle,
                            orig_group: group,
                            items,
                            start_wx: wx,
                            start_wy: wy,
                        };
                    }
                } else if let Some(id) = self.doc.hit_test(wx, wy) {
                    if !self.is_selected(id) {
                        if shift {
                            self.toggle_select(id);
                        } else {
                            self.select_only(id);
                        }
                    }
                    let items: Vec<(NodeId, Rect)> = self
                        .unlocked_selected()
                        .into_iter()
                        .filter_map(|sid| self.doc.nodes.get(sid).map(|n| (sid, n.bounds)))
                        .collect();
                    if !items.is_empty() {
                        self.drag = DragState::MoveSelection {
                            items,
                            start_wx: wx,
                            start_wy: wy,
                        };
                    }
                } else {
                    let base_selection = if shift {
                        self.selected.clone()
                    } else {
                        self.selected.clear();
                        Vec::new()
                    };
                    self.drag = DragState::Marquee {
                        start_wx: wx,
                        start_wy: wy,
                        cur_wx: wx,
                        cur_wy: wy,
                        base_selection,
                    };
                }
            } else {
                self.drag = DragState::Create {
                    tool: self.tool,
                    start_wx: wx,
                    start_wy: wy,
                    cur_wx: wx,
                    cur_wy: wy,
                };
            }
        }

        // Single click interaction (select / shift-select / Pen point placement)
        if resp.clicked()
            && !matches!(self.drag, DragState::PenHandle)
            && let Some(pos) = resp.interact_pointer_pos()
        {
            let (wx, wy) = self
                .camera
                .screen_to_world((pos.x - rect.min.x) * ppp, (pos.y - rect.min.y) * ppp);
            match self.tool {
                Tool::Select => {
                    if let Some(id) = self.doc.hit_test(wx, wy) {
                        if shift {
                            self.toggle_select(id);
                        } else {
                            self.select_only(id);
                        }
                    } else if !shift {
                        self.selected.clear();
                    }
                }
                Tool::Pen => {
                    let draft = self.pen_draft.get_or_insert_with(PenDraft::new);
                    if draft.add_or_close_point(wx, wy, snap_radius_world) {
                        self.commit_pen_draft();
                    } else {
                        draft.finish_handle_drag();
                        self.status = format!(
                            "Pen: {} point(s) · click start to close · Enter commit · Esc cancel",
                            draft.network.vertices.len()
                        );
                    }
                }
                _ => {}
            }
        }

        // Active drag update
        if resp.dragged()
            && let Some(pos) = ui.ctx().pointer_interact_pos()
        {
            let sx = (pos.x - rect.min.x) * ppp;
            let sy = (pos.y - rect.min.y) * ppp;
            let (wx, wy) = self.camera.screen_to_world(sx, sy);
            match &mut self.drag {
                DragState::Pan { last_x, last_y } => {
                    self.camera.pan_x += sx - *last_x;
                    self.camera.pan_y += sy - *last_y;
                    *last_x = sx;
                    *last_y = sy;
                }
                DragState::MoveSelection {
                    items,
                    start_wx,
                    start_wy,
                } => {
                    let dx = wx - *start_wx;
                    let dy = wy - *start_wy;
                    for (id, orig) in items.iter() {
                        if let Some(n) = self.doc.nodes.get_mut(*id) {
                            n.bounds = Rect::new(orig.x + dx, orig.y + dy, orig.w, orig.h);
                        }
                    }
                }
                DragState::Resize {
                    handle,
                    orig_group,
                    items,
                    start_wx,
                    start_wy,
                } => {
                    ui.ctx().set_cursor_icon(Self::handle_cursor_icon(*handle));
                    let is_single_line = items.len() == 1
                        && self.doc.nodes.get(items[0].0).is_some_and(|n| {
                            matches!(n.kind, NodeKind::Line { .. } | NodeKind::Arrow { .. })
                        });
                    let min_size = if is_single_line { 0.0 } else { 4.0 };
                    let mut new_group =
                        handle.apply_delta(*orig_group, wx - *start_wx, wy - *start_wy, min_size);
                    if is_single_line && orig_group.h.abs() <= f32::EPSILON {
                        new_group.y = orig_group.y;
                        new_group.h = 0.0;
                    } else if is_single_line && orig_group.w.abs() <= f32::EPSILON {
                        new_group.x = orig_group.x;
                        new_group.w = 0.0;
                    }
                    for (id, orig) in items.iter() {
                        if let Some(n) = self.doc.nodes.get_mut(*id) {
                            n.bounds = if items.len() == 1 {
                                new_group
                            } else {
                                scale_rect_within(*orig, *orig_group, new_group)
                            };
                        }
                    }
                }
                DragState::Marquee {
                    start_wx,
                    start_wy,
                    cur_wx,
                    cur_wy,
                    base_selection,
                } => {
                    *cur_wx = wx;
                    *cur_wy = wy;
                    let hits = self.doc.hit_test_rect(Rect::new(
                        *start_wx,
                        *start_wy,
                        *cur_wx - *start_wx,
                        *cur_wy - *start_wy,
                    ));
                    let mut next = base_selection.clone();
                    for id in hits {
                        if !next.contains(&id) {
                            next.push(id);
                        }
                    }
                    self.selected = next;
                }
                DragState::Create { cur_wx, cur_wy, .. } => {
                    *cur_wx = wx;
                    *cur_wy = wy;
                }
                DragState::PenHandle => {
                    if let Some(draft) = self.pen_draft.as_mut() {
                        draft.set_drag_handle(wx, wy);
                        draft.cursor = Some((wx, wy));
                    }
                }
                DragState::None => {}
            }
        }

        // Drag commit into CommandBus (atomic undoable transaction)
        if resp.drag_stopped() {
            let prev = std::mem::replace(&mut self.drag, DragState::None);
            match prev {
                DragState::MoveSelection { items, .. } => {
                    let mut cmds = Vec::with_capacity(items.len());
                    let mut first_moved = None;
                    for (id, orig) in &items {
                        if let Some(n) = self.doc.nodes.get_mut(*id) {
                            if first_moved.is_none() {
                                first_moved = Some(*id);
                            }
                            let final_bounds = n.bounds;
                            // Restore orig first so CommandBus records exact inverse delta
                            n.bounds = *orig;
                            cmds.push(Command::SetBounds {
                                id: *id,
                                bounds: final_bounds,
                            });
                        }
                    }
                    let count = cmds.len();
                    let label = if count == 1 {
                        "Move".to_string()
                    } else {
                        format!("Move {count} layers")
                    };
                    if count > 0 && self.bus.execute_batch(&mut self.doc, label, cmds).is_ok() {
                        self.status = if count == 1
                            && let Some(id) = first_moved
                            && let Some(node) = self.doc.nodes.get(id)
                        {
                            format!("Moved {}", node.name)
                        } else {
                            format!("Moved {count} layers")
                        };
                    }
                }
                DragState::Resize { items, .. } => {
                    let mut cmds = Vec::with_capacity(items.len());
                    let mut first_resized = None;
                    for (id, orig) in &items {
                        if let Some(n) = self.doc.nodes.get_mut(*id) {
                            if first_resized.is_none() {
                                first_resized = Some(*id);
                            }
                            let final_bounds = n.bounds;
                            n.bounds = *orig;
                            cmds.push(Command::SetBounds {
                                id: *id,
                                bounds: final_bounds,
                            });
                        }
                    }
                    let count = cmds.len();
                    let label = if count == 1 {
                        "Resize".to_string()
                    } else {
                        format!("Resize {count} layers")
                    };
                    if count > 0 && self.bus.execute_batch(&mut self.doc, label, cmds).is_ok() {
                        self.status = if count == 1
                            && let Some(id) = first_resized
                            && let Some(node) = self.doc.nodes.get(id)
                        {
                            format!("Resized {}", node.name)
                        } else {
                            format!("Resized {count} layers")
                        };
                    }
                }
                DragState::Marquee { .. } => {
                    self.status = format!("Selected {} layer(s)", self.selected.len());
                }
                DragState::Create {
                    tool,
                    start_wx,
                    start_wy,
                    cur_wx,
                    cur_wy,
                } => {
                    let built = if tool.is_line_tool() {
                        tool.build_line_node(
                            start_wx,
                            start_wy,
                            cur_wx,
                            cur_wy,
                            self.doc.nodes.len(),
                        )
                    } else {
                        let x = start_wx.min(cur_wx);
                        let y = start_wy.min(cur_wy);
                        let w = (cur_wx - start_wx).abs().max(24.0);
                        let h = (cur_wy - start_wy).abs().max(24.0);
                        tool.build_node(Rect::new(x, y, w, h), self.doc.nodes.len())
                    };
                    if let Some(node) = built {
                        let name = node.name.clone();
                        if let Ok(Some(id)) = self.bus.execute(
                            &mut self.doc,
                            format!("Create {name}"),
                            Command::CreateNode { node },
                        ) {
                            self.select_only(id);
                            self.tool = Tool::Select;
                            self.status = format!("Created {name}");
                        }
                    }
                }
                DragState::PenHandle => {
                    if let Some(draft) = self.pen_draft.as_mut() {
                        draft.finish_handle_drag();
                        self.status = format!(
                            "Pen: {} point(s) · click start to close · Enter commit · Esc cancel",
                            draft.network.vertices.len()
                        );
                    }
                }
                _ => {}
            }
        }

        let overlays = RenderOverlays {
            selected: self.selected.clone(),
            draft_rect: self.draft_rect(),
            draft_line: self.draft_line(),
            marquee_rect: self.marquee_rect(),
            pen_preview: self.pen_preview(),
        };

        let tex_id = match &mut self.backend {
            CanvasBackend::Gpu {
                renderer, tex_id, ..
            } => {
                if let Some(rs) = frame.wgpu_render_state()
                    && let Ok((view, recreated)) = renderer.render_to_texture(
                        &rs.device,
                        &rs.queue,
                        &self.doc,
                        self.camera,
                        &overlays,
                        (width_px, height_px),
                    )
                {
                    let mut egui_r = rs.renderer.write();
                    match (*tex_id, recreated) {
                        (Some(id), true) => {
                            egui_r.update_egui_texture_from_wgpu_texture(
                                &rs.device,
                                view,
                                wgpu::FilterMode::Linear,
                                id,
                            );
                        }
                        (None, _) => {
                            *tex_id = Some(egui_r.register_native_texture(
                                &rs.device,
                                view,
                                wgpu::FilterMode::Linear,
                            ));
                        }
                        (Some(_), false) => {}
                    }
                }
                *tex_id
            }
            CanvasBackend::Cpu {
                renderer, texture, ..
            } => {
                let rgba =
                    renderer.render_rgba8(&self.doc, self.camera, &overlays, width_px, height_px);
                let img = egui::ColorImage::from_rgba_unmultiplied(
                    [width_px as usize, height_px as usize],
                    &rgba,
                );
                if let Some(handle) = texture {
                    handle.set(img, egui::TextureOptions::LINEAR);
                } else {
                    *texture = Some(ui.ctx().load_texture(
                        "vekta_cpu_canvas",
                        img,
                        egui::TextureOptions::LINEAR,
                    ));
                }
                texture.as_ref().map(|t| t.id())
            }
        };

        if let Some(id) = tex_id {
            ui.painter().image(
                id,
                rect,
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                egui::Color32::WHITE,
            );
        }
    }
}

impl eframe::App for VektaApp {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let dt = self.last_frame.elapsed().as_secs_f64() * 1000.0;
        self.last_frame = Instant::now();
        self.frame_times.push(dt);
        if self.frame_times.len() > 60 {
            self.frame_times.remove(0);
        }
        let avg_ms = self.frame_times.iter().sum::<f64>() / self.frame_times.len().max(1) as f64;
        let fps = if avg_ms > 0.0 { 1000.0 / avg_ms } else { 0.0 };

        let ctx = ui.ctx().clone();
        self.apply_theme(&ctx);
        self.handle_shortcuts(&ctx);

        // Top Toolbar
        egui::Panel::top("toolbar").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.strong("VEKTA");
                ui.separator();
                for (t, key) in [
                    (Tool::Select, "tool.select"),
                    (Tool::Frame, "tool.frame"),
                    (Tool::Rect, "tool.rect"),
                    (Tool::Ellipse, "tool.ellipse"),
                    (Tool::Polygon, "tool.polygon"),
                    (Tool::Star, "tool.star"),
                    (Tool::Line, "tool.line"),
                    (Tool::Arrow, "tool.arrow"),
                    (Tool::Pen, "tool.pen"),
                    (Tool::Hand, "tool.hand"),
                ] {
                    if ui.selectable_label(self.tool == t, tr(key)).clicked() {
                        self.set_tool(t);
                    }
                }
                if self.pen_draft.as_ref().is_some_and(|d| !d.is_empty()) {
                    ui.separator();
                    if ui.button("Commit Path (Enter)").clicked() {
                        self.commit_pen_draft();
                    }
                    if ui.button("Cancel (Esc)").clicked() {
                        self.pen_draft = None;
                        self.drag = DragState::None;
                        self.tool = Tool::Select;
                    }
                }
                ui.separator();
                if ui
                    .add_enabled(
                        self.bus.undo_len() > 0,
                        egui::Button::new(tr("action.undo")),
                    )
                    .clicked()
                {
                    self.do_undo();
                }
                if ui
                    .add_enabled(
                        self.bus.redo_len() > 0,
                        egui::Button::new(tr("action.redo")),
                    )
                    .clicked()
                {
                    self.do_redo();
                }
                if ui.button("Cmd+/").clicked() {
                    self.palette_open = !self.palette_open;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(format!("{fps:4.0} FPS"));
                    ui.separator();
                    ui.selectable_value(&mut self.theme, EditorTheme::HighContrast, "HC");
                    ui.selectable_value(&mut self.theme, EditorTheme::Light, "Light");
                    ui.selectable_value(&mut self.theme, EditorTheme::Dark, "Dark");
                    ui.separator();
                    ui.label(format!("{:.0}%", self.camera.zoom * 100.0));
                });
            });
        });

        // Bottom Status Bar
        egui::Panel::bottom("status").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(&self.status);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(format!(
                        "{} nodes · {} sel · undo:{} redo:{}",
                        self.doc.nodes.len(),
                        self.selected.len(),
                        self.bus.undo_len(),
                        self.bus.redo_len()
                    ));
                });
            });
        });

        // Left Layers Panel (virtualized via show_rows)
        egui::Panel::left("layers")
            .default_size(230.0)
            .show(ui, |ui| {
                ui.heading(tr("panel.layers"));
                ui.text_edit_singleline(&mut self.layer_filter);
                ui.separator();
                let filter = self.layer_filter.to_lowercase();
                let ids: Vec<NodeId> = self
                    .doc
                    .active_roots()
                    .iter()
                    .rev()
                    .copied()
                    .filter(|id| {
                        self.doc.nodes.get(*id).is_some_and(|n| {
                            filter.is_empty() || n.name.to_lowercase().contains(&filter)
                        })
                    })
                    .collect();
                let shift = ui.ctx().input(|i| i.modifiers.shift);
                egui::ScrollArea::vertical().show_rows(ui, 22.0, ids.len(), |ui, range| {
                    for pos in range {
                        let id = ids[pos];
                        let Some(node) = self.doc.nodes.get(id) else {
                            continue;
                        };
                        let name = node.name.clone();
                        let mut vis = node.visible;
                        let mut locked = node.locked;
                        ui.horizontal(|ui| {
                            if ui.selectable_label(self.is_selected(id), name).clicked() {
                                if shift {
                                    self.toggle_select(id);
                                } else {
                                    self.select_only(id);
                                }
                            }
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui.checkbox(&mut vis, "").changed() {
                                        let _ = self.bus.execute(
                                            &mut self.doc,
                                            "Toggle Visibility",
                                            Command::SetVisible { id, visible: vis },
                                        );
                                    }
                                    if ui.checkbox(&mut locked, "").changed() {
                                        let _ = self.bus.execute(
                                            &mut self.doc,
                                            "Toggle Lock",
                                            Command::SetLocked { id, locked },
                                        );
                                    }
                                },
                            );
                        });
                    }
                });
            });

        // Right Design Inspector
        egui::Panel::right("inspector")
            .default_size(250.0)
            .show(ui, |ui| {
                ui.heading(tr("panel.design"));
                ui.separator();
                self.prune_selection();
                if self.selected.len() == 1
                    && let Some(&id) = self.selected.first()
                    && let Some(node) = self.doc.nodes.get(id)
                {
                    let mut name = node.name.clone();
                    let mut b = node.bounds;
                    let fill_c = node.fill.unwrap_or(Color::WHITE).to_srgb_u8();
                    let mut rgba = [
                        f32::from(fill_c[0]) / 255.0,
                        f32::from(fill_c[1]) / 255.0,
                        f32::from(fill_c[2]) / 255.0,
                        f32::from(fill_c[3]) / 255.0,
                    ];
                    let mut stroke_w = node.stroke.map(|(_, w)| w).unwrap_or(0.0);
                    let stroke_c = node
                        .stroke
                        .map(|(c, _)| c)
                        .unwrap_or(Color::WHITE)
                        .to_srgb_u8();
                    let mut stroke_rgba = [
                        f32::from(stroke_c[0]) / 255.0,
                        f32::from(stroke_c[1]) / 255.0,
                        f32::from(stroke_c[2]) / 255.0,
                        f32::from(stroke_c[3]) / 255.0,
                    ];
                    let shape_kind = node.kind.clone();
                    let is_line_like =
                        matches!(shape_kind, NodeKind::Line { .. } | NodeKind::Arrow { .. });

                    if ui.text_edit_singleline(&mut name).lost_focus() {
                        let _ = self.bus.execute(
                            &mut self.doc,
                            "Rename",
                            Command::SetName { id, name },
                        );
                    }
                    ui.separator();
                    egui::CollapsingHeader::new(tr("section.position"))
                        .default_open(true)
                        .show(ui, |ui| {
                            let mut changed = false;
                            egui::Grid::new("bounds_grid").num_columns(4).show(ui, |ui| {
                                ui.label("X");
                                changed |= ui.add(egui::DragValue::new(&mut b.x)).changed();
                                ui.label("Y");
                                changed |= ui.add(egui::DragValue::new(&mut b.y)).changed();
                                ui.end_row();
                                ui.label("W");
                                changed |= ui
                                    .add(egui::DragValue::new(&mut b.w).range(1.0..=8192.0))
                                    .changed();
                                ui.label("H");
                                changed |= ui
                                    .add(egui::DragValue::new(&mut b.h).range(1.0..=8192.0))
                                    .changed();
                                ui.end_row();
                            });
                            if changed {
                                let _ = self.bus.execute(
                                    &mut self.doc,
                                    "Resize/Move",
                                    Command::SetBounds { id, bounds: b },
                                );
                            }
                        });
                    egui::CollapsingHeader::new(tr("section.appearance"))
                        .default_open(true)
                        .show(ui, |ui| {
                            if !is_line_like {
                                ui.horizontal(|ui| {
                                    ui.label("Fill");
                                    if ui.color_edit_button_rgba_unmultiplied(&mut rgba).changed() {
                                        let c = Color::from_srgb_u8(
                                            (rgba[0] * 255.0).round() as u8,
                                            (rgba[1] * 255.0).round() as u8,
                                            (rgba[2] * 255.0).round() as u8,
                                            (rgba[3] * 255.0).round() as u8,
                                        );
                                        let _ = self.bus.execute(
                                            &mut self.doc,
                                            "Set Fill",
                                            Command::SetFill {
                                                id,
                                                fill: Some(c),
                                            },
                                        );
                                    }
                                });
                            }
                            if is_line_like || stroke_w > 0.0 {
                                ui.horizontal(|ui| {
                                    ui.label("Stroke Color");
                                    if ui
                                        .color_edit_button_rgba_unmultiplied(&mut stroke_rgba)
                                        .changed()
                                    {
                                        let c = Color::from_srgb_u8(
                                            (stroke_rgba[0] * 255.0).round() as u8,
                                            (stroke_rgba[1] * 255.0).round() as u8,
                                            (stroke_rgba[2] * 255.0).round() as u8,
                                            (stroke_rgba[3] * 255.0).round() as u8,
                                        );
                                        let _ = self.bus.execute(
                                            &mut self.doc,
                                            "Set Stroke Color",
                                            Command::SetStrokeColor { id, color: c },
                                        );
                                    }
                                });
                            }
                            if ui
                                .add(egui::Slider::new(&mut stroke_w, 0.0..=24.0).text("Stroke"))
                                .changed()
                            {
                                let _ = self.bus.execute(
                                    &mut self.doc,
                                    "Set Stroke",
                                    Command::SetStrokeWidth {
                                        id,
                                        width: stroke_w,
                                    },
                                );
                            }
                            match shape_kind {
                                NodeKind::Rect {
                                    mut corner_radius,
                                    mut corner_smoothing,
                                } => {
                                    if ui
                                        .add(
                                            egui::Slider::new(&mut corner_radius, 0.0..=128.0)
                                                .text("Radius"),
                                        )
                                        .changed()
                                    {
                                        let _ = self.bus.execute(
                                            &mut self.doc,
                                            "Set Radius",
                                            Command::SetCornerRadius {
                                                id,
                                                radius: corner_radius,
                                            },
                                        );
                                    }
                                    if ui
                                        .add(
                                            egui::Slider::new(&mut corner_smoothing, 0.0..=1.0)
                                                .text("Smoothing"),
                                        )
                                        .changed()
                                    {
                                        let _ = self.bus.execute(
                                            &mut self.doc,
                                            "Set Smoothing",
                                            Command::SetCornerSmoothing {
                                                id,
                                                smoothing: corner_smoothing,
                                            },
                                        );
                                    }
                                }
                                NodeKind::Ellipse {
                                    mut start_angle,
                                    mut sweep_angle,
                                    mut inner_ratio,
                                } => {
                                    let mut ch = false;
                                    ch |= ui
                                        .add(
                                            egui::Slider::new(&mut start_angle, -180.0..=360.0)
                                                .text("Start°"),
                                        )
                                        .changed();
                                    ch |= ui
                                        .add(
                                            egui::Slider::new(&mut sweep_angle, -360.0..=360.0)
                                                .text("Sweep°"),
                                        )
                                        .changed();
                                    ch |= ui
                                        .add(
                                            egui::Slider::new(&mut inner_ratio, 0.0..=0.99)
                                                .text("Ratio"),
                                        )
                                        .changed();
                                    if ch {
                                        let _ = self.bus.execute(
                                            &mut self.doc,
                                            "Set Ellipse",
                                            Command::SetEllipseParams {
                                                id,
                                                start_angle,
                                                sweep_angle,
                                                inner_ratio,
                                            },
                                        );
                                    }
                                }
                                NodeKind::Polygon {
                                    mut sides,
                                    mut corner_radius,
                                } => {
                                    let mut ch = false;
                                    ch |= ui
                                        .add(egui::Slider::new(&mut sides, 3..=60).text("Sides"))
                                        .changed();
                                    ch |= ui
                                        .add(
                                            egui::Slider::new(&mut corner_radius, 0.0..=64.0)
                                                .text("Radius"),
                                        )
                                        .changed();
                                    if ch {
                                        let _ = self.bus.execute(
                                            &mut self.doc,
                                            "Set Polygon",
                                            Command::SetPolygonParams {
                                                id,
                                                sides,
                                                corner_radius,
                                            },
                                        );
                                    }
                                }
                                NodeKind::Star {
                                    mut points,
                                    mut inner_ratio,
                                    mut corner_radius,
                                } => {
                                    let mut ch = false;
                                    ch |= ui
                                        .add(egui::Slider::new(&mut points, 3..=60).text("Points"))
                                        .changed();
                                    ch |= ui
                                        .add(
                                            egui::Slider::new(&mut inner_ratio, 0.05..=0.95)
                                                .text("Ratio"),
                                        )
                                        .changed();
                                    ch |= ui
                                        .add(
                                            egui::Slider::new(&mut corner_radius, 0.0..=64.0)
                                                .text("Radius"),
                                        )
                                        .changed();
                                    if ch {
                                        let _ = self.bus.execute(
                                            &mut self.doc,
                                            "Set Star",
                                            Command::SetStarParams {
                                                id,
                                                points,
                                                inner_ratio,
                                                corner_radius,
                                            },
                                        );
                                    }
                                }
                                _ => {}
                            }
                        });
                    ui.separator();
                    if ui.button(tr("action.delete")).clicked() {
                        self.delete_selected();
                    }
                } else if self.selected.len() > 1 {
                    let count = self.selected.len();
                    ui.strong(format!("{count} layers selected"));
                    ui.separator();
                    if let Some(group) = self.doc.selection_bounds(&self.selected) {
                        let mut b = group;
                        let mut changed = false;
                        egui::CollapsingHeader::new(tr("section.position"))
                            .default_open(true)
                            .show(ui, |ui| {
                                egui::Grid::new("multi_bounds_grid")
                                    .num_columns(4)
                                    .show(ui, |ui| {
                                        ui.label("X");
                                        changed |= ui.add(egui::DragValue::new(&mut b.x)).changed();
                                        ui.label("Y");
                                        changed |= ui.add(egui::DragValue::new(&mut b.y)).changed();
                                        ui.end_row();
                                        ui.label("W");
                                        changed |= ui
                                            .add(egui::DragValue::new(&mut b.w).range(1.0..=8192.0))
                                            .changed();
                                        ui.label("H");
                                        changed |= ui
                                            .add(egui::DragValue::new(&mut b.h).range(1.0..=8192.0))
                                            .changed();
                                        ui.end_row();
                                    });
                            });
                        if changed {
                            let cmds: Vec<Command> = self
                                .unlocked_selected()
                                .into_iter()
                                .filter_map(|id| {
                                    let orig = self.doc.nodes.get(id)?.bounds;
                                    Some(Command::SetBounds {
                                        id,
                                        bounds: scale_rect_within(orig, group, b),
                                    })
                                })
                                .collect();
                            if !cmds.is_empty() {
                                let _ = self.bus.execute_batch(
                                    &mut self.doc,
                                    "Transform Selection",
                                    cmds,
                                );
                            }
                        }
                    }
                    let first_fill = self
                        .selected
                        .first()
                        .and_then(|id| self.doc.nodes.get(*id))
                        .and_then(|n| n.fill)
                        .unwrap_or(Color::WHITE)
                        .to_srgb_u8();
                    let mut rgba = [
                        f32::from(first_fill[0]) / 255.0,
                        f32::from(first_fill[1]) / 255.0,
                        f32::from(first_fill[2]) / 255.0,
                        f32::from(first_fill[3]) / 255.0,
                    ];
                    egui::CollapsingHeader::new(tr("section.appearance"))
                        .default_open(true)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label("Fill");
                                if ui.color_edit_button_rgba_unmultiplied(&mut rgba).changed() {
                                    let c = Color::from_srgb_u8(
                                        (rgba[0] * 255.0).round() as u8,
                                        (rgba[1] * 255.0).round() as u8,
                                        (rgba[2] * 255.0).round() as u8,
                                        (rgba[3] * 255.0).round() as u8,
                                    );
                                    let cmds: Vec<Command> = self
                                        .unlocked_selected()
                                        .into_iter()
                                        .map(|id| Command::SetFill {
                                            id,
                                            fill: Some(c),
                                        })
                                        .collect();
                                    if !cmds.is_empty() {
                                        let _ = self.bus.execute_batch(
                                            &mut self.doc,
                                            "Set Fill (Selection)",
                                            cmds,
                                        );
                                    }
                                }
                            });
                        });
                    ui.separator();
                    if ui.button(format!("Delete {count} layers")).clicked() {
                        self.delete_selected();
                    }
                } else {
                    ui.label("Select a layer on the canvas or in the Layers tree.");
                    ui.separator();
                    ui.label(
                        "Shortcuts: V Select · F Frame · R Rect · O Ellipse · P Pen · H Hand · Shift+Click Multi-select · Drag empty canvas Marquee · Ctrl+A Select All · Ctrl+Z Undo",
                    );
                }
            });

        // Central Live Canvas
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| {
                self.render_canvas(ui, frame);
            });

        // Command Palette overlay
        if self.palette_open {
            egui::Window::new(tr("palette.title"))
                .anchor(egui::Align2::CENTER_TOP, [0.0, 64.0])
                .collapsible(false)
                .resizable(false)
                .default_width(360.0)
                .show(&ctx, |ui| {
                    ui.text_edit_singleline(&mut self.palette_query);
                    ui.separator();
                    let actions = [
                        ("Reset View (100%)", 0u8),
                        ("Toggle Theme (Dark / Light)", 1),
                        ("New Rectangle", 2),
                        ("New Frame", 3),
                        ("Pen Tool (P)", 4),
                        ("Select All (Ctrl+A)", 5),
                        ("Undo", 6),
                        ("Redo", 7),
                    ];
                    let q = self.palette_query.to_lowercase();
                    for (label, id) in actions {
                        if (q.is_empty() || label.to_lowercase().contains(&q))
                            && ui.button(label).clicked()
                        {
                            match id {
                                0 => self.camera = Camera::default(),
                                1 => {
                                    self.theme = if self.theme == EditorTheme::Dark {
                                        EditorTheme::Light
                                    } else {
                                        EditorTheme::Dark
                                    };
                                }
                                2 => {
                                    if let Some(n) = Tool::Rect.build_node(
                                        Rect::new(220.0, 160.0, 180.0, 120.0),
                                        self.doc.nodes.len(),
                                    ) && let Ok(Some(nid)) = self.bus.execute(
                                        &mut self.doc,
                                        "Create Rect",
                                        Command::CreateNode { node: n },
                                    ) {
                                        self.select_only(nid);
                                    }
                                }
                                3 => {
                                    if let Some(n) = Tool::Frame.build_node(
                                        Rect::new(120.0, 80.0, 480.0, 320.0),
                                        self.doc.nodes.len(),
                                    ) && let Ok(Some(nid)) = self.bus.execute(
                                        &mut self.doc,
                                        "Create Frame",
                                        Command::CreateNode { node: n },
                                    ) {
                                        self.select_only(nid);
                                    }
                                }
                                4 => self.set_tool(Tool::Pen),
                                5 => {
                                    self.selected = self
                                        .doc
                                        .active_roots()
                                        .iter()
                                        .copied()
                                        .filter(|nid| {
                                            self.doc
                                                .nodes
                                                .get(*nid)
                                                .is_some_and(|n| n.visible && !n.locked)
                                        })
                                        .collect();
                                }
                                6 => self.do_undo(),
                                7 => self.do_redo(),
                                _ => {}
                            }
                            self.palette_open = false;
                        }
                    }
                });
        }
    }
}
