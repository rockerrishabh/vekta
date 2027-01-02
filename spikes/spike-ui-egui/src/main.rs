//! Phase 0 Track B UI Shell Spike: `egui` / `eframe` 0.38.1 mock editor shell
//! implementing every item in `docs/SPIKE_PLAN.md` Track B.

use eframe::egui;
use web_time::Instant;

const LAYER_COUNT: usize = 2_000;
const COMMAND_COUNT: usize = 200;

#[derive(Clone, Copy, PartialEq, Eq)]
enum EditorTheme {
    Dark,
    Light,
    HighContrast,
}

/// Minimal Fluent-style i18n key stub proving strings decouple cleanly from layout.
fn tr(key: &str) -> &'static str {
    match key {
        "toolbar.select" => "Select (V)",
        "toolbar.frame" => "Frame (F)",
        "toolbar.rect" => "Rect (R)",
        "toolbar.pen" => "Pen (P)",
        "toolbar.text" => "Text (T)",
        "toolbar.undo" => "Undo",
        "toolbar.redo" => "Redo",
        "panel.layers" => "Layers",
        "panel.inspector" => "Design",
        "inspector.position" => "Position & Size",
        "inspector.fill" => "Fill",
        "inspector.stroke" => "Stroke",
        "inspector.autolayout" => "Auto Layout",
        "palette.placeholder" => "Search commands (Ctrl+/)...",
        _ => "?",
    }
}

struct MockLayer {
    name: String,
    depth: u8,
    visible: bool,
    locked: bool,
}

struct MockEditor {
    theme: EditorTheme,
    tool: usize,
    zoom: f32,
    layer_filter: String,
    layers: Vec<MockLayer>,
    selected_layer: usize,
    pos_x: f32,
    pos_y: f32,
    width: f32,
    height: f32,
    corner_radius: f32,
    fill_rgba: [f32; 4],
    stroke_width: f32,
    auto_layout: bool,
    palette_open: bool,
    palette_query: String,
    commands: Vec<String>,
    frame_times: Vec<f64>,
    last_frame: Instant,
}

impl Default for MockEditor {
    fn default() -> Self {
        let layers = (0..LAYER_COUNT)
            .map(|i| MockLayer {
                name: if i % 10 == 0 {
                    format!("Frame / Screen {i}")
                } else {
                    format!("Vector Layer {i}")
                },
                depth: if i % 10 == 0 { 0 } else { ((i % 3) + 1) as u8 },
                visible: true,
                locked: false,
            })
            .collect();
        let commands = (0..COMMAND_COUNT)
            .map(|i| match i {
                0 => "View: Toggle Dark / Light Theme".to_string(),
                1 => "Object: Wrap in Auto Layout (Shift+A)".to_string(),
                2 => "Boolean: Union Selection".to_string(),
                3 => "Component: Create Component (Ctrl+Alt+K)".to_string(),
                4 => "AI: Open BYOK Design Agent".to_string(),
                _ => format!("Action #{i}: Command Palette Entry"),
            })
            .collect();
        Self {
            theme: EditorTheme::Dark,
            tool: 0,
            zoom: 1.0,
            layer_filter: String::new(),
            layers,
            selected_layer: 0,
            pos_x: 120.0,
            pos_y: 84.0,
            width: 360.0,
            height: 240.0,
            corner_radius: 16.0,
            fill_rgba: [0.39, 0.40, 0.95, 1.0],
            stroke_width: 1.5,
            auto_layout: true,
            palette_open: false,
            palette_query: String::new(),
            commands,
            frame_times: Vec::with_capacity(120),
            last_frame: Instant::now(),
        }
    }
}

impl MockEditor {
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
            visuals.panel_fill = egui::Color32::from_rgb(36, 36, 38);
        }
        ctx.set_visuals(visuals);
    }
}

impl eframe::App for MockEditor {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let dt = self.last_frame.elapsed().as_secs_f64() * 1000.0;
        self.last_frame = Instant::now();
        self.frame_times.push(dt);
        if self.frame_times.len() > 120 {
            self.frame_times.remove(0);
        }
        let avg_ms = self.frame_times.iter().sum::<f64>() / self.frame_times.len().max(1) as f64;
        let fps = if avg_ms > 0.0 { 1000.0 / avg_ms } else { 0.0 };

        let ctx = ui.ctx().clone();
        self.apply_theme(&ctx);

        // Toggle Command Palette with Ctrl+/
        if ctx.input(|i| i.modifiers.command && i.key_pressed(egui::Key::Slash)) {
            self.palette_open = !self.palette_open;
            self.palette_query.clear();
        }

        // Top toolbar
        egui::Panel::top("toolbar").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.strong("VEKTA [egui]");
                ui.separator();
                for (idx, key) in [
                    "toolbar.select",
                    "toolbar.frame",
                    "toolbar.rect",
                    "toolbar.pen",
                    "toolbar.text",
                ]
                .into_iter()
                .enumerate()
                {
                    if ui.selectable_label(self.tool == idx, tr(key)).clicked() {
                        self.tool = idx;
                    }
                }
                ui.separator();
                let _ = ui.button(tr("toolbar.undo"));
                let _ = ui.button(tr("toolbar.redo"));
                ui.separator();
                if ui.button("Cmd+/").clicked() {
                    self.palette_open = !self.palette_open;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(format!("{fps:5.1} FPS ({avg_ms:.2} ms)"));
                    ui.separator();
                    ui.selectable_value(&mut self.theme, EditorTheme::HighContrast, "HC");
                    ui.selectable_value(&mut self.theme, EditorTheme::Light, "Light");
                    ui.selectable_value(&mut self.theme, EditorTheme::Dark, "Dark");
                    ui.separator();
                    ui.label(format!("{:.0}%", self.zoom * 100.0));
                });
            });
        });

        // Left Layers sidebar (virtualized over 2,000 rows via show_rows)
        egui::Panel::left("layers")
            .default_size(240.0)
            .show(ui, |ui| {
                ui.heading(tr("panel.layers"));
                ui.text_edit_singleline(&mut self.layer_filter);
                ui.separator();
                let filter = self.layer_filter.to_lowercase();
                let matching: Vec<usize> = self
                    .layers
                    .iter()
                    .enumerate()
                    .filter(|(_, l)| filter.is_empty() || l.name.to_lowercase().contains(&filter))
                    .map(|(i, _)| i)
                    .collect();
                let row_h = 20.0;
                egui::ScrollArea::vertical().show_rows(ui, row_h, matching.len(), |ui, range| {
                    for pos in range {
                        let idx = matching[pos];
                        let layer = &mut self.layers[idx];
                        ui.horizontal(|ui| {
                            ui.add_space(f32::from(layer.depth) * 12.0);
                            if ui
                                .selectable_label(self.selected_layer == idx, &layer.name)
                                .clicked()
                            {
                                self.selected_layer = idx;
                            }
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.checkbox(&mut layer.visible, "");
                                    ui.checkbox(&mut layer.locked, "");
                                },
                            );
                        });
                    }
                });
            });

        // Right Inspector sidebar
        egui::Panel::right("inspector")
            .default_size(260.0)
            .show(ui, |ui| {
                ui.heading(tr("panel.inspector"));
                ui.separator();
                egui::CollapsingHeader::new(tr("inspector.position"))
                    .default_open(true)
                    .show(ui, |ui| {
                        egui::Grid::new("pos_grid").num_columns(4).show(ui, |ui| {
                            ui.label("X");
                            ui.add(egui::DragValue::new(&mut self.pos_x));
                            ui.label("Y");
                            ui.add(egui::DragValue::new(&mut self.pos_y));
                            ui.end_row();
                            ui.label("W");
                            ui.add(egui::DragValue::new(&mut self.width).range(1.0..=8192.0));
                            ui.label("H");
                            ui.add(egui::DragValue::new(&mut self.height).range(1.0..=8192.0));
                            ui.end_row();
                            ui.label("R");
                            ui.add(
                                egui::DragValue::new(&mut self.corner_radius).range(0.0..=256.0),
                            );
                            ui.label("Zoom");
                            ui.add(
                                egui::DragValue::new(&mut self.zoom)
                                    .speed(0.01)
                                    .range(0.1..=16.0),
                            );
                            ui.end_row();
                        });
                    });
                egui::CollapsingHeader::new(tr("inspector.fill"))
                    .default_open(true)
                    .show(ui, |ui| {
                        ui.color_edit_button_rgba_unmultiplied(&mut self.fill_rgba);
                    });
                egui::CollapsingHeader::new(tr("inspector.stroke"))
                    .default_open(true)
                    .show(ui, |ui| {
                        ui.add(egui::Slider::new(&mut self.stroke_width, 0.0..=24.0).text("Width"));
                    });
                egui::CollapsingHeader::new(tr("inspector.autolayout"))
                    .default_open(true)
                    .show(ui, |ui| {
                        ui.checkbox(&mut self.auto_layout, "Enable Flex / Grid Auto Layout");
                    });
            });

        // Central Canvas stub (where `wgpu`/`vello` paints directly via egui-wgpu callback!)
        egui::CentralPanel::default().show(ui, |ui| {
            let rect = ui.max_rect();
            let painter = ui.painter();
            painter.rect_filled(rect, 0.0, egui::Color32::from_rgb(24, 24, 26));
            let c = egui::Color32::from_rgba_unmultiplied(
                (self.fill_rgba[0] * 255.0) as u8,
                (self.fill_rgba[1] * 255.0) as u8,
                (self.fill_rgba[2] * 255.0) as u8,
                (self.fill_rgba[3] * 255.0) as u8,
            );
            let card = egui::Rect::from_min_size(
                rect.min + egui::vec2(self.pos_x, self.pos_y),
                egui::vec2(self.width * self.zoom, self.height * self.zoom),
            );
            painter.rect_filled(card, self.corner_radius * self.zoom, c);
            if self.stroke_width > 0.0 {
                painter.rect_stroke(
                    card,
                    self.corner_radius * self.zoom,
                    egui::Stroke::new(self.stroke_width, egui::Color32::WHITE),
                    egui::StrokeKind::Inside,
                );
            }
            painter.text(
                card.center(),
                egui::Align2::CENTER_CENTER,
                "Canvas Viewport (wgpu 30 / Vello surface)",
                egui::FontId::proportional(14.0),
                egui::Color32::WHITE,
            );
        });

        // Floating Command Palette
        if self.palette_open {
            egui::Window::new(tr("palette.placeholder"))
                .anchor(egui::Align2::CENTER_TOP, [0.0, 64.0])
                .collapsible(false)
                .resizable(false)
                .default_width(420.0)
                .show(ui.ctx(), |ui| {
                    ui.text_edit_singleline(&mut self.palette_query);
                    ui.separator();
                    let q = self.palette_query.to_lowercase();
                    egui::ScrollArea::vertical()
                        .max_height(260.0)
                        .show(ui, |ui| {
                            for cmd in self
                                .commands
                                .iter()
                                .filter(|c| q.is_empty() || c.to_lowercase().contains(&q))
                                .take(40)
                            {
                                if ui.button(cmd).clicked() {
                                    self.palette_open = false;
                                }
                            }
                        });
                });
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions::default();
    eframe::run_native(
        "Vekta Track B Spike — egui 0.38.1",
        options,
        Box::new(|_cc| Ok(Box::new(MockEditor::default()))),
    )
}

#[cfg(target_arch = "wasm32")]
fn main() {
    use eframe::wasm_bindgen::JsCast;
    wasm_bindgen_futures::spawn_local(async {
        let canvas = eframe::web_sys::window()
            .and_then(|w| w.document())
            .and_then(|d| d.get_element_by_id("vekta-canvas"))
            .and_then(|e| e.dyn_into::<eframe::web_sys::HtmlCanvasElement>().ok())
            .expect("missing #vekta-canvas");
        let _ = eframe::WebRunner::new()
            .start(
                canvas,
                eframe::WebOptions::default(),
                Box::new(|_cc| Ok(Box::new(MockEditor::default()))),
            )
            .await;
    });
}
