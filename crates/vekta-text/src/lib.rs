//! Text shaping and font fallback layer powered by `parley 0.14.0`
//! (`fontique` + `harfrust` + `skrifa`, `ADR-0003` & `ADR-0009`).

pub use parley;

use parley::{FontContext, FontWeight, Layout, LayoutContext, StyleProperty};

/// Shared text shaping engine wrapping Parley's font and layout contexts.
pub struct TextEngine {
    font_cx: FontContext,
    layout_cx: LayoutContext<()>,
}

impl Default for TextEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl TextEngine {
    /// Initialize a new Parley text engine (lazy system font discovery on desktop).
    pub fn new() -> Self {
        Self {
            font_cx: FontContext::new(),
            layout_cx: LayoutContext::new(),
        }
    }

    /// Shape and wrap a paragraph at `max_width` pixels.
    pub fn layout_paragraph(
        &mut self,
        text: &str,
        font_size: f32,
        weight: f32,
        max_width: Option<f32>,
    ) -> Layout<()> {
        let mut builder = self
            .layout_cx
            .ranged_builder(&mut self.font_cx, text, 1.0, true);
        builder.push_default(StyleProperty::FontSize(font_size));
        builder.push_default(StyleProperty::FontWeight(FontWeight::new(weight)));
        let mut layout = builder.build(text);
        layout.break_all_lines(max_width);
        layout
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parley_layouts_text() {
        let mut engine = TextEngine::new();
        let layout = engine.layout_paragraph("Hello Vekta", 16.0, 400.0, Some(300.0));
        assert!(layout.width() >= 0.0);
        assert!(layout.height() >= 0.0);
    }
}
