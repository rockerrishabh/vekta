//! Vekta editor chrome built on `egui` / `eframe 0.38.1` (`ADR-0002`).
//!
//! This is the **only** crate in the workspace allowed to depend on `egui`.
//! The canvas renderer (`vekta-render`) owns its own `wgpu 30` pipelines and is
//! embedded via a registered native texture (with automatic `vello_cpu` fallback
//! on WebGL2 / non-compute adapters).

use std::collections::HashSet;

use eframe::egui;
use vekta_color::Color;
use vekta_core::{
    Command, CommandBus, Document, Node, NodeId, NodeKind, PageId, Rect, TextAlign, TextResizeMode,
    TextStyle,
};
use vekta_render::{Camera, PenPreview, RenderOverlays, VelloCpuRenderer, VelloGpuRenderer, wgpu};
use vekta_text::{
    DEFAULT_FONT_FAMILY, INTER_BOLD_TTF, INTER_REGULAR_TTF, TextAlignment, TextEngine,
    TextLayoutRequest,
};
use vekta_tools::{DragState, PenDraft, ResizeHandle, Tool, scale_rect_within};
use web_time::Instant;

fn map_text_align(align: TextAlign) -> TextAlignment {
    match align {
        TextAlign::Left => TextAlignment::Left,
        TextAlign::Center => TextAlignment::Center,
        TextAlign::Right => TextAlignment::Right,
        TextAlign::Justified => TextAlignment::Justified,
    }
}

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
        "tool.text" => "Text (T)",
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
    collapsed_layers: HashSet<NodeId>,
    dragging_layer: Option<NodeId>,
    renaming_page: Option<PageId>,
    page_name_buf: String,
    pen_draft: Option<PenDraft>,
    text_engine: TextEngine,
    font_families: Option<Vec<String>>,
    editing_text: Option<NodeId>,
    text_edit_buf: String,
    text_edit_focus: bool,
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
        let mut fonts = egui::FontDefinitions::default();
        fonts.font_data.insert(
            "vekta_inter".to_owned(),
            std::sync::Arc::new(egui::FontData::from_static(INTER_REGULAR_TTF)),
        );
        fonts.font_data.insert(
            "vekta_inter_bold".to_owned(),
            std::sync::Arc::new(egui::FontData::from_static(INTER_BOLD_TTF)),
        );
        fonts.families.insert(
            egui::FontFamily::Name("vekta_inter".into()),
            vec!["vekta_inter".to_owned()],
        );
        fonts.families.insert(
            egui::FontFamily::Name("vekta_inter_bold".into()),
            vec!["vekta_inter_bold".to_owned()],
        );
        cc.egui_ctx.set_fonts(fonts);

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
            collapsed_layers: HashSet::new(),
            dragging_layer: None,
            renaming_page: None,
            page_name_buf: String::new(),
            pen_draft: None,
            text_engine: TextEngine::new(),
            font_families: None,
            editing_text: None,
            text_edit_buf: String::new(),
            text_edit_focus: false,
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
        let active = self.doc.active_page;
        self.selected
            .retain(|id| active.is_some_and(|p| self.doc.is_on_page(p, *id)));
    }

    fn unlocked_selected(&self) -> Vec<NodeId> {
        self.selected
            .iter()
            .copied()
            .filter(|id| self.doc.nodes.get(*id).is_some_and(|n| !n.locked))
            .collect()
    }

    fn set_tool(&mut self, tool: Tool) {
        if self.editing_text.is_some() {
            self.commit_text_edit();
        }
        if self.tool == Tool::Pen && tool != Tool::Pen {
            self.pen_draft = None;
            if matches!(self.drag, DragState::PenHandle) {
                self.drag = DragState::None;
            }
        }
        self.tool = tool;
    }

    fn ensure_font_families(&mut self) -> &[String] {
        if self.font_families.is_none() {
            let mut list = self.text_engine.available_families();
            if let Some(pos) = list
                .iter()
                .position(|f| f.eq_ignore_ascii_case(DEFAULT_FONT_FAMILY))
            {
                let inter = list.remove(pos);
                list.insert(0, inter);
            } else {
                list.insert(0, DEFAULT_FONT_FAMILY.to_string());
            }
            self.font_families = Some(list);
        }
        self.font_families.as_deref().unwrap_or(&[])
    }

    fn measure_text_bounds(
        &mut self,
        node: &Node,
        content: &str,
        style: &TextStyle,
    ) -> Option<Rect> {
        let b = node.bounds.normalized();
        let max_width = match style.resize_mode {
            TextResizeMode::AutoWidth => None,
            TextResizeMode::AutoHeight => Some(b.w),
            TextResizeMode::Fixed => return None,
        };
        let req = TextLayoutRequest {
            text: content,
            font_family: &style.font_family,
            font_size: style.font_size,
            font_weight: style.font_weight,
            italic: style.italic,
            line_height: style.line_height,
            letter_spacing: style.letter_spacing,
            align: map_text_align(style.align),
            max_width,
        };
        let (w, h) = self.text_engine.measure_text(&req);
        let min_h = style
            .line_height
            .unwrap_or(style.font_size * 1.2)
            .max(style.font_size);
        match style.resize_mode {
            TextResizeMode::AutoWidth => Some(Rect::new(b.x, b.y, w.max(8.0), h.max(min_h))),
            TextResizeMode::AutoHeight => Some(Rect::new(b.x, b.y, b.w.max(8.0), h.max(min_h))),
            TextResizeMode::Fixed => None,
        }
    }

    fn begin_text_edit(&mut self, id: NodeId) {
        if self.editing_text == Some(id) {
            return;
        }
        if self.editing_text.is_some() {
            self.commit_text_edit();
        }
        let Some(node) = self.doc.nodes.get(id) else {
            return;
        };
        if node.locked {
            return;
        }
        if let NodeKind::Text { content, .. } = &node.kind {
            self.text_edit_buf = content.clone();
            self.editing_text = Some(id);
            self.text_edit_focus = true;
            self.select_only(id);
            self.tool = Tool::Select;
            self.status = "Editing text · Enter newline · Ctrl+Enter/Esc commit".to_string();
        }
    }

    fn commit_text_edit(&mut self) {
        let Some(id) = self.editing_text.take() else {
            return;
        };
        self.text_edit_focus = false;
        let new_content = std::mem::take(&mut self.text_edit_buf);
        let Some(node) = self.doc.nodes.get(id).cloned() else {
            return;
        };
        if new_content.trim().is_empty() {
            if self
                .bus
                .execute(
                    &mut self.doc,
                    "Delete Empty Text",
                    Command::DeleteNode { id },
                )
                .is_ok()
            {
                self.prune_selection();
                self.status = "Removed empty text layer".to_string();
            }
            return;
        }
        let NodeKind::Text {
            font_family,
            font_size,
            font_weight,
            italic,
            line_height,
            letter_spacing,
            align,
            resize_mode,
            ..
        } = &node.kind
        else {
            return;
        };
        let style = TextStyle {
            font_family: font_family.clone(),
            font_size: *font_size,
            font_weight: *font_weight,
            italic: *italic,
            line_height: *line_height,
            letter_spacing: *letter_spacing,
            align: *align,
            resize_mode: *resize_mode,
        };
        let mut cmds = vec![Command::SetTextContent {
            id,
            content: new_content.clone(),
        }];
        if let Some(new_bounds) = self.measure_text_bounds(&node, &new_content, &style)
            && new_bounds != node.bounds
        {
            cmds.push(Command::SetBounds {
                id,
                bounds: new_bounds,
            });
        }
        let _ = self.bus.execute_batch(&mut self.doc, "Edit Text", cmds);
        self.status = format!("Updated {}", node.name);
    }

    fn apply_text_style(&mut self, id: NodeId, style: TextStyle) {
        let Some(node) = self.doc.nodes.get(id).cloned() else {
            return;
        };
        if node.locked {
            return;
        }
        let NodeKind::Text { content, .. } = &node.kind else {
            return;
        };
        let mut cmds = vec![Command::SetTextStyle {
            id,
            style: style.clone(),
        }];
        if let Some(new_bounds) = self.measure_text_bounds(&node, content, &style)
            && new_bounds != node.bounds
        {
            cmds.push(Command::SetBounds {
                id,
                bounds: new_bounds,
            });
        }
        let _ = self.bus.execute_batch(&mut self.doc, "Style Text", cmds);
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
        let unlocked = self.unlocked_selected();
        if unlocked.is_empty() {
            return;
        }
        // Only send top-most selected ancestors because DeleteNode deletes full subtrees.
        let ids: Vec<NodeId> = unlocked
            .iter()
            .copied()
            .filter(|&id| {
                !unlocked
                    .iter()
                    .any(|&other| other != id && self.doc.is_ancestor(other, id))
            })
            .collect();
        let count = ids.len();
        let cmds = ids
            .iter()
            .copied()
            .map(|id| Command::DeleteNode { id })
            .collect();
        let label = if count == 1 {
            "Delete".to_string()
        } else {
            format!("Delete {count} layers")
        };
        if self.bus.execute_batch(&mut self.doc, label, cmds).is_ok() {
            self.prune_selection();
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

    fn group_selected(&mut self) {
        let ids = self.unlocked_selected();
        if ids.is_empty() {
            return;
        }
        if let Ok(Some(group_id)) =
            self.bus
                .execute(&mut self.doc, "Group", Command::GroupNodes { ids })
        {
            self.select_only(group_id);
            self.status = "Grouped selection".to_string();
        }
    }

    fn ungroup_selected(&mut self) {
        let ids = self.unlocked_selected();
        if ids.is_empty() {
            return;
        }
        let mut promoted = Vec::new();
        for &id in &ids {
            if let Some(node) = self.doc.nodes.get(id)
                && matches!(node.kind, NodeKind::Group | NodeKind::Frame { .. })
            {
                promoted.extend(node.children.iter().copied());
            }
        }
        if self
            .bus
            .execute(&mut self.doc, "Ungroup", Command::UngroupNodes { ids })
            .is_ok()
        {
            self.selected = promoted
                .into_iter()
                .filter(|id| self.doc.nodes.contains_key(*id))
                .collect();
            self.status = "Ungrouped selection".to_string();
        }
    }

    fn expand_with_descendants(
        &self,
        ids: Vec<NodeId>,
        include_frame_children: bool,
    ) -> Vec<NodeId> {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        for id in ids {
            if seen.insert(id) {
                out.push(id);
            }
            let expand = self.doc.nodes.get(id).is_some_and(|n| {
                matches!(n.kind, NodeKind::Group)
                    || (include_frame_children && matches!(n.kind, NodeKind::Frame { .. }))
            });
            if expand {
                for desc in self.doc.descendants(id) {
                    if self.doc.nodes.get(desc).is_some_and(|n| !n.locked) && seen.insert(desc) {
                        out.push(desc);
                    }
                }
            }
        }
        out
    }

    fn append_ancestor_group_refit_cmds(&self, ids: &[NodeId], cmds: &mut Vec<Command>) {
        // Compute updated group bounds using current live node bounds before restoring originals.
        let mut to_visit: Vec<NodeId> = ids
            .iter()
            .filter_map(|id| self.doc.nodes.get(*id).and_then(|n| n.parent))
            .collect();
        let mut seen = HashSet::new();
        while let Some(gid) = to_visit.pop() {
            if !seen.insert(gid) {
                continue;
            }
            let Some(node) = self.doc.nodes.get(gid) else {
                continue;
            };
            if let Some(parent) = node.parent {
                to_visit.push(parent);
            }
            if matches!(node.kind, NodeKind::Group)
                && let Some(gb) = self.doc.group_bounds(gid)
                && !ids.contains(&gid)
            {
                cmds.push(Command::SetBounds {
                    id: gid,
                    bounds: gb,
                });
            }
        }
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        let wants_kb = ctx.egui_wants_keyboard_input();
        let (
            palette,
            undo,
            redo,
            group,
            ungroup,
            select_all,
            key_v,
            key_f,
            key_r,
            key_o,
            key_l,
            key_shift_l,
            key_p,
            key_t,
            key_h,
            key_enter,
            key_esc,
            key_del,
        ) = ctx.input(|i| {
            let cmd = i.modifiers.command;
            let shift = i.modifiers.shift;
            (
                cmd && i.key_pressed(egui::Key::Slash),
                cmd && !shift && i.key_pressed(egui::Key::Z),
                cmd && shift && i.key_pressed(egui::Key::Z),
                cmd && !shift && i.key_pressed(egui::Key::G),
                cmd && shift && i.key_pressed(egui::Key::G),
                cmd && i.key_pressed(egui::Key::A),
                i.key_pressed(egui::Key::V),
                i.key_pressed(egui::Key::F),
                i.key_pressed(egui::Key::R),
                i.key_pressed(egui::Key::O),
                !shift && i.key_pressed(egui::Key::L),
                shift && i.key_pressed(egui::Key::L),
                i.key_pressed(egui::Key::P),
                i.key_pressed(egui::Key::T),
                i.key_pressed(egui::Key::H),
                i.key_pressed(egui::Key::Enter),
                i.key_pressed(egui::Key::Escape),
                i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace),
            )
        });

        if palette {
            self.palette_open = !self.palette_open;
            self.palette_query.clear();
        }
        if redo {
            self.do_redo();
        } else if undo {
            self.do_undo();
        }
        if !wants_kb {
            if ungroup {
                self.ungroup_selected();
            } else if group {
                self.group_selected();
            } else if select_all {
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
            } else if key_v {
                self.set_tool(Tool::Select);
            } else if key_f {
                self.set_tool(Tool::Frame);
            } else if key_r {
                self.set_tool(Tool::Rect);
            } else if key_o {
                self.set_tool(Tool::Ellipse);
            } else if key_shift_l {
                self.set_tool(Tool::Arrow);
            } else if key_l {
                self.set_tool(Tool::Line);
            } else if key_p {
                self.set_tool(Tool::Pen);
            } else if key_t {
                self.set_tool(Tool::Text);
            } else if key_h {
                self.set_tool(Tool::Hand);
            } else if key_enter && self.pen_draft.is_some() {
                self.commit_pen_draft();
            } else if key_enter && self.editing_text.is_none() && self.selected.len() == 1 {
                let sel_id = self.selected[0];
                if self
                    .doc
                    .nodes
                    .get(sel_id)
                    .is_some_and(|n| matches!(n.kind, NodeKind::Text { .. }) && !n.locked)
                {
                    self.begin_text_edit(sel_id);
                }
            } else if key_esc {
                if self.pen_draft.take().is_some() {
                    self.drag = DragState::None;
                    self.tool = Tool::Select;
                    self.status = "Cancelled Pen path".to_string();
                } else {
                    self.selected.clear();
                }
            } else if key_del {
                self.delete_selected();
            }
        }
    }

    fn do_undo(&mut self) {
        if self.editing_text.is_some() {
            self.commit_text_edit();
        }
        if let Ok(label) = self.bus.undo(&mut self.doc) {
            self.prune_selection();
            self.status = format!("Undo: {label}");
        }
    }

    fn do_redo(&mut self) {
        if self.editing_text.is_some() {
            self.commit_text_edit();
        }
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
            } else if self.tool == Tool::Text {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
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
                        // Groups scale their descendants; Frames keep children pinned in place.
                        let expanded = self.expand_with_descendants(unlocked_ids, false);
                        let items: Vec<(NodeId, Rect)> = expanded
                            .into_iter()
                            .filter_map(|id| self.doc.nodes.get(id).map(|n| (id, n.bounds)))
                            .collect();
                        self.drag = DragState::Resize {
                            handle,
                            orig_group: group,
                            items,
                            start_wx: wx,
                            start_wy: wy,
                        };
                    }
                } else if let Some(id) =
                    self.doc
                        .hit_test_mode(wx, wy, ui.ctx().input(|i| i.modifiers.command))
                {
                    if !self.is_selected(id) {
                        if shift {
                            self.toggle_select(id);
                        } else {
                            self.select_only(id);
                        }
                    }
                    let expanded = self.expand_with_descendants(self.unlocked_selected(), true);
                    let items: Vec<(NodeId, Rect)> = expanded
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

        // Double click text layer to enter inline editor
        if resp.double_clicked()
            && self.tool == Tool::Select
            && let Some(pos) = resp.interact_pointer_pos()
        {
            let (wx, wy) = self
                .camera
                .screen_to_world((pos.x - rect.min.x) * ppp, (pos.y - rect.min.y) * ppp);
            let deep = ui.ctx().input(|i| i.modifiers.command);
            if let Some(id) = self.doc.hit_test_mode(wx, wy, deep)
                && self
                    .doc
                    .nodes
                    .get(id)
                    .is_some_and(|n| matches!(n.kind, NodeKind::Text { .. }) && !n.locked)
            {
                self.begin_text_edit(id);
            }
        }

        // Single click interaction (select / shift-select / Pen point placement / Text create)
        if resp.clicked()
            && !matches!(self.drag, DragState::PenHandle)
            && let Some(pos) = resp.interact_pointer_pos()
        {
            let (wx, wy) = self
                .camera
                .screen_to_world((pos.x - rect.min.x) * ppp, (pos.y - rect.min.y) * ppp);
            match self.tool {
                Tool::Select => {
                    let deep = ui.ctx().input(|i| i.modifiers.command);
                    if let Some(id) = self.doc.hit_test_mode(wx, wy, deep) {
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
                Tool::Text => {
                    let style = TextStyle {
                        font_size: 18.0,
                        ..TextStyle::default()
                    };
                    let mut node = Tool::build_text_node(
                        Rect::new(wx, wy, 48.0, 24.0),
                        self.doc.nodes.len(),
                        TextResizeMode::AutoWidth,
                    );
                    if let Some(bounds) = self.measure_text_bounds(&node, "Text", &style) {
                        node.bounds = bounds;
                    }
                    let name = node.name.clone();
                    if let Ok(Some(id)) = self.bus.execute(
                        &mut self.doc,
                        format!("Create {name}"),
                        Command::CreateNode { node },
                    ) {
                        self.begin_text_edit(id);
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
                    let moved_ids: Vec<NodeId> = items.iter().map(|(id, _)| *id).collect();
                    let mut group_refit_cmds = Vec::new();
                    self.append_ancestor_group_refit_cmds(&moved_ids, &mut group_refit_cmds);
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
                    cmds.extend(group_refit_cmds);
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
                DragState::Resize { handle, items, .. } => {
                    let mut cmds = Vec::with_capacity(items.len());
                    let mut first_resized = None;
                    let layer_count = items.len();
                    let resized_ids: Vec<NodeId> = items.iter().map(|(id, _)| *id).collect();
                    let horizontal_resize =
                        !matches!(handle, ResizeHandle::North | ResizeHandle::South);

                    // If horizontally resizing a single AutoWidth text layer, switch to AutoHeight
                    // and measure wrapped height at the dragged width before computing group refits.
                    let mut auto_height_switch: Option<(NodeId, TextStyle, Rect)> = None;
                    if layer_count == 1
                        && horizontal_resize
                        && let Some((id, _)) = items.first()
                        && let Some(node) = self.doc.nodes.get(*id).cloned()
                        && let NodeKind::Text {
                            content,
                            font_family,
                            font_size,
                            font_weight,
                            italic,
                            line_height,
                            letter_spacing,
                            align,
                            resize_mode: TextResizeMode::AutoWidth,
                        } = &node.kind
                    {
                        let style = TextStyle {
                            font_family: font_family.clone(),
                            font_size: *font_size,
                            font_weight: *font_weight,
                            italic: *italic,
                            line_height: *line_height,
                            letter_spacing: *letter_spacing,
                            align: *align,
                            resize_mode: TextResizeMode::AutoHeight,
                        };
                        let measured = self
                            .measure_text_bounds(&node, content, &style)
                            .unwrap_or(node.bounds);
                        if let Some(n) = self.doc.nodes.get_mut(*id) {
                            n.bounds = measured;
                        }
                        auto_height_switch = Some((*id, style, measured));
                    }

                    let mut group_refit_cmds = Vec::new();
                    self.append_ancestor_group_refit_cmds(&resized_ids, &mut group_refit_cmds);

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
                    if let Some((id, style, _)) = auto_height_switch {
                        cmds.push(Command::SetTextStyle { id, style });
                    }
                    cmds.extend(group_refit_cmds);
                    let label = if layer_count == 1 {
                        "Resize".to_string()
                    } else {
                        format!("Resize {layer_count} layers")
                    };
                    if layer_count > 0 && self.bus.execute_batch(&mut self.doc, label, cmds).is_ok()
                    {
                        self.status = if layer_count == 1
                            && let Some(id) = first_resized
                            && let Some(node) = self.doc.nodes.get(id)
                        {
                            format!("Resized {}", node.name)
                        } else {
                            format!("Resized {layer_count} layers")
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
                    } else if tool == Tool::Text {
                        let x = start_wx.min(cur_wx);
                        let y = start_wy.min(cur_wy);
                        let raw_w = (cur_wx - start_wx).abs();
                        let raw_h = (cur_wy - start_wy).abs();
                        let mode = if raw_w >= 12.0 {
                            TextResizeMode::AutoHeight
                        } else {
                            TextResizeMode::AutoWidth
                        };
                        let mut node = Tool::build_text_node(
                            Rect::new(x, y, raw_w.max(48.0), raw_h.max(24.0)),
                            self.doc.nodes.len(),
                            mode,
                        );
                        if mode == TextResizeMode::AutoWidth {
                            let style = TextStyle {
                                font_size: 18.0,
                                ..TextStyle::default()
                            };
                            if let Some(b) = self.measure_text_bounds(&node, "Text", &style) {
                                node.bounds = b;
                            }
                        }
                        Some(node)
                    } else {
                        let x = start_wx.min(cur_wx);
                        let y = start_wy.min(cur_wy);
                        let w = (cur_wx - start_wx).abs().max(24.0);
                        let h = (cur_wy - start_wy).abs().max(24.0);
                        tool.build_node(Rect::new(x, y, w, h), self.doc.nodes.len())
                    };
                    if let Some(node) = built {
                        let is_text = matches!(node.kind, NodeKind::Text { .. });
                        let name = node.name.clone();
                        if let Ok(Some(id)) = self.bus.execute(
                            &mut self.doc,
                            format!("Create {name}"),
                            Command::CreateNode { node },
                        ) {
                            if is_text {
                                self.begin_text_edit(id);
                            } else {
                                self.select_only(id);
                                self.tool = Tool::Select;
                                self.status = format!("Created {name}");
                            }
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
            editing_text: self.editing_text,
        };
        let _ = self.bus.take_dirty();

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

        // Positioned inline egui::TextEdit overlay with native Windows & Web IME support
        if let Some(edit_id) = self.editing_text {
            let text_meta = self.doc.nodes.get(edit_id).and_then(|n| {
                if let NodeKind::Text {
                    font_size,
                    font_weight,
                    italic,
                    line_height,
                    letter_spacing,
                    align,
                    resize_mode,
                    ..
                } = &n.kind
                {
                    let c = n.fill.unwrap_or(Color::WHITE).to_srgb_u8();
                    let alpha = (f32::from(c[3]) * n.opacity.clamp(0.0, 1.0)).round() as u8;
                    Some((
                        n.bounds.normalized(),
                        *font_size,
                        *font_weight,
                        *italic,
                        *line_height,
                        *letter_spacing,
                        *align,
                        *resize_mode,
                        egui::Color32::from_rgba_unmultiplied(c[0], c[1], c[2], alpha),
                    ))
                } else {
                    None
                }
            });
            if let Some((
                b,
                font_size,
                font_weight,
                italic,
                line_height,
                letter_spacing,
                align,
                resize_mode,
                color,
            )) = text_meta
            {
                let scale = self.camera.zoom / ppp;
                let (sx, sy) = self.camera.world_to_screen(b.x, b.y);
                let pos = egui::pos2(rect.min.x + sx / ppp, rect.min.y + sy / ppp);
                let box_w = (b.w * scale).max(16.0);
                let px_size = (font_size * scale).max(8.0);
                let lh_px = line_height.map(|lh| (lh * scale).max(px_size));
                let tracking_px = letter_spacing * scale;
                let egui_family = if font_weight >= 600.0 {
                    egui::FontFamily::Name("vekta_inter_bold".into())
                } else {
                    egui::FontFamily::Name("vekta_inter".into())
                };
                let font_id = egui::FontId::new(px_size, egui_family);
                let halign = match align {
                    TextAlign::Center => egui::Align::Center,
                    TextAlign::Right => egui::Align::Max,
                    TextAlign::Left | TextAlign::Justified => egui::Align::Min,
                };
                let mut layouter = |ui: &egui::Ui, buf: &dyn egui::TextBuffer, wrap_width: f32| {
                    let mut job = egui::text::LayoutJob::single_section(
                        buf.as_str().to_owned(),
                        egui::TextFormat {
                            font_id: font_id.clone(),
                            color,
                            italics: italic,
                            extra_letter_spacing: tracking_px,
                            line_height: lh_px,
                            ..Default::default()
                        },
                    );
                    job.wrap.max_width = if matches!(resize_mode, TextResizeMode::AutoWidth) {
                        f32::INFINITY
                    } else {
                        wrap_width
                    };
                    job.halign = halign;
                    ui.fonts_mut(|f| f.layout_job(job))
                };
                let mut should_commit = false;
                let area_resp = egui::Area::new(egui::Id::unique("vekta_inline_text_editor"))
                    .fixed_pos(pos)
                    .order(egui::Order::Foreground)
                    .show(ui.ctx(), |ui| {
                        let desired_w = match resize_mode {
                            TextResizeMode::AutoWidth => match align {
                                TextAlign::Center | TextAlign::Right => box_w,
                                TextAlign::Left | TextAlign::Justified => box_w.max(40.0),
                            },
                            TextResizeMode::AutoHeight | TextResizeMode::Fixed => box_w,
                        };
                        let frame = egui::Frame::NONE.stroke(egui::Stroke::new(
                            1.0,
                            egui::Color32::from_rgb(99, 102, 241),
                        ));
                        let inner = frame.show(ui, |ui| {
                            let edit = egui::TextEdit::multiline(&mut self.text_edit_buf)
                                .frame(egui::Frame::NONE)
                                .layouter(&mut layouter)
                                .align(egui::Align2([halign, egui::Align::TOP]))
                                .desired_width(desired_w)
                                .desired_rows(1);
                            let resp = ui.add(edit);
                            if self.text_edit_focus {
                                resp.request_focus();
                                self.text_edit_focus = false;
                            }
                            let (ctrl_enter, escape) = ui.ctx().input(|i| {
                                (
                                    i.modifiers.command && i.key_pressed(egui::Key::Enter),
                                    i.key_pressed(egui::Key::Escape),
                                )
                            });
                            if ctrl_enter || escape {
                                should_commit = true;
                            }
                            resp
                        });
                        inner.inner
                    });
                let edit_resp = area_resp.inner;
                if edit_resp.lost_focus() && !self.text_edit_focus {
                    should_commit = true;
                }
                if should_commit {
                    self.commit_text_edit();
                }
            } else {
                self.editing_text = None;
            }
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
                    (Tool::Text, "tool.text"),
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

        // Left Pages + Layers Panel (virtualized via show_rows)
        egui::Panel::left("layers")
            .default_size(240.0)
            .show(ui, |ui| {
                // Pages section
                ui.horizontal(|ui| {
                    ui.heading("Pages");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("+").on_hover_text("New Page").clicked() {
                            let name = format!("Page {}", self.doc.page_order.len() + 1);
                            if self
                                .bus
                                .execute(&mut self.doc, "New Page", Command::CreatePage { name })
                                .is_ok()
                            {
                                self.selected.clear();
                                self.pen_draft = None;
                                self.drag = DragState::None;
                                self.status = "Created page".to_string();
                            }
                        }
                    });
                });
                let page_ids = self.doc.page_order.clone();
                let can_delete_page = page_ids.len() > 1;
                for pid in page_ids {
                    let Some(page) = self.doc.pages.get(pid) else {
                        continue;
                    };
                    let is_active = self.doc.active_page == Some(pid);
                    let page_name = page.name.clone();
                    ui.horizontal(|ui| {
                        if self.renaming_page == Some(pid) {
                            let resp = ui.text_edit_singleline(&mut self.page_name_buf);
                            if resp.lost_focus() {
                                let new_name = self.page_name_buf.trim().to_string();
                                if !new_name.is_empty() {
                                    let _ = self.bus.execute(
                                        &mut self.doc,
                                        "Rename Page",
                                        Command::RenamePage {
                                            id: pid,
                                            name: new_name,
                                        },
                                    );
                                }
                                self.renaming_page = None;
                            }
                        } else {
                            let lbl = ui.selectable_label(is_active, &page_name);
                            if lbl.clicked() && !is_active {
                                let _ = self.bus.execute(
                                    &mut self.doc,
                                    "Switch Page",
                                    Command::SwitchPage { id: pid },
                                );
                                self.selected.clear();
                                self.pen_draft = None;
                                self.drag = DragState::None;
                            }
                            if lbl.double_clicked() {
                                self.renaming_page = Some(pid);
                                self.page_name_buf = page_name;
                            }
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let was_active = self.doc.active_page == Some(pid);
                            if can_delete_page
                                && ui.small_button("×").on_hover_text("Delete Page").clicked()
                                && self
                                    .bus
                                    .execute(
                                        &mut self.doc,
                                        "Delete Page",
                                        Command::DeletePage { id: pid },
                                    )
                                    .is_ok()
                            {
                                if was_active {
                                    self.selected.clear();
                                    self.pen_draft = None;
                                    self.drag = DragState::None;
                                }
                                self.status = "Deleted page".to_string();
                            }
                        });
                    });
                }
                ui.separator();

                // Layers tree section
                ui.horizontal(|ui| {
                    ui.heading(tr("panel.layers"));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if !self.selected.is_empty()
                            && ui
                                .small_button("G")
                                .on_hover_text("Group (Ctrl+G)")
                                .clicked()
                        {
                            self.group_selected();
                        }
                    });
                });
                ui.text_edit_singleline(&mut self.layer_filter);
                ui.separator();

                let filter = self.layer_filter.to_lowercase();
                let all_rows = self
                    .doc
                    .active_page
                    .map(|p| self.doc.page_layer_rows(p, &self.collapsed_layers))
                    .unwrap_or_default();
                let rows: Vec<(NodeId, usize, bool)> = all_rows
                    .into_iter()
                    .filter(|(id, _, _)| {
                        self.doc.nodes.get(*id).is_some_and(|n| {
                            filter.is_empty() || n.name.to_lowercase().contains(&filter)
                        })
                    })
                    .collect();
                let shift = ui.ctx().input(|i| i.modifiers.shift);
                let pointer_pos = ui.ctx().pointer_interact_pos();
                let pointer_released = ui.ctx().input(|i| i.pointer.any_released());
                let mut pending_reparent: Option<(NodeId, Option<NodeId>, usize)> = None;

                egui::ScrollArea::vertical().show_rows(ui, 22.0, rows.len(), |ui, range| {
                    for pos in range {
                        let (id, depth, has_children) = rows[pos];
                        let Some(node) = self.doc.nodes.get(id) else {
                            continue;
                        };
                        let name = node.name.clone();
                        let kind_is_container =
                            matches!(node.kind, NodeKind::Frame { .. } | NodeKind::Group);
                        let badge = match node.kind {
                            NodeKind::Frame { .. } => "F ",
                            NodeKind::Group => "G ",
                            NodeKind::Text { .. } => "T ",
                            _ => "",
                        };
                        let parent_opt = node.parent;
                        let mut vis = node.visible;
                        let mut locked = node.locked;

                        let row_resp = ui.horizontal(|ui| {
                            if depth > 0 {
                                ui.add_space(depth as f32 * 14.0);
                            }
                            if has_children {
                                let is_collapsed = self.collapsed_layers.contains(&id);
                                let glyph = if is_collapsed { "▸" } else { "▾" };
                                if ui.small_button(glyph).clicked() {
                                    if is_collapsed {
                                        self.collapsed_layers.remove(&id);
                                    } else {
                                        self.collapsed_layers.insert(id);
                                    }
                                }
                            } else {
                                ui.add_space(16.0);
                            }
                            let label_resp = ui.add(
                                egui::Button::selectable(
                                    self.is_selected(id),
                                    format!("{badge}{name}"),
                                )
                                .sense(egui::Sense::click_and_drag()),
                            );
                            if label_resp.drag_started() && !locked {
                                self.dragging_layer = Some(id);
                            }
                            if label_resp.clicked() {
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

                        // Drop target highlight + reparent trigger
                        if let Some(dragged) = self.dragging_layer
                            && dragged != id
                            && let Some(ppos) = pointer_pos
                            && row_resp.response.rect.contains(ppos)
                        {
                            let r = row_resp.response.rect;
                            let rel_y = (ppos.y - r.top()) / r.height().max(1.0);
                            let painter = ui.painter();
                            let into_container = kind_is_container && rel_y > 0.25 && rel_y < 0.75;
                            if into_container {
                                painter.rect_stroke(
                                    r,
                                    2.0,
                                    egui::Stroke::new(1.5, egui::Color32::from_rgb(99, 102, 241)),
                                    egui::StrokeKind::Inside,
                                );
                                if pointer_released {
                                    let idx = self.doc.nodes[id].children.len();
                                    pending_reparent = Some((dragged, Some(id), idx));
                                }
                            } else {
                                let line_y = if rel_y <= 0.5 { r.top() } else { r.bottom() };
                                painter.line_segment(
                                    [egui::pos2(r.left(), line_y), egui::pos2(r.right(), line_y)],
                                    egui::Stroke::new(2.0, egui::Color32::from_rgb(99, 102, 241)),
                                );
                                if pointer_released {
                                    let sib_idx = match parent_opt {
                                        None => self
                                            .doc
                                            .active_roots()
                                            .iter()
                                            .position(|&x| x == id)
                                            .unwrap_or(0),
                                        Some(p) => self.doc.nodes[p]
                                            .children
                                            .iter()
                                            .position(|&x| x == id)
                                            .unwrap_or(0),
                                    };
                                    // Tree displays front-to-back (reversed), so dropping above = +1 index.
                                    let target_idx =
                                        if rel_y <= 0.5 { sib_idx + 1 } else { sib_idx };
                                    pending_reparent = Some((dragged, parent_opt, target_idx));
                                }
                            }
                        }
                    }
                });

                if let Some((dragged, new_parent, idx)) = pending_reparent {
                    if self.doc.nodes.get(dragged).is_some_and(|n| !n.locked)
                        && self
                            .bus
                            .execute(
                                &mut self.doc,
                                "Reorder Layer",
                                Command::ReparentNode {
                                    id: dragged,
                                    new_parent,
                                    index: idx,
                                },
                            )
                            .is_ok()
                    {
                        self.status = "Reordered layer".to_string();
                    }
                    self.dragging_layer = None;
                } else if pointer_released && self.dragging_layer.is_some() {
                    self.dragging_layer = None;
                }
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
                    let is_container =
                        matches!(shape_kind, NodeKind::Group | NodeKind::Frame { .. });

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
                                let orig = self.doc.nodes[id].bounds;
                                let mut cmds = vec![Command::SetBounds { id, bounds: b }];
                                match self.doc.nodes[id].kind {
                                    NodeKind::Group => {
                                        for desc in self.doc.descendants(id) {
                                            if let Some(dn) = self.doc.nodes.get(desc)
                                                && !dn.locked
                                            {
                                                cmds.push(Command::SetBounds {
                                                    id: desc,
                                                    bounds: scale_rect_within(dn.bounds, orig, b),
                                                });
                                            }
                                        }
                                    }
                                    NodeKind::Frame { .. } => {
                                        let dx = b.x - orig.x;
                                        let dy = b.y - orig.y;
                                        if dx.abs() > f32::EPSILON || dy.abs() > f32::EPSILON {
                                            for desc in self.doc.descendants(id) {
                                                if let Some(dn) = self.doc.nodes.get(desc)
                                                    && !dn.locked
                                                {
                                                    cmds.push(Command::SetBounds {
                                                        id: desc,
                                                        bounds: Rect::new(
                                                            dn.bounds.x + dx,
                                                            dn.bounds.y + dy,
                                                            dn.bounds.w,
                                                            dn.bounds.h,
                                                        ),
                                                    });
                                                }
                                            }
                                        }
                                    }
                                    _ => {}
                                }
                                let _ = self.bus.execute_batch(
                                    &mut self.doc,
                                    "Resize/Move",
                                    cmds,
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
                                NodeKind::Frame { mut clip_content } => {
                                    if ui
                                        .checkbox(&mut clip_content, "Clip content")
                                        .changed()
                                    {
                                        let _ = self.bus.execute(
                                            &mut self.doc,
                                            "Toggle Clip Content",
                                            Command::SetClipContent { id, clip_content },
                                        );
                                    }
                                }
                                NodeKind::Group => {
                                    ui.label("Group container (moves & scales children together).");
                                }
                                NodeKind::Text {
                                    content,
                                    font_family,
                                    font_size,
                                    font_weight,
                                    italic,
                                    line_height,
                                    letter_spacing,
                                    align,
                                    resize_mode,
                                } => {
                                    let is_locked = self
                                        .doc
                                        .nodes
                                        .get(id)
                                        .is_some_and(|n| n.locked);
                                    let mut style = TextStyle {
                                        font_family,
                                        font_size,
                                        font_weight,
                                        italic,
                                        line_height,
                                        letter_spacing,
                                        align,
                                        resize_mode,
                                    };
                                    let mut style_changed = false;
                                    let is_missing = self
                                        .text_engine
                                        .is_font_missing(&style.font_family);
                                    let families = self.ensure_font_families().to_vec();
                                    let mut open_editor = false;
                                    ui.add_enabled_ui(!is_locked, |ui| {
                                        if is_missing {
                                            ui.horizontal(|ui| {
                                                ui.colored_label(
                                                    egui::Color32::from_rgb(245, 158, 11),
                                                    "Missing font (using Inter)",
                                                );
                                                if ui.small_button("Use Inter").clicked() {
                                                    style.font_family =
                                                        DEFAULT_FONT_FAMILY.to_string();
                                                    style_changed = true;
                                                }
                                            });
                                        }
                                        egui::ComboBox::from_label("Font")
                                            .selected_text(&style.font_family)
                                            .show_ui(ui, |ui| {
                                                for fam in &families {
                                                    if ui
                                                        .selectable_value(
                                                            &mut style.font_family,
                                                            fam.clone(),
                                                            fam,
                                                        )
                                                        .changed()
                                                    {
                                                        style_changed = true;
                                                    }
                                                }
                                            });
                                        ui.horizontal(|ui| {
                                            ui.label("Size");
                                            style_changed |= ui
                                                .add(
                                                    egui::DragValue::new(&mut style.font_size)
                                                        .range(1.0..=1024.0)
                                                        .speed(0.5),
                                                )
                                                .changed();
                                            style_changed |=
                                                ui.checkbox(&mut style.italic, "Italic").changed();
                                        });
                                        ui.horizontal(|ui| {
                                            ui.label("Weight");
                                            style_changed |= ui
                                                .add(
                                                    egui::Slider::new(
                                                        &mut style.font_weight,
                                                        100.0..=900.0,
                                                    )
                                                    .step_by(100.0),
                                                )
                                                .changed();
                                        });
                                        let mut auto_lh = style.line_height.is_none();
                                        ui.horizontal(|ui| {
                                            ui.label("Line H");
                                            if ui.checkbox(&mut auto_lh, "Auto").changed() {
                                                style.line_height = if auto_lh {
                                                    None
                                                } else {
                                                    Some((style.font_size * 1.25).round())
                                                };
                                                style_changed = true;
                                            }
                                            if let Some(mut lh) = style.line_height
                                                && ui
                                                    .add(
                                                        egui::DragValue::new(&mut lh)
                                                            .range(1.0..=4096.0)
                                                            .speed(0.5),
                                                    )
                                                    .changed()
                                            {
                                                style.line_height = Some(lh);
                                                style_changed = true;
                                            }
                                        });
                                        ui.horizontal(|ui| {
                                            ui.label("Tracking");
                                            style_changed |= ui
                                                .add(
                                                    egui::DragValue::new(&mut style.letter_spacing)
                                                        .range(-50.0..=100.0)
                                                        .speed(0.2),
                                                )
                                                .changed();
                                        });
                                        ui.horizontal(|ui| {
                                            ui.label("Align");
                                            for (val, lbl) in [
                                                (TextAlign::Left, "L"),
                                                (TextAlign::Center, "C"),
                                                (TextAlign::Right, "R"),
                                                (TextAlign::Justified, "J"),
                                            ] {
                                                if ui
                                                    .selectable_label(style.align == val, lbl)
                                                    .clicked()
                                                {
                                                    style.align = val;
                                                    style_changed = true;
                                                }
                                            }
                                        });
                                        ui.horizontal(|ui| {
                                            ui.label("Box");
                                            for (val, lbl) in [
                                                (TextResizeMode::AutoWidth, "Auto W"),
                                                (TextResizeMode::AutoHeight, "Auto H"),
                                                (TextResizeMode::Fixed, "Fixed"),
                                            ] {
                                                if ui
                                                    .selectable_label(style.resize_mode == val, lbl)
                                                    .clicked()
                                                {
                                                    style.resize_mode = val;
                                                    style_changed = true;
                                                }
                                            }
                                        });
                                        let preview_chars = content.chars().count();
                                        ui.horizontal(|ui| {
                                            ui.label(format!("{preview_chars} chars"));
                                            if ui.button("Edit Text").clicked() {
                                                open_editor = true;
                                            }
                                        });
                                    });
                                    if open_editor {
                                        self.begin_text_edit(id);
                                    }
                                    if style_changed && !is_locked {
                                        self.apply_text_style(id, style);
                                    }
                                }
                                _ => {}
                            }
                        });
                    ui.separator();
                    if is_container && ui.button("Ungroup (Ctrl+Shift+G)").clicked() {
                        self.ungroup_selected();
                    }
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
                    if ui.button("Group (Ctrl+G)").clicked() {
                        self.group_selected();
                    }
                    if ui.button(format!("Delete {count} layers")).clicked() {
                        self.delete_selected();
                    }
                } else {
                    if let Some(pid) = self.doc.active_page
                        && let Some(page) = self.doc.pages.get(pid)
                    {
                        ui.strong(format!("Page: {}", page.name));
                        let bg_u8 = page.background.to_srgb_u8();
                        let mut bg_rgba = [
                            f32::from(bg_u8[0]) / 255.0,
                            f32::from(bg_u8[1]) / 255.0,
                            f32::from(bg_u8[2]) / 255.0,
                            f32::from(bg_u8[3]) / 255.0,
                        ];
                        ui.horizontal(|ui| {
                            ui.label("Background");
                            if ui
                                .color_edit_button_rgba_unmultiplied(&mut bg_rgba)
                                .changed()
                            {
                                let color = Color::from_srgb_u8(
                                    (bg_rgba[0] * 255.0).round() as u8,
                                    (bg_rgba[1] * 255.0).round() as u8,
                                    (bg_rgba[2] * 255.0).round() as u8,
                                    (bg_rgba[3] * 255.0).round() as u8,
                                );
                                let _ = self.bus.execute(
                                    &mut self.doc,
                                    "Page Background",
                                    Command::SetPageBackground { id: pid, color },
                                );
                            }
                        });
                        ui.separator();
                    }
                    ui.label("Select a layer on the canvas or in the Layers tree.");
                    ui.separator();
                    ui.label(
                        "Shortcuts: V Select · F Frame · R Rect · O Ellipse · L Line · ⇧L Arrow · P Pen · H Hand · Ctrl+Click Deep-select · Ctrl+G Group · Ctrl+⇧G Ungroup · Ctrl+A Select All · Ctrl+Z Undo",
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
                        ("Text Tool (T)", 8),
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
                                8 => self.set_tool(Tool::Text),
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
