//! Linear-light color pipeline, sRGB / Display P3 profiles, and color-model
//! conversions (`Hex`, `RGB`, `HSL`, `HSB`, `OKLab`, `OKLCH`) for Vekta.

use serde::{Deserialize, Serialize};

/// Document color profile (`ADR-0009`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ColorProfile {
    /// Standard sRGB gamut.
    #[default]
    Srgb,
    /// Wide-gamut Display P3.
    DisplayP3,
}

/// Linear-light floating-point RGBA color.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Color {
    /// Red channel in linear light.
    pub r: f32,
    /// Green channel in linear light.
    pub g: f32,
    /// Blue channel in linear light.
    pub b: f32,
    /// Alpha channel (`0.0` transparent .. `1.0` opaque).
    pub a: f32,
}

/// Perceptually uniform OKLCH color representation.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Oklch {
    /// Lightness (`0.0..=1.0`).
    pub l: f32,
    /// Chroma (`>= 0.0`).
    pub c: f32,
    /// Hue in degrees (`0.0..360.0`).
    pub h: f32,
    /// Alpha (`0.0..=1.0`).
    pub a: f32,
}

impl Color {
    /// Transparent black.
    pub const TRANSPARENT: Self = Self::rgba(0.0, 0.0, 0.0, 0.0);
    /// Opaque white.
    pub const WHITE: Self = Self::rgba(1.0, 1.0, 1.0, 1.0);
    /// Opaque black.
    pub const BLACK: Self = Self::rgba(0.0, 0.0, 0.0, 1.0);

    /// Construct a linear RGBA color.
    pub const fn rgba(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }

    /// Convert 8-bit sRGB channels into linear light.
    pub fn from_srgb_u8(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self {
            r: srgb_u8_to_linear(r),
            g: srgb_u8_to_linear(g),
            b: srgb_u8_to_linear(b),
            a: f32::from(a) / 255.0,
        }
    }

    /// Parse `#RGB`, `#RRGGBB`, or `#RRGGBBAA` hex string into linear RGBA.
    pub fn from_hex(hex: &str) -> Option<Self> {
        let s = hex.trim().strip_prefix('#').unwrap_or(hex.trim());
        let parse_pair = |i: usize| u8::from_str_radix(&s[i..i + 2], 16).ok();
        match s.len() {
            3 => {
                let r = u8::from_str_radix(&s[0..1], 16).ok()? * 17;
                let g = u8::from_str_radix(&s[1..2], 16).ok()? * 17;
                let b = u8::from_str_radix(&s[2..3], 16).ok()? * 17;
                Some(Self::from_srgb_u8(r, g, b, 255))
            }
            6 => Some(Self::from_srgb_u8(
                parse_pair(0)?,
                parse_pair(2)?,
                parse_pair(4)?,
                255,
            )),
            8 => Some(Self::from_srgb_u8(
                parse_pair(0)?,
                parse_pair(2)?,
                parse_pair(4)?,
                parse_pair(6)?,
            )),
            _ => None,
        }
    }

    /// Convert linear RGBA to 8-bit sRGB bytes (gamut-clamped).
    pub fn to_srgb_u8(self) -> [u8; 4] {
        [
            linear_to_srgb_u8(self.r),
            linear_to_srgb_u8(self.g),
            linear_to_srgb_u8(self.b),
            (self.a.clamp(0.0, 1.0) * 255.0).round() as u8,
        ]
    }

    /// Format as uppercase `#RRGGBB` (or `#RRGGBBAA` if alpha < 1).
    pub fn to_hex(self) -> String {
        let [r, g, b, a] = self.to_srgb_u8();
        if a == 255 {
            format!("#{r:02X}{g:02X}{b:02X}")
        } else {
            format!("#{r:02X}{g:02X}{b:02X}{a:02X}")
        }
    }

    /// Convert linear sRGB to OKLCH.
    pub fn to_oklch(self) -> Oklch {
        let l = 0.412_221_46 * self.r + 0.536_332_55 * self.g + 0.051_445_995 * self.b;
        let m = 0.211_903_5 * self.r + 0.680_699_5 * self.g + 0.107_396_96 * self.b;
        let s = 0.088_302_46 * self.r + 0.281_718_85 * self.g + 0.629_978_7 * self.b;

        let l_ = l.max(0.0).cbrt();
        let m_ = m.max(0.0).cbrt();
        let s_ = s.max(0.0).cbrt();

        let ok_l = 0.210_454_26 * l_ + 0.793_617_8 * m_ - 0.004_072_047 * s_;
        let ok_a = 1.977_998_5 * l_ - 2.428_592_2 * m_ + 0.450_593_7 * s_;
        let ok_b = 0.025_904_037 * l_ + 0.782_771_77 * m_ - 0.808_675_77 * s_;

        let c = (ok_a * ok_a + ok_b * ok_b).sqrt();
        let mut h = ok_b.atan2(ok_a).to_degrees();
        if h < 0.0 {
            h += 360.0;
        }
        Oklch {
            l: ok_l,
            c,
            h,
            a: self.a,
        }
    }

    /// Convert OKLCH to linear sRGB.
    pub fn from_oklch(ok: Oklch) -> Self {
        let hr = ok.h.to_radians();
        let ok_a = ok.c * hr.cos();
        let ok_b = ok.c * hr.sin();

        let l_ = ok.l + 0.396_337_78 * ok_a + 0.215_803_76 * ok_b;
        let m_ = ok.l - 0.105_561_346 * ok_a - 0.063_854_17 * ok_b;
        let s_ = ok.l - 0.089_484_18 * ok_a - 1.291_485_5 * ok_b;

        let l = l_ * l_ * l_;
        let m = m_ * m_ * m_;
        let s = s_ * s_ * s_;

        Self {
            r: 4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s,
            g: -1.268_438 * l + 2.609_757_4 * m - 0.341_319_4 * s,
            b: -0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s,
            a: ok.a,
        }
    }

    /// Linear interpolation in linear-light space.
    pub fn lerp(self, other: Self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        Self {
            r: self.r + (other.r - self.r) * t,
            g: self.g + (other.g - self.g) * t,
            b: self.b + (other.b - self.b) * t,
            a: self.a + (other.a - self.a) * t,
        }
    }

    /// WCAG 2.1 relative luminance (assuming linear sRGB input).
    pub fn relative_luminance(self) -> f32 {
        0.2126 * self.r.max(0.0) + 0.7152 * self.g.max(0.0) + 0.0722 * self.b.max(0.0)
    }

    /// WCAG contrast ratio between two opaque colors (`1.0..=21.0`).
    pub fn contrast_ratio(self, other: Self) -> f32 {
        let l1 = self.relative_luminance();
        let l2 = other.relative_luminance();
        let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
        (hi + 0.05) / (lo + 0.05)
    }
}

fn srgb_u8_to_linear(c: u8) -> f32 {
    let v = f32::from(c) / 255.0;
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb_u8(v: f32) -> u8 {
    let c = v.clamp(0.0, 1.0);
    let s = if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0).round().clamp(0.0, 255.0) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_roundtrip() {
        let c = Color::from_hex("#6366F1").expect("parse hex");
        assert_eq!(c.to_hex(), "#6366F1");
        let short = Color::from_hex("#fff").expect("parse short");
        assert_eq!(short.to_hex(), "#FFFFFF");
    }

    #[test]
    fn oklch_roundtrip() {
        let orig = Color::from_srgb_u8(99, 102, 241, 255);
        let back = Color::from_oklch(orig.to_oklch());
        assert!((orig.r - back.r).abs() < 1e-4);
        assert!((orig.g - back.g).abs() < 1e-4);
        assert!((orig.b - back.b).abs() < 1e-4);
    }

    #[test]
    fn wcag_contrast_bw() {
        let ratio = Color::WHITE.contrast_ratio(Color::BLACK);
        assert!((ratio - 21.0).abs() < 1e-3);
    }
}
