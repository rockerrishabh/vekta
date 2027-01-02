//! Text shaping and font fallback layer powered by `parley 0.14.0`
//! (`fontique` + `harfrust` + `skrifa`, `ADR-0003` & `ADR-0009`).

pub use parley;

use std::borrow::Cow;
use std::sync::Arc;

use parley::fontique::{Blob, GenericFamily};
use parley::{
    Alignment, AlignmentOptions, FontContext, FontFamily, FontFamilyName, FontStyle, FontWeight,
    Layout, LayoutContext, LineHeight, StyleProperty,
};

/// Default bundled open-source typeface family name (`OFL-1.1`).
pub const DEFAULT_FONT_FAMILY: &str = "Inter";

/// Bundled static Inter Regular (`400`) TTF (`rsms/inter` v4.1, `OFL-1.1`).
pub const INTER_REGULAR_TTF: &[u8] = include_bytes!("../assets/Inter-Regular.ttf");

/// Bundled static Inter Bold (`700`) TTF (`rsms/inter` v4.1, `OFL-1.1`).
pub const INTER_BOLD_TTF: &[u8] = include_bytes!("../assets/Inter-Bold.ttf");

/// Paragraph horizontal alignment independent of UI crates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextAlignment {
    /// Align text to the left edge.
    #[default]
    Left,
    /// Center-align text within `max_width`.
    Center,
    /// Align text to the right edge.
    Right,
    /// Justify wrapped lines across `max_width`.
    Justified,
}

impl From<TextAlignment> for Alignment {
    fn from(value: TextAlignment) -> Self {
        match value {
            TextAlignment::Left => Self::Left,
            TextAlignment::Center => Self::Center,
            TextAlignment::Right => Self::Right,
            TextAlignment::Justified => Self::Justify,
        }
    }
}

/// Complete style and layout parameters for shaping a text block.
#[derive(Debug, Clone, Copy)]
pub struct TextLayoutRequest<'a> {
    /// UTF-8 paragraph text.
    pub text: &'a str,
    /// Requested font family name (falls back to bundled `"Inter"` if missing).
    pub font_family: &'a str,
    /// Font size in logical pixels (`> 0.0`).
    pub font_size: f32,
    /// Font weight (`100.0..=900.0`; `400.0` = Regular, `700.0` = Bold).
    pub font_weight: f32,
    /// Request italic style (or synthesized oblique when no italic face is present).
    pub italic: bool,
    /// Optional explicit line height in logical pixels (`None` = font metrics default).
    pub line_height: Option<f32>,
    /// Extra tracking between characters in logical pixels.
    pub letter_spacing: f32,
    /// Horizontal paragraph alignment.
    pub align: TextAlignment,
    /// Maximum wrap width in logical pixels (`None` = single-line/explicit newlines only).
    pub max_width: Option<f32>,
}

impl<'a> TextLayoutRequest<'a> {
    /// Build a sensible default request for `text`.
    pub fn plain(text: &'a str) -> Self {
        Self {
            text,
            font_family: DEFAULT_FONT_FAMILY,
            font_size: 16.0,
            font_weight: 400.0,
            italic: false,
            line_height: None,
            letter_spacing: 0.0,
            align: TextAlignment::Left,
            max_width: None,
        }
    }
}

/// Shared text shaping engine wrapping Parley's font and layout contexts.
///
/// Registers bundled OFL-1.1 **Inter Regular** and **Inter Bold** at construction
/// while allowing lazy OS system font discovery on native desktop platforms (`ADR-0009`).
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
    /// Initialize a new Parley text engine with bundled Inter fallback fonts.
    pub fn new() -> Self {
        let mut font_cx = FontContext::new();
        register_bundled_inter(&mut font_cx);
        Self {
            font_cx,
            layout_cx: LayoutContext::new(),
        }
    }

    /// Return a sorted, deduplicated list of available font family names
    /// (always includes bundled `"Inter"` plus any discovered OS fonts).
    pub fn available_families(&mut self) -> Vec<String> {
        let mut names: Vec<String> = self
            .font_cx
            .collection
            .family_names()
            .map(str::to_owned)
            .collect();
        names.sort_by_key(|a| a.to_ascii_lowercase());
        names.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
        names
    }

    /// Return `true` if `family` resolves in the loaded font collection.
    pub fn has_family(&mut self, family: &str) -> bool {
        let trimmed = family.trim();
        if trimmed.is_empty() {
            return false;
        }
        self.font_cx.collection.family_id(trimmed).is_some()
    }

    /// Return `true` if a non-empty requested font family is missing and will fall back.
    pub fn is_font_missing(&mut self, family: &str) -> bool {
        let trimmed = family.trim();
        if trimmed.is_empty() || trimmed.eq_ignore_ascii_case(DEFAULT_FONT_FAMILY) {
            return false;
        }
        !self.has_family(trimmed)
    }

    /// Shape, wrap, and align a text block according to `req`.
    pub fn layout_text(&mut self, req: &TextLayoutRequest<'_>) -> Layout<()> {
        let font_size = sanitize_positive(req.font_size, 16.0);
        let font_weight = if req.font_weight.is_finite() {
            req.font_weight.clamp(100.0, 900.0)
        } else {
            400.0
        };
        let letter_spacing = if req.letter_spacing.is_finite() {
            req.letter_spacing
        } else {
            0.0
        };
        let line_height = match req.line_height {
            Some(lh) if lh.is_finite() && lh > 0.0 => LineHeight::Absolute(lh),
            _ => LineHeight::NORMAL,
        };
        let requested = req.font_family.trim();
        let families: Vec<FontFamilyName<'_>> =
            if !requested.is_empty() && !requested.eq_ignore_ascii_case(DEFAULT_FONT_FAMILY) {
                vec![
                    FontFamilyName::Named(Cow::Borrowed(requested)),
                    FontFamilyName::Named(Cow::Borrowed(DEFAULT_FONT_FAMILY)),
                    FontFamilyName::Generic(GenericFamily::SansSerif),
                ]
            } else {
                vec![
                    FontFamilyName::Named(Cow::Borrowed(DEFAULT_FONT_FAMILY)),
                    FontFamilyName::Generic(GenericFamily::SansSerif),
                ]
            };

        let mut builder = self
            .layout_cx
            .ranged_builder(&mut self.font_cx, req.text, 1.0, true);
        builder.push_default(StyleProperty::FontFamily(FontFamily::List(Cow::Owned(
            families,
        ))));
        builder.push_default(StyleProperty::FontSize(font_size));
        builder.push_default(StyleProperty::FontWeight(FontWeight::new(font_weight)));
        builder.push_default(StyleProperty::FontStyle(if req.italic {
            FontStyle::Italic
        } else {
            FontStyle::Normal
        }));
        builder.push_default(StyleProperty::LineHeight(line_height));
        builder.push_default(StyleProperty::LetterSpacing(letter_spacing));

        let mut layout = builder.build(req.text);
        let max_width = req.max_width.filter(|w| w.is_finite() && *w > 0.0);
        layout.set_alignment(req.align.into(), AlignmentOptions::default());
        layout.break_all_lines(max_width);
        layout
    }

    /// Return the shaped `(width, height)` bounds in logical pixels for `req`.
    pub fn measure_text(&mut self, req: &TextLayoutRequest<'_>) -> (f32, f32) {
        let layout = self.layout_text(req);
        (layout.full_width().max(layout.width()), layout.height())
    }

    /// Shape and wrap a paragraph at `max_width` pixels using bundled Inter.
    pub fn layout_paragraph(
        &mut self,
        text: &str,
        font_size: f32,
        weight: f32,
        max_width: Option<f32>,
    ) -> Layout<()> {
        let req = TextLayoutRequest {
            text,
            font_family: DEFAULT_FONT_FAMILY,
            font_size,
            font_weight: weight,
            italic: false,
            line_height: None,
            letter_spacing: 0.0,
            align: TextAlignment::Left,
            max_width,
        };
        self.layout_text(&req)
    }
}

fn sanitize_positive(value: f32, fallback: f32) -> f32 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        fallback
    }
}

fn register_bundled_inter(font_cx: &mut FontContext) {
    let regular = Blob::new(Arc::new(INTER_REGULAR_TTF));
    let bold = Blob::new(Arc::new(INTER_BOLD_TTF));
    font_cx.collection.register_fonts(regular, None);
    font_cx.collection.register_fonts(bold, None);
}

#[cfg(test)]
mod tests {
    use super::*;
    use parley::PositionedLayoutItem;

    fn count_glyphs(layout: &Layout<()>) -> usize {
        layout
            .lines()
            .flat_map(|line| line.items())
            .map(|item| match item {
                PositionedLayoutItem::GlyphRun(run) => run.glyphs().count(),
                PositionedLayoutItem::InlineBox(_) => 0,
            })
            .sum()
    }

    #[test]
    fn inter_bundled_and_available() {
        let mut engine = TextEngine::new();
        assert!(engine.has_family(DEFAULT_FONT_FAMILY));
        assert!(
            engine
                .available_families()
                .iter()
                .any(|f| f.eq_ignore_ascii_case(DEFAULT_FONT_FAMILY))
        );
    }

    #[test]
    fn missing_font_detected_and_falls_back_to_inter() {
        let mut engine = TextEngine::new();
        let fake = "NonExistentVektaFontXYZ_12345";
        assert!(engine.is_font_missing(fake));
        assert!(!engine.is_font_missing("Inter"));
        assert!(!engine.is_font_missing(""));

        let req = TextLayoutRequest {
            font_family: fake,
            ..TextLayoutRequest::plain("Fallback Works")
        };
        let layout = engine.layout_text(&req);
        assert!(count_glyphs(&layout) >= "FallbackWorks".len());
        assert!(layout.width() > 0.0);
        assert!(layout.height() > 0.0);
    }

    #[test]
    fn weight_and_alignment_layout_non_empty_glyphs() {
        let mut engine = TextEngine::new();
        let req = TextLayoutRequest {
            text: "Vekta Design",
            font_family: DEFAULT_FONT_FAMILY,
            font_size: 24.0,
            font_weight: 700.0,
            italic: true,
            line_height: Some(32.0),
            letter_spacing: 0.5,
            align: TextAlignment::Center,
            max_width: Some(320.0),
        };
        let layout = engine.layout_text(&req);
        assert!(count_glyphs(&layout) > 0);
        assert!((layout.height() - 32.0).abs() < 1.0);
    }

    #[test]
    fn wrapping_respects_max_width() {
        let mut engine = TextEngine::new();
        let long = "The quick brown fox jumps over the lazy dog repeatedly on the canvas";
        let unwrapped = engine.layout_paragraph(long, 16.0, 400.0, None);
        let wrapped = engine.layout_paragraph(long, 16.0, 400.0, Some(140.0));
        assert!(wrapped.lines().count() > unwrapped.lines().count());
        assert!(wrapped.height() > unwrapped.height());
    }

    #[test]
    fn empty_string_has_finite_metrics() {
        let mut engine = TextEngine::new();
        let (w, h) = engine.measure_text(&TextLayoutRequest::plain(""));
        assert!(w.is_finite() && w >= 0.0);
        assert!(h.is_finite() && h >= 0.0);
    }
}
