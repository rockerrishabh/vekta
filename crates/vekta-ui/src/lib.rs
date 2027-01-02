//! Vekta editor chrome built on `egui` / `eframe 0.38.1` (`ADR-0002`).
//!
//! This is the **only** crate in the workspace allowed to depend on `egui`.
//! The canvas renderer (`vekta-render`) owns its own `wgpu 30` pipelines and is
//! embedded via a registered native texture (with automatic `vello_cpu` fallback
//! on WebGL2 / non-compute adapters).

use eframe::egui;
use vekta_color::Color;
use vekta_core::{Command, CommandBus, Document, NodeId, NodeKind, Rect};
use vekta_render::{Camera, RenderOverlays, VelloCpuRenderer, VelloGpuRenderer, wgpu};
use vekta_tools::{DragState, Tool};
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
    selected: Option<NodeId>,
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
            selected: None,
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
                if i.key_pressed(egui::Key::V) {
                    self.tool = Tool::Select;
                } else if i.key_pressed(egui::Key::F) {
                    self.tool = Tool::Frame;
                } else if i.key_pressed(egui::Key::R) {
                    self.tool = Tool::Rect;
                } else if i.key_pressed(egui::Key::O) {
                    self.tool = Tool::Ellipse;
                } else if i.key_pressed(egui::Key::H) {
                    self.tool = Tool::Hand;
                } else if (i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace))
                    && let Some(id) = self.selected.take()
                {
                    let _ = self
                        .bus
                        .execute(&mut self.doc, "Delete", Command::DeleteNode { id });
                    self.status = "Deleted layer".to_string();
                }
            }
        });
    }

    fn do_undo(&mut self) {
        if let Ok(label) = self.bus.undo(&mut self.doc) {
            if let Some(id) = self.selected
                && !self.doc.nodes.contains_key(id)
            {
                self.selected = None;
            }
            self.status = format!("Undo: {label}");
        }
    }

    fn do_redo(&mut self) {
        if let Ok(label) = self.bus.redo(&mut self.doc) {
            self.status = format!("Redo: {label}");
        }
    }

    fn draft_rect(&self) -> Option<Rect> {
        match self.drag {
            DragState::Create {
                start_wx,
                start_wy,
                cur_wx,
                cur_wy,
                ..
            } => {
                let x = start_wx.min(cur_wx);
                let y = start_wy.min(cur_wy);
                let w = (cur_wx - start_wx).abs();
                let h = (cur_wy - start_wy).abs();
                Some(Rect::new(x, y, w, h))
            }
            _ => None,
        }
    }

    fn render_canvas(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let avail = ui.available_size();
        let (rect, resp) = ui.allocate_exact_size(avail, egui::Sense::click_and_drag());
        let ppp = ui.ctx().pixels_per_point();
        let width_px = (rect.width() * ppp).round().max(1.0) as u32;
        let height_px = (rect.height() * ppp).round().max(1.0) as u32;

        // Pointer zoom
        if resp.hovered() {
            let scroll = ui.ctx().input(|i| i.smooth_scroll_delta.y);
            if scroll.abs() > 0.1
                && let Some(pos) = ui.ctx().pointer_hover_pos()
            {
                let sx = (pos.x - rect.min.x) * ppp;
                let sy = (pos.y - rect.min.y) * ppp;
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
            } else if self.tool == Tool::Select {
                if let Some(id) = self.doc.hit_test(wx, wy) {
                    self.selected = Some(id);
                    let orig = self.doc.nodes[id].bounds;
                    self.drag = DragState::MoveNode {
                        id,
                        orig,
                        start_wx: wx,
                        start_wy: wy,
                    };
                } else {
                    self.selected = None;
                    self.drag = DragState::None;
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

        // Single click selection
        if resp.clicked()
            && self.tool == Tool::Select
            && let Some(pos) = resp.interact_pointer_pos()
        {
            let (wx, wy) = self
                .camera
                .screen_to_world((pos.x - rect.min.x) * ppp, (pos.y - rect.min.y) * ppp);
            self.selected = self.doc.hit_test(wx, wy);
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
                DragState::MoveNode {
                    id,
                    orig,
                    start_wx,
                    start_wy,
                } => {
                    let dx = wx - *start_wx;
                    let dy = wy - *start_wy;
                    if let Some(n) = self.doc.nodes.get_mut(*id) {
                        n.bounds = Rect::new(orig.x + dx, orig.y + dy, orig.w, orig.h);
                    }
                }
                DragState::Create { cur_wx, cur_wy, .. } => {
                    *cur_wx = wx;
                    *cur_wy = wy;
                }
                DragState::None => {}
            }
        }

        // Drag commit into CommandBus (atomic undoable transaction)
        if resp.drag_stopped() {
            let prev = std::mem::replace(&mut self.drag, DragState::None);
            match prev {
                DragState::MoveNode { id, orig, .. } => {
                    if let Some(n) = self.doc.nodes.get_mut(id) {
                        let final_bounds = n.bounds;
                        // Restore orig first so CommandBus records exact inverse delta
                        n.bounds = orig;
                        let _ = self.bus.execute(
                            &mut self.doc,
                            "Move",
                            Command::SetBounds {
                                id,
                                bounds: final_bounds,
                            },
                        );
                        self.status = format!("Moved {}", self.doc.nodes[id].name);
                    }
                }
                DragState::Create {
                    tool,
                    start_wx,
                    start_wy,
                    cur_wx,
                    cur_wy,
                } => {
                    let x = start_wx.min(cur_wx);
                    let y = start_wy.min(cur_wy);
                    let w = (cur_wx - start_wx).abs().max(24.0);
                    let h = (cur_wy - start_wy).abs().max(24.0);
                    if let Some(node) = tool.build_node(Rect::new(x, y, w, h), self.doc.nodes.len())
                    {
                        let name = node.name.clone();
                        if let Ok(Some(id)) = self.bus.execute(
                            &mut self.doc,
                            format!("Create {name}"),
                            Command::CreateNode { node },
                        ) {
                            self.selected = Some(id);
                            self.tool = Tool::Select;
                            self.status = format!("Created {name}");
                        }
                    }
                }
                _ => {}
            }
        }

        let overlays = RenderOverlays {
            selected: self.selected,
            draft_rect: self.draft_rect(),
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
                    (Tool::Hand, "tool.hand"),
                ] {
                    if ui.selectable_label(self.tool == t, tr(key)).clicked() {
                        self.tool = t;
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
                        "{} nodes · undo:{} redo:{}",
                        self.doc.nodes.len(),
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
                            if ui
                                .selectable_label(self.selected == Some(id), name)
                                .clicked()
                            {
                                self.selected = Some(id);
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
                if let Some(id) = self.selected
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
                    let rect_radius = match node.kind {
                        NodeKind::Rect { corner_radius, .. } => Some(corner_radius),
                        _ => None,
                    };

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
                            if let Some(mut r) = rect_radius
                                && ui
                                    .add(egui::Slider::new(&mut r, 0.0..=128.0).text("Radius"))
                                    .changed()
                            {
                                let _ = self.bus.execute(
                                    &mut self.doc,
                                    "Set Radius",
                                    Command::SetCornerRadius { id, radius: r },
                                );
                            }
                        });
                    ui.separator();
                    if ui.button(tr("action.delete")).clicked() {
                        let _ = self
                            .bus
                            .execute(&mut self.doc, "Delete", Command::DeleteNode { id });
                        self.selected = None;
                    }
                } else {
                    ui.label("Select a layer on the canvas or in the Layers tree.");
                    ui.separator();
                    ui.label("Shortcuts: V Select · F Frame · R Rect · O Ellipse · H Hand · Middle-drag Pan · Wheel Zoom · Ctrl+Z Undo");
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
                        ("Undo", 4),
                        ("Redo", 5),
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
                                        self.selected = Some(nid);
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
                                        self.selected = Some(nid);
                                    }
                                }
                                4 => self.do_undo(),
                                5 => self.do_redo(),
                                _ => {}
                            }
                            self.palette_open = false;
                        }
                    }
                });
        }
    }
}
