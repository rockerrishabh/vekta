//! Linear-light color pipeline, sRGB / Display P3 profiles, and color-model
//! conversions (`Hex`, `RGB`, `HSL`, `HSB`, `OKLab`, `OKLCH`, `Display P3`) for Vekta.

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

/// Linear-light floating-point RGBA color (in linear sRGB primaries).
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

/// Linear-light Display P3 RGBA color.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LinearDisplayP3 {
    /// Red channel in linear Display P3.
    pub r: f32,
    /// Green channel in linear Display P3.
    pub g: f32,
    /// Blue channel in linear Display P3.
    pub b: f32,
    /// Alpha channel (`0.0` transparent .. `1.0` opaque).
    pub a: f32,
}

/// Cylindrical HSL color representation (sRGB encoded).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Hsl {
    /// Hue in degrees (`0.0..360.0`).
    pub h: f32,
    /// Saturation (`0.0..=1.0`).
    pub s: f32,
    /// Lightness (`0.0..=1.0`).
    pub l: f32,
    /// Alpha (`0.0..=1.0`).
    pub a: f32,
}

/// Cylindrical HSB / HSV color representation (sRGB encoded).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Hsb {
    /// Hue in degrees (`0.0..360.0`).
    pub h: f32,
    /// Saturation (`0.0..=1.0`).
    pub s: f32,
    /// Brightness / value (`0.0..=1.0`).
    pub b: f32,
    /// Alpha (`0.0..=1.0`).
    pub a: f32,
}

/// Perceptually uniform OKLab color representation.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Oklab {
    /// Lightness (`0.0..=1.0`).
    pub l: f32,
    /// Green-red axis.
    pub a: f32,
    /// Blue-yellow axis.
    pub b: f32,
    /// Alpha (`0.0..=1.0`).
    pub alpha: f32,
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

    /// Convert normalized sRGB float channels (`0.0..=1.0`) into linear light.
    pub fn from_srgb_f32(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self {
            r: srgb_to_linear(r),
            g: srgb_to_linear(g),
            b: srgb_to_linear(b),
            a: a.clamp(0.0, 1.0),
        }
    }

    /// Convert linear sRGB into gamma-encoded sRGB floats (`0.0..=1.0` when in gamut).
    pub fn to_srgb_f32(self) -> [f32; 4] {
        [
            linear_to_srgb(self.r),
            linear_to_srgb(self.g),
            linear_to_srgb(self.b),
            self.a.clamp(0.0, 1.0),
        ]
    }

    /// True if all linear RGB channels sit inside the standard sRGB gamut `[0.0, 1.0]`.
    pub fn is_in_srgb_gamut(self) -> bool {
        const EPS: f32 = 1e-5;
        (-EPS..=1.0 + EPS).contains(&self.r)
            && (-EPS..=1.0 + EPS).contains(&self.g)
            && (-EPS..=1.0 + EPS).contains(&self.b)
    }

    /// True if the color sits inside the Display P3 gamut `[0.0, 1.0]`.
    pub fn is_in_p3_gamut(self) -> bool {
        const EPS: f32 = 1e-5;
        let p3 = self.to_display_p3();
        (-EPS..=1.0 + EPS).contains(&p3.r)
            && (-EPS..=1.0 + EPS).contains(&p3.g)
            && (-EPS..=1.0 + EPS).contains(&p3.b)
    }

    /// Convert linear sRGB to linear Display P3 (CSS Color 4 matrix via XYZ D65).
    pub fn to_display_p3(self) -> LinearDisplayP3 {
        LinearDisplayP3 {
            r: 0.822_461_96 * self.r + 0.177_538_04 * self.g,
            g: 0.033_194_2 * self.r + 0.966_805_8 * self.g,
            b: 0.017_082_63 * self.r + 0.072_397_44 * self.g + 0.910_519_96 * self.b,
            a: self.a,
        }
    }

    /// Convert linear Display P3 to linear sRGB (CSS Color 4 inverse matrix).
    pub fn from_display_p3(p3: LinearDisplayP3) -> Self {
        Self {
            r: 1.224_940_2 * p3.r - 0.224_940_2 * p3.g,
            g: -0.042_056_954 * p3.r + 1.042_057 * p3.g,
            b: -0.019_637_555 * p3.r - 0.078_636_04 * p3.g + 1.098_273_6 * p3.b,
            a: p3.a,
        }
    }

    /// Perceptually gamut-map an out-of-gamut color into linear sRGB by reducing
    /// OKLCH chroma while preserving lightness and hue.
    pub fn gamut_map_srgb(self) -> Self {
        let clean = |v: f32| {
            if v.is_nan() {
                0.0
            } else if v.is_infinite() {
                if v.is_sign_positive() { 1.0 } else { 0.0 }
            } else {
                v
            }
        };
        let src = Self::rgba(clean(self.r), clean(self.g), clean(self.b), clean(self.a));
        if src.is_in_srgb_gamut() {
            return Self::rgba(
                src.r.clamp(0.0, 1.0),
                src.g.clamp(0.0, 1.0),
                src.b.clamp(0.0, 1.0),
                src.a.clamp(0.0, 1.0),
            );
        }
        let ok = src.to_oklch();
        if ok.l <= 0.0 {
            return Self::rgba(0.0, 0.0, 0.0, src.a.clamp(0.0, 1.0));
        }
        if ok.l >= 1.0 {
            return Self::rgba(1.0, 1.0, 1.0, src.a.clamp(0.0, 1.0));
        }
        let mut lo = 0.0_f32;
        let mut hi = ok.c;
        for _ in 0..16 {
            let mid = (lo + hi) * 0.5;
            let probe = Self::from_oklch(Oklch {
                l: ok.l,
                c: mid,
                h: ok.h,
                a: ok.a,
            });
            if probe.is_in_srgb_gamut() {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        let mapped = Self::from_oklch(Oklch {
            l: ok.l,
            c: lo,
            h: ok.h,
            a: ok.a,
        });
        Self::rgba(
            mapped.r.clamp(0.0, 1.0),
            mapped.g.clamp(0.0, 1.0),
            mapped.b.clamp(0.0, 1.0),
            src.a.clamp(0.0, 1.0),
        )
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

    /// Convert linear RGBA to 8-bit sRGB bytes after perceptual OKLCH gamut mapping.
    pub fn to_srgb_u8_gamut_mapped(self) -> [u8; 4] {
        self.gamut_map_srgb().to_srgb_u8()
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

    /// Convert linear sRGB to cylindrical HSL.
    pub fn to_hsl(self) -> Hsl {
        let [r, g, b, a] = self.gamut_map_srgb().to_srgb_f32();
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let delta = max - min;
        let l = (max + min) * 0.5;
        if delta == 0.0 {
            return Hsl {
                h: 0.0,
                s: 0.0,
                l,
                a,
            };
        }
        let s = if l > 0.5 {
            delta / (2.0 - max - min)
        } else {
            delta / (max + min)
        };
        let h = hue_degrees(r, g, b, max, delta);
        Hsl { h, s, l, a }
    }

    /// Convert cylindrical HSL to linear sRGB.
    pub fn from_hsl(hsl: Hsl) -> Self {
        let h = hsl.h.rem_euclid(360.0) / 60.0;
        let s = hsl.s.clamp(0.0, 1.0);
        let l = hsl.l.clamp(0.0, 1.0);
        let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
        let x = c * (1.0 - (h.rem_euclid(2.0) - 1.0).abs());
        let (r1, g1, b1) = hue_sector_rgb(h, c, x);
        let m = l - c * 0.5;
        Self::from_srgb_f32(r1 + m, g1 + m, b1 + m, hsl.a)
    }

    /// Convert linear sRGB to cylindrical HSB / HSV.
    pub fn to_hsb(self) -> Hsb {
        let [r, g, b, a] = self.gamut_map_srgb().to_srgb_f32();
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let delta = max - min;
        let s = if max == 0.0 { 0.0 } else { delta / max };
        let h = if delta == 0.0 {
            0.0
        } else {
            hue_degrees(r, g, b, max, delta)
        };
        Hsb { h, s, b: max, a }
    }

    /// Convert cylindrical HSB / HSV to linear sRGB.
    pub fn from_hsb(hsb: Hsb) -> Self {
        let h = hsb.h.rem_euclid(360.0) / 60.0;
        let s = hsb.s.clamp(0.0, 1.0);
        let v = hsb.b.clamp(0.0, 1.0);
        let c = v * s;
        let x = c * (1.0 - (h.rem_euclid(2.0) - 1.0).abs());
        let (r1, g1, b1) = hue_sector_rgb(h, c, x);
        let m = v - c;
        Self::from_srgb_f32(r1 + m, g1 + m, b1 + m, hsb.a)
    }

    /// Convert linear sRGB to OKLab.
    pub fn to_oklab(self) -> Oklab {
        let l = 0.412_221_46 * self.r + 0.536_332_55 * self.g + 0.051_445_995 * self.b;
        let m = 0.211_903_5 * self.r + 0.680_699_5 * self.g + 0.107_396_96 * self.b;
        let s = 0.088_302_46 * self.r + 0.281_718_85 * self.g + 0.629_978_7 * self.b;

        let l_ = l.cbrt();
        let m_ = m.cbrt();
        let s_ = s.cbrt();

        Oklab {
            l: 0.210_454_26 * l_ + 0.793_617_8 * m_ - 0.004_072_047 * s_,
            a: 1.977_998_5 * l_ - 2.428_592_2 * m_ + 0.450_593_7 * s_,
            b: 0.025_904_037 * l_ + 0.782_771_77 * m_ - 0.808_675_77 * s_,
            alpha: self.a,
        }
    }

    /// Convert OKLab to linear sRGB.
    pub fn from_oklab(lab: Oklab) -> Self {
        let l_ = lab.l + 0.396_337_78 * lab.a + 0.215_803_76 * lab.b;
        let m_ = lab.l - 0.105_561_346 * lab.a - 0.063_854_17 * lab.b;
        let s_ = lab.l - 0.089_484_18 * lab.a - 1.291_485_5 * lab.b;

        let l = l_ * l_ * l_;
        let m = m_ * m_ * m_;
        let s = s_ * s_ * s_;

        Self {
            r: 4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s,
            g: -1.268_438 * l + 2.609_757_4 * m - 0.341_319_4 * s,
            b: -0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s,
            a: lab.alpha,
        }
    }

    /// Convert linear sRGB to OKLCH.
    pub fn to_oklch(self) -> Oklch {
        let lab = self.to_oklab();
        let c = (lab.a * lab.a + lab.b * lab.b).sqrt();
        let mut h = lab.b.atan2(lab.a).to_degrees();
        if h < 0.0 {
            h += 360.0;
        }
        Oklch {
            l: lab.l,
            c,
            h,
            a: lab.alpha,
        }
    }

    /// Convert OKLCH to linear sRGB.
    pub fn from_oklch(ok: Oklch) -> Self {
        let hr = ok.h.to_radians();
        Self::from_oklab(Oklab {
            l: ok.l,
            a: ok.c * hr.cos(),
            b: ok.c * hr.sin(),
            alpha: ok.a,
        })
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

fn hue_degrees(r: f32, g: f32, b: f32, max: f32, delta: f32) -> f32 {
    let raw = if max == r {
        ((g - b) / delta).rem_euclid(6.0)
    } else if max == g {
        (b - r) / delta + 2.0
    } else {
        (r - g) / delta + 4.0
    };
    (raw * 60.0).rem_euclid(360.0)
}

fn hue_sector_rgb(h: f32, c: f32, x: f32) -> (f32, f32, f32) {
    if h < 1.0 {
        (c, x, 0.0)
    } else if h < 2.0 {
        (x, c, 0.0)
    } else if h < 3.0 {
        (0.0, c, x)
    } else if h < 4.0 {
        (0.0, x, c)
    } else if h < 5.0 {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    }
}

fn srgb_to_linear(v: f32) -> f32 {
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn srgb_u8_to_linear(c: u8) -> f32 {
    srgb_to_linear(f32::from(c) / 255.0)
}

fn linear_to_srgb(v: f32) -> f32 {
    if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

fn linear_to_srgb_u8(v: f32) -> u8 {
    let c = v.clamp(0.0, 1.0);
    (linear_to_srgb(c) * 255.0).round().clamp(0.0, 255.0) as u8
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
    fn oklch_and_oklab_roundtrip() {
        let orig = Color::from_srgb_u8(99, 102, 241, 255);
        let back = Color::from_oklch(orig.to_oklch());
        let back_lab = Color::from_oklab(orig.to_oklab());
        assert!((orig.r - back.r).abs() < 1e-4);
        assert!((orig.g - back.g).abs() < 1e-4);
        assert!((orig.b - back.b).abs() < 1e-4);
        assert!((orig.r - back_lab.r).abs() < 1e-4);
    }

    #[test]
    fn hsl_and_hsb_roundtrip() {
        let orig = Color::from_srgb_u8(236, 72, 153, 200);
        let from_hsl = Color::from_hsl(orig.to_hsl());
        let from_hsb = Color::from_hsb(orig.to_hsb());
        assert!((orig.r - from_hsl.r).abs() < 1e-3);
        assert!((orig.g - from_hsl.g).abs() < 1e-3);
        assert!((orig.b - from_hsl.b).abs() < 1e-3);
        assert!((orig.a - from_hsl.a).abs() < 1e-3);
        assert!((orig.r - from_hsb.r).abs() < 1e-3);
        assert!((orig.g - from_hsb.g).abs() < 1e-3);
        assert!((orig.b - from_hsb.b).abs() < 1e-3);
    }

    #[test]
    fn display_p3_roundtrip_and_gamut_mapping() {
        // Pure Display P3 green is outside sRGB gamut!
        let p3_green = LinearDisplayP3 {
            r: 0.0,
            g: 1.0,
            b: 0.0,
            a: 1.0,
        };
        let as_srgb = Color::from_display_p3(p3_green);
        assert!(!as_srgb.is_in_srgb_gamut());
        assert!(as_srgb.is_in_p3_gamut());

        let back_p3 = as_srgb.to_display_p3();
        assert!((back_p3.r - p3_green.r).abs() < 1e-4);
        assert!((back_p3.g - p3_green.g).abs() < 1e-4);
        assert!((back_p3.b - p3_green.b).abs() < 1e-4);

        let mapped = as_srgb.gamut_map_srgb();
        assert!(mapped.is_in_srgb_gamut());
        let orig_l = as_srgb.to_oklch().l;
        let mapped_l = mapped.to_oklch().l;
        assert!((orig_l - mapped_l).abs() < 0.02);

        // Non-finite inputs must always map to finite in-gamut values.
        let inf_mapped =
            Color::rgba(f32::INFINITY, f32::NAN, f32::NEG_INFINITY, 1.0).gamut_map_srgb();
        assert!(inf_mapped.is_in_srgb_gamut());
        assert_eq!(inf_mapped, Color::rgba(1.0, 0.0, 0.0, 1.0));
    }

    #[test]
    fn wcag_contrast_bw() {
        let ratio = Color::WHITE.contrast_ratio(Color::BLACK);
        assert!((ratio - 21.0).abs() < 1e-3);
    }
}
