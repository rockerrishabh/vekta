//! Phase 0 Track B UI Shell Spike: `iced` 0.14.0 mock editor shell
//! implementing the same core mock chrome as `spike-ui-egui`.

use iced::widget::{
    Space, button, checkbox, column, container, row, scrollable, slider, text, text_input,
};
use iced::{Color, Element, Length, Theme};

const LAYER_COUNT: usize = 2_000;
const COMMAND_COUNT: usize = 200;

#[derive(Debug, Clone)]
enum Msg {
    SelectTool(usize),
    ToggleDark(bool),
    FilterLayers(String),
    SelectLayer(usize),
    SetWidth(f32),
    SetHeight(f32),
    SetRadius(f32),
    SetAutoLayout(bool),
    TogglePalette,
    PaletteQuery(String),
}

struct MockEditor {
    dark: bool,
    tool: usize,
    layer_filter: String,
    layers: Vec<(String, u8)>,
    selected_layer: usize,
    width: f32,
    height: f32,
    radius: f32,
    auto_layout: bool,
    palette_open: bool,
    palette_query: String,
    commands: Vec<String>,
}

impl Default for MockEditor {
    fn default() -> Self {
        let layers = (0..LAYER_COUNT)
            .map(|i| {
                let name = if i % 10 == 0 {
                    format!("Frame / Screen {i}")
                } else {
                    format!("Vector Layer {i}")
                };
                let depth = if i % 10 == 0 { 0 } else { ((i % 3) + 1) as u8 };
                (name, depth)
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
            dark: true,
            tool: 0,
            layer_filter: String::new(),
            layers,
            selected_layer: 0,
            width: 360.0,
            height: 240.0,
            radius: 16.0,
            auto_layout: true,
            palette_open: false,
            palette_query: String::new(),
            commands,
        }
    }
}

impl MockEditor {
    fn theme(&self) -> Theme {
        if self.dark { Theme::Dark } else { Theme::Light }
    }

    fn update(&mut self, msg: Msg) {
        match msg {
            Msg::SelectTool(t) => self.tool = t,
            Msg::ToggleDark(d) => self.dark = d,
            Msg::FilterLayers(s) => self.layer_filter = s,
            Msg::SelectLayer(i) => self.selected_layer = i,
            Msg::SetWidth(w) => self.width = w,
            Msg::SetHeight(h) => self.height = h,
            Msg::SetRadius(r) => self.radius = r,
            Msg::SetAutoLayout(v) => self.auto_layout = v,
            Msg::TogglePalette => {
                self.palette_open = !self.palette_open;
                self.palette_query.clear();
            }
            Msg::PaletteQuery(q) => self.palette_query = q,
        }
    }

    fn view(&self) -> Element<'_, Msg> {
        let toolbar = row![
            text("VEKTA [iced 0.14]").size(14),
            button("Select").on_press(Msg::SelectTool(0)),
            button("Frame").on_press(Msg::SelectTool(1)),
            button("Rect").on_press(Msg::SelectTool(2)),
            button("Pen").on_press(Msg::SelectTool(3)),
            button("Text").on_press(Msg::SelectTool(4)),
            button("Cmd+/").on_press(Msg::TogglePalette),
            Space::new().width(Length::Fill),
            checkbox(self.dark).label("Dark").on_toggle(Msg::ToggleDark),
        ]
        .spacing(8)
        .padding(8);

        let filter = self.layer_filter.to_lowercase();
        let mut layer_col = column![].spacing(2);
        // NOTE: iced's `scrollable` builds widgets for every visible/filtered row unless manually windowed.
        for (idx, (name, depth)) in self
            .layers
            .iter()
            .enumerate()
            .filter(|(_, (n, _))| filter.is_empty() || n.to_lowercase().contains(&filter))
            .take(200)
        {
            layer_col = layer_col.push(
                row![
                    Space::new().width(Length::Fixed(f32::from(*depth) * 10.0)),
                    button(text(name).size(12))
                        .on_press(Msg::SelectLayer(idx))
                        .width(Length::Fill),
                ]
                .spacing(4),
            );
        }
        let layers_panel = container(
            column![
                text("Layers (2,000 total; capped 200 rendered)").size(14),
                text_input("Filter layers...", &self.layer_filter).on_input(Msg::FilterLayers),
                scrollable(layer_col).height(Length::Fill),
            ]
            .spacing(6)
            .padding(8),
        )
        .width(Length::Fixed(240.0))
        .height(Length::Fill);

        let inspector = container(
            column![
                text("Design Inspector").size(14),
                text(format!("Selected: #{}", self.selected_layer)).size(12),
                text(format!("Width: {:.0}", self.width)).size(12),
                slider(40.0..=1200.0, self.width, Msg::SetWidth),
                text(format!("Height: {:.0}", self.height)).size(12),
                slider(40.0..=900.0, self.height, Msg::SetHeight),
                text(format!("Radius: {:.0}", self.radius)).size(12),
                slider(0.0..=128.0, self.radius, Msg::SetRadius),
                checkbox(self.auto_layout)
                    .label("Auto Layout")
                    .on_toggle(Msg::SetAutoLayout),
            ]
            .spacing(8)
            .padding(8),
        )
        .width(Length::Fixed(260.0))
        .height(Length::Fill);

        let mut canvas_col = column![
            container(
                text(format!(
                    "Canvas Viewport (wgpu 27 mismatch vs vello wgpu 30) · tool={} · {:.0}x{:.0}",
                    self.tool, self.width, self.height
                ))
                .color(Color::WHITE)
            )
            .padding(24)
        ];

        if self.palette_open {
            let q = self.palette_query.to_lowercase();
            let mut results = column![].spacing(2);
            for cmd in self
                .commands
                .iter()
                .filter(|c| q.is_empty() || c.to_lowercase().contains(&q))
                .take(20)
            {
                results = results.push(button(text(cmd).size(12)).on_press(Msg::TogglePalette));
            }
            canvas_col = canvas_col.push(
                container(
                    column![
                        text_input("Search commands...", &self.palette_query)
                            .on_input(Msg::PaletteQuery),
                        scrollable(results).height(Length::Fixed(200.0)),
                    ]
                    .spacing(6)
                    .padding(8),
                )
                .width(Length::Fixed(400.0)),
            );
        }

        let canvas = container(canvas_col)
            .width(Length::Fill)
            .height(Length::Fill);

        column![
            toolbar,
            row![layers_panel, canvas, inspector].height(Length::Fill)
        ]
        .into()
    }
}

fn main() -> iced::Result {
    iced::application(MockEditor::default, MockEditor::update, MockEditor::view)
        .title("Vekta Track B Spike — iced 0.14.0")
        .theme(MockEditor::theme)
        .run()
}
