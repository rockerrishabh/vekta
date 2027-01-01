//! Shared deterministic Phase 0 spike scene fixtures (`S1`–`S5`) and
//! benchmark report schema for evaluating Vekta rendering backends.

use serde::{Deserialize, Serialize};

/// Target document color profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ColorProfile {
    /// Standard sRGB gamut.
    Srgb,
    /// Wide-gamut Display P3.
    DisplayP3,
}

/// Linear-light RGBA color (`0.0..=1.0` nominal; Display P3 may exceed sRGB bounds).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Color {
    /// Red channel (linear light).
    pub r: f32,
    /// Green channel (linear light).
    pub g: f32,
    /// Blue channel (linear light).
    pub b: f32,
    /// Alpha channel (`0.0` transparent .. `1.0` opaque).
    pub a: f32,
}

impl Color {
    /// Construct a linear RGBA color.
    pub const fn rgba(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }

    /// Construct an opaque color from sRGB bytes, converted to linear light.
    pub fn from_srgb_u8(r: u8, g: u8, b: u8, a: u8) -> Self {
        fn to_linear(c: u8) -> f32 {
            let v = f32::from(c) / 255.0;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        }
        Self {
            r: to_linear(r),
            g: to_linear(g),
            b: to_linear(b),
            a: f32::from(a) / 255.0,
        }
    }

    /// Convert linear RGBA to 8-bit sRGB bytes for rasterizers expecting sRGB.
    pub fn to_srgb_u8(self) -> [u8; 4] {
        fn to_srgb(v: f32) -> u8 {
            let c = v.clamp(0.0, 1.0);
            let s = if c <= 0.003_130_8 {
                c * 12.92
            } else {
                1.055 * c.powf(1.0 / 2.4) - 0.055
            };
            (s * 255.0).round().clamp(0.0, 255.0) as u8
        }
        [
            to_srgb(self.r),
            to_srgb(self.g),
            to_srgb(self.b),
            (self.a.clamp(0.0, 1.0) * 255.0).round() as u8,
        ]
    }
}

/// 2D point.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Point {
    /// X coordinate in scene pixels.
    pub x: f32,
    /// Y coordinate in scene pixels.
    pub y: f32,
}

/// Simple rectangle bounds.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    /// Left X.
    pub x: f32,
    /// Top Y.
    pub y: f32,
    /// Width.
    pub w: f32,
    /// Height.
    pub h: f32,
}

/// Vector path command (subset matching vector network flattened contours).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum PathCmd {
    /// Move cursor to `(x, y)`.
    MoveTo(Point),
    /// Straight segment to `(x, y)`.
    LineTo(Point),
    /// Cubic Bézier segment with two control points and endpoint.
    CubicTo(Point, Point, Point),
    /// Close current subpath.
    Close,
}

/// Geometry primitive carried by a scene node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ShapeKind {
    /// Rounded rectangle (with optional squircle smoothing factor).
    RoundedRect {
        /// Bounding rectangle.
        rect: Rect,
        /// Corner radius.
        radius: f32,
        /// Corner smoothing (`0.0` circular .. `0.6` iOS squircle).
        smoothing: f32,
    },
    /// Axis-aligned ellipse.
    Ellipse {
        /// Center X.
        cx: f32,
        /// Center Y.
        cy: f32,
        /// Horizontal radius.
        rx: f32,
        /// Vertical radius.
        ry: f32,
    },
    /// Arbitrary path / vector network contour.
    Path {
        /// Path commands.
        commands: Vec<PathCmd>,
    },
    /// Text layout stub for typography & color benchmarks.
    TextStub {
        /// Origin X.
        x: f32,
        /// Origin Y.
        y: f32,
        /// Font size in px.
        font_size: f32,
        /// Weight axis value (`100.0..=900.0`).
        weight: f32,
        /// Sample string.
        content: String,
    },
}

/// Gradient stop.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct GradientStop {
    /// Normalized position (`0.0..=1.0`).
    pub offset: f32,
    /// Stop color.
    pub color: Color,
}

/// Fill paint definition.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Fill {
    /// Solid color fill.
    Solid(Color),
    /// Linear gradient.
    LinearGradient {
        /// Start point.
        start: Point,
        /// End point.
        end: Point,
        /// Stops.
        stops: Vec<GradientStop>,
    },
    /// Radial gradient.
    RadialGradient {
        /// Center point.
        center: Point,
        /// Radius.
        radius: f32,
        /// Stops.
        stops: Vec<GradientStop>,
    },
    /// Angular (conic) gradient.
    AngularGradient {
        /// Center point.
        center: Point,
        /// Stops.
        stops: Vec<GradientStop>,
    },
    /// Diamond gradient.
    DiamondGradient {
        /// Center point.
        center: Point,
        /// Radius.
        radius: f32,
        /// Stops.
        stops: Vec<GradientStop>,
    },
    /// Procedural noise / grain texture overlay.
    NoiseTexture {
        /// Base color.
        base: Color,
        /// Grain scale.
        scale: f32,
        /// Density (`0.0..=1.0`).
        density: f32,
    },
}

/// Stroke definition.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Stroke {
    /// Stroke color.
    pub color: Color,
    /// Nominal width in px.
    pub width: f32,
    /// Optional variable-width profile samples along the path.
    pub variable_widths: Vec<f32>,
}

/// Compositing blend modes tracked for Figma parity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BlendMode {
    /// Normal source-over.
    Normal,
    /// Multiply.
    Multiply,
    /// Screen.
    Screen,
    /// Overlay.
    Overlay,
    /// Darken.
    Darken,
    /// Lighten.
    Lighten,
    /// Soft light.
    SoftLight,
    /// Difference.
    Difference,
}

/// Visual effect stack entry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Effect {
    /// Outer drop shadow.
    DropShadow {
        /// X offset.
        dx: f32,
        /// Y offset.
        dy: f32,
        /// Blur radius.
        blur: f32,
        /// Spread radius.
        spread: f32,
        /// Shadow color.
        color: Color,
    },
    /// Inner shadow.
    InnerShadow {
        /// X offset.
        dx: f32,
        /// Y offset.
        dy: f32,
        /// Blur radius.
        blur: f32,
        /// Shadow color.
        color: Color,
    },
    /// Uniform Gaussian layer blur.
    LayerBlur {
        /// Blur radius.
        radius: f32,
    },
    /// Backdrop blur.
    BackgroundBlur {
        /// Blur radius.
        radius: f32,
    },
    /// Directional progressive blur.
    ProgressiveBlur {
        /// Start radius.
        start_radius: f32,
        /// End radius.
        end_radius: f32,
    },
    /// Modern optical glass / refraction effect.
    GlassRefraction {
        /// Apparent depth.
        depth: f32,
        /// Frost amount.
        frost: f32,
    },
}

/// Single drawable node in a deterministic spike fixture scene.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SceneNode {
    /// Stable node identifier.
    pub id: u32,
    /// Shape primitive.
    pub shape: ShapeKind,
    /// Optional fill paint.
    pub fill: Option<Fill>,
    /// Optional stroke paint.
    pub stroke: Option<Stroke>,
    /// Node opacity (`0.0..=1.0`).
    pub opacity: f32,
    /// Blend mode.
    pub blend_mode: BlendMode,
    /// Attached effects.
    pub effects: Vec<Effect>,
    /// Whether this node acts as a clip mask for following content.
    pub is_mask: bool,
}

/// Complete deterministic test scene.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Scene {
    /// Canonical scene name (`S1_ui_dense`, etc.).
    pub name: String,
    /// Logical canvas width.
    pub width: u32,
    /// Logical canvas height.
    pub height: u32,
    /// Background color.
    pub background: Color,
    /// Target color profile.
    pub color_profile: ColorProfile,
    /// Ordered draw list.
    pub nodes: Vec<SceneNode>,
}

/// Standard JSON benchmark record produced by every Track A candidate.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BenchmarkReport {
    /// Candidate backend identifier (e.g., `tiny-skia`, `vello_cpu`, `wgpu-vello`).
    pub backend: String,
    /// Scene name.
    pub scene: String,
    /// Total nodes in scene.
    pub node_count: usize,
    /// Number of measured frames/iterations.
    pub iterations: usize,
    /// Output width in pixels.
    pub width: u32,
    /// Output height in pixels.
    pub height: u32,
    /// Average frame time in milliseconds.
    pub frame_ms_avg: f64,
    /// Median (p50) frame time in milliseconds.
    pub frame_ms_p50: f64,
    /// 95th-percentile frame time in milliseconds.
    pub frame_ms_p95: f64,
    /// Derived average FPS (`1000.0 / frame_ms_avg`).
    pub fps_avg: f64,
    /// Free-form backend notes (e.g., unsupported effects).
    pub notes: String,
}

impl BenchmarkReport {
    /// Construct a report from measured frame durations in milliseconds.
    pub fn from_samples(
        backend: impl Into<String>,
        scene: &Scene,
        mut samples_ms: Vec<f64>,
        notes: impl Into<String>,
    ) -> Self {
        samples_ms.sort_by(|a, b| a.total_cmp(b));
        let iterations = samples_ms.len();
        let sum: f64 = samples_ms.iter().sum();
        let avg = if iterations == 0 {
            0.0
        } else {
            sum / iterations as f64
        };
        let p50 = percentile(&samples_ms, 0.50);
        let p95 = percentile(&samples_ms, 0.95);
        let fps = if avg > 0.0 { 1000.0 / avg } else { 0.0 };

        Self {
            backend: backend.into(),
            scene: scene.name.clone(),
            node_count: scene.nodes.len(),
            iterations,
            width: scene.width,
            height: scene.height,
            frame_ms_avg: avg,
            frame_ms_p50: p50,
            frame_ms_p95: p95,
            fps_avg: fps,
            notes: notes.into(),
        }
    }
}

fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let idx = ((sorted.len() - 1) as f64 * p).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

/// Tiny deterministic xorshift64 PRNG so fixtures need zero extra crates.
#[derive(Debug, Clone)]
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed.max(1))
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn next_f32(&mut self) -> f32 {
        ((self.next_u64() >> 40) as f32) / ((1u64 << 24) as f32)
    }

    fn next_u8(&mut self) -> u8 {
        (self.next_u64() & 0xff) as u8
    }
}

/// Generate all five standard Phase 0 benchmark scenes.
pub fn all_scenes() -> Vec<Scene> {
    vec![
        s1_ui_dense(),
        s2_ui_stress(),
        s3_vector_complex(),
        s4_effects_parity(),
        s5_typography_color(),
    ]
}

/// `S1_ui_dense`: 10,000 rounded rects, ellipses, strokes in a 1920x1080 grid.
pub fn s1_ui_dense() -> Scene {
    let mut rng = Rng::new(0x51_01_DE_5E);
    let (width, height) = (1920u32, 1080u32);
    let count = 10_000usize;
    let mut nodes = Vec::with_capacity(count);

    for i in 0..count {
        let col = (i % 100) as f32;
        let row = (i / 100) as f32;
        let x = 16.0 + col * 18.8;
        let y = 16.0 + row * 10.4;
        let w = 14.0 + rng.next_f32() * 6.0;
        let h = 7.0 + rng.next_f32() * 3.0;
        let fill = Color::from_srgb_u8(
            60 + (rng.next_u8() % 180),
            60 + (rng.next_u8() % 180),
            80 + (rng.next_u8() % 175),
            235,
        );
        let shape = if i % 7 == 0 {
            ShapeKind::Ellipse {
                cx: x + w * 0.5,
                cy: y + h * 0.5,
                rx: w * 0.45,
                ry: h * 0.45,
            }
        } else {
            ShapeKind::RoundedRect {
                rect: Rect { x, y, w, h },
                radius: 2.0 + rng.next_f32() * 3.0,
                smoothing: 0.4,
            }
        };
        let stroke = (i % 3 == 0).then(|| Stroke {
            color: Color::from_srgb_u8(255, 255, 255, 64),
            width: 1.0,
            variable_widths: Vec::new(),
        });
        nodes.push(SceneNode {
            id: i as u32,
            shape,
            fill: Some(Fill::Solid(fill)),
            stroke,
            opacity: 0.85 + rng.next_f32() * 0.15,
            blend_mode: BlendMode::Normal,
            effects: Vec::new(),
            is_mask: false,
        });
    }

    Scene {
        name: "S1_ui_dense".to_string(),
        width,
        height,
        background: Color::from_srgb_u8(30, 30, 32, 255),
        color_profile: ColorProfile::Srgb,
        nodes,
    }
}

/// `S2_ui_stress`: 50,000 mixed shapes across 200 simulated artboards.
pub fn s2_ui_stress() -> Scene {
    let mut rng = Rng::new(0x52_57_2E_55);
    let (width, height) = (1920u32, 1080u32);
    let artboards = 200usize;
    let per_board = 250usize;
    let mut nodes = Vec::with_capacity(artboards * per_board);

    for b in 0..artboards {
        let bx = ((b % 20) as f32) * 95.0 + 10.0;
        let by = ((b / 20) as f32) * 106.0 + 10.0;
        for j in 0..per_board {
            let id = (b * per_board + j) as u32;
            let x = bx + rng.next_f32() * 82.0;
            let y = by + rng.next_f32() * 92.0;
            let s = 4.0 + rng.next_f32() * 8.0;
            let fill = Color::from_srgb_u8(rng.next_u8(), rng.next_u8(), rng.next_u8(), 200);
            let shape = if j % 5 == 0 {
                ShapeKind::Ellipse {
                    cx: x + s * 0.5,
                    cy: y + s * 0.5,
                    rx: s * 0.5,
                    ry: s * 0.5,
                }
            } else {
                ShapeKind::RoundedRect {
                    rect: Rect { x, y, w: s, h: s },
                    radius: 1.5,
                    smoothing: 0.0,
                }
            };
            nodes.push(SceneNode {
                id,
                shape,
                fill: Some(Fill::Solid(fill)),
                stroke: None,
                opacity: 1.0,
                blend_mode: BlendMode::Normal,
                effects: Vec::new(),
                is_mask: false,
            });
        }
    }

    Scene {
        name: "S2_ui_stress".to_string(),
        width,
        height,
        background: Color::from_srgb_u8(24, 24, 26, 255),
        color_profile: ColorProfile::Srgb,
        nodes,
    }
}

/// `S3_vector_complex`: curved Bézier networks, stars, and variable-width strokes.
pub fn s3_vector_complex() -> Scene {
    let mut rng = Rng::new(0x53_BE_C7_02);
    let (width, height) = (1920u32, 1080u32);
    let mut nodes = Vec::with_capacity(400);

    for i in 0..400usize {
        let cx = 80.0 + ((i % 25) as f32) * 72.0;
        let cy = 80.0 + ((i / 25) as f32) * 60.0;
        let r = 18.0 + rng.next_f32() * 14.0;
        let lobes = 5 + (i % 4);
        let mut cmds = Vec::with_capacity(lobes + 2);
        for k in 0..lobes {
            let a0 = (k as f32 / lobes as f32) * std::f32::consts::TAU;
            let a1 = ((k + 1) as f32 / lobes as f32) * std::f32::consts::TAU;
            let am = (a0 + a1) * 0.5;
            let p0 = Point {
                x: cx + a0.cos() * r,
                y: cy + a0.sin() * r,
            };
            let c1 = Point {
                x: cx + am.cos() * (r * 0.35),
                y: cy + am.sin() * (r * 0.35),
            };
            let c2 = Point {
                x: cx + am.cos() * (r * 1.45),
                y: cy + am.sin() * (r * 1.45),
            };
            let p1 = Point {
                x: cx + a1.cos() * r,
                y: cy + a1.sin() * r,
            };
            if k == 0 {
                cmds.push(PathCmd::MoveTo(p0));
            }
            cmds.push(PathCmd::CubicTo(c1, c2, p1));
        }
        cmds.push(PathCmd::Close);

        let fill = Color::from_srgb_u8(
            90 + (rng.next_u8() % 160),
            70 + (rng.next_u8() % 160),
            120 + (rng.next_u8() % 135),
            190,
        );
        nodes.push(SceneNode {
            id: i as u32,
            shape: ShapeKind::Path { commands: cmds },
            fill: Some(Fill::Solid(fill)),
            stroke: Some(Stroke {
                color: Color::from_srgb_u8(245, 245, 250, 220),
                width: 1.5,
                variable_widths: vec![0.5, 2.5, 1.0, 3.0, 0.75],
            }),
            opacity: 0.92,
            blend_mode: BlendMode::Normal,
            effects: Vec::new(),
            is_mask: false,
        });
    }

    Scene {
        name: "S3_vector_complex".to_string(),
        width,
        height,
        background: Color::from_srgb_u8(20, 22, 28, 255),
        color_profile: ColorProfile::Srgb,
        nodes,
    }
}

/// `S4_effects_parity`: shadows, blurs, progressive blur, glass, noise, gradients, blends.
pub fn s4_effects_parity() -> Scene {
    let (width, height) = (1920u32, 1080u32);
    let mut nodes = Vec::new();
    let mut id = 0u32;

    let fills = vec![
        Fill::LinearGradient {
            start: Point { x: 80.0, y: 120.0 },
            end: Point { x: 380.0, y: 360.0 },
            stops: vec![
                GradientStop {
                    offset: 0.0,
                    color: Color::from_srgb_u8(99, 102, 241, 255),
                },
                GradientStop {
                    offset: 1.0,
                    color: Color::from_srgb_u8(236, 72, 153, 255),
                },
            ],
        },
        Fill::RadialGradient {
            center: Point { x: 600.0, y: 240.0 },
            radius: 160.0,
            stops: vec![
                GradientStop {
                    offset: 0.0,
                    color: Color::from_srgb_u8(56, 189, 248, 255),
                },
                GradientStop {
                    offset: 1.0,
                    color: Color::from_srgb_u8(30, 58, 138, 255),
                },
            ],
        },
        Fill::AngularGradient {
            center: Point { x: 960.0, y: 240.0 },
            stops: vec![
                GradientStop {
                    offset: 0.0,
                    color: Color::from_srgb_u8(245, 158, 11, 255),
                },
                GradientStop {
                    offset: 0.5,
                    color: Color::from_srgb_u8(16, 185, 129, 255),
                },
                GradientStop {
                    offset: 1.0,
                    color: Color::from_srgb_u8(245, 158, 11, 255),
                },
            ],
        },
        Fill::DiamondGradient {
            center: Point {
                x: 1320.0,
                y: 240.0,
            },
            radius: 150.0,
            stops: vec![
                GradientStop {
                    offset: 0.0,
                    color: Color::from_srgb_u8(244, 63, 94, 255),
                },
                GradientStop {
                    offset: 1.0,
                    color: Color::from_srgb_u8(88, 28, 135, 255),
                },
            ],
        },
        Fill::NoiseTexture {
            base: Color::from_srgb_u8(48, 52, 64, 255),
            scale: 1.5,
            density: 0.45,
        },
    ];

    for (idx, fill) in fills.into_iter().enumerate() {
        let x = 80.0 + (idx as f32) * 355.0;
        let effects = match idx {
            0 => vec![Effect::DropShadow {
                dx: 0.0,
                dy: 16.0,
                blur: 32.0,
                spread: 0.0,
                color: Color::from_srgb_u8(0, 0, 0, 140),
            }],
            1 => vec![Effect::InnerShadow {
                dx: 0.0,
                dy: 6.0,
                blur: 14.0,
                color: Color::from_srgb_u8(255, 255, 255, 110),
            }],
            2 => vec![Effect::LayerBlur { radius: 12.0 }],
            3 => vec![Effect::ProgressiveBlur {
                start_radius: 0.0,
                end_radius: 28.0,
            }],
            _ => vec![Effect::GlassRefraction {
                depth: 18.0,
                frost: 0.35,
            }],
        };
        nodes.push(SceneNode {
            id,
            shape: ShapeKind::RoundedRect {
                rect: Rect {
                    x,
                    y: 120.0,
                    w: 300.0,
                    h: 240.0,
                },
                radius: 28.0,
                smoothing: 0.6,
            },
            fill: Some(fill),
            stroke: Some(Stroke {
                color: Color::from_srgb_u8(255, 255, 255, 90),
                width: 1.5,
                variable_widths: Vec::new(),
            }),
            opacity: 1.0,
            blend_mode: BlendMode::Normal,
            effects,
            is_mask: false,
        });
        id += 1;
    }

    let blends = [
        BlendMode::Normal,
        BlendMode::Multiply,
        BlendMode::Screen,
        BlendMode::Overlay,
        BlendMode::Darken,
        BlendMode::Lighten,
        BlendMode::SoftLight,
        BlendMode::Difference,
    ];
    for (idx, blend) in blends.into_iter().enumerate() {
        let cx = 180.0 + (idx as f32) * 220.0;
        nodes.push(SceneNode {
            id,
            shape: ShapeKind::Ellipse {
                cx,
                cy: 640.0,
                rx: 90.0,
                ry: 90.0,
            },
            fill: Some(Fill::Solid(Color::from_srgb_u8(59, 130, 246, 210))),
            stroke: None,
            opacity: 0.9,
            blend_mode: BlendMode::Normal,
            effects: Vec::new(),
            is_mask: false,
        });
        id += 1;
        nodes.push(SceneNode {
            id,
            shape: ShapeKind::Ellipse {
                cx: cx + 48.0,
                cy: 675.0,
                rx: 90.0,
                ry: 90.0,
            },
            fill: Some(Fill::Solid(Color::from_srgb_u8(249, 115, 22, 210))),
            stroke: None,
            opacity: 0.9,
            blend_mode: blend,
            effects: Vec::new(),
            is_mask: false,
        });
        id += 1;
    }

    Scene {
        name: "S4_effects_parity".to_string(),
        width,
        height,
        background: Color::from_srgb_u8(18, 19, 24, 255),
        color_profile: ColorProfile::DisplayP3,
        nodes,
    }
}

/// `S5_typography_color`: Display P3 / OKLCH ramp swatches and text stubs.
pub fn s5_typography_color() -> Scene {
    let (width, height) = (1920u32, 1080u32);
    let mut nodes = Vec::new();
    let mut id = 0u32;

    // Wide color swatch strip (linear interpolation demo)
    for i in 0..24usize {
        let t = i as f32 / 23.0;
        let x = 80.0 + (i as f32) * 73.0;
        nodes.push(SceneNode {
            id,
            shape: ShapeKind::RoundedRect {
                rect: Rect {
                    x,
                    y: 80.0,
                    w: 66.0,
                    h: 180.0,
                },
                radius: 10.0,
                smoothing: 0.4,
            },
            fill: Some(Fill::Solid(Color::rgba(
                (t * 1.15).clamp(0.0, 1.0),
                (0.5 + 0.5 * (t * std::f32::consts::TAU).sin()).clamp(0.0, 1.0),
                (1.0 - t * 0.9).clamp(0.0, 1.0),
                1.0,
            ))),
            stroke: None,
            opacity: 1.0,
            blend_mode: BlendMode::Normal,
            effects: Vec::new(),
            is_mask: false,
        });
        id += 1;
    }

    let samples = [
        ("Vekta Typography — Variable Weight 300", 300.0, 32.0),
        (
            "Vekta Typography — Variable Weight 400 (fi fl ffi)",
            400.0,
            40.0,
        ),
        (
            "Vekta Typography — Variable Weight 600 (0123456789)",
            600.0,
            48.0,
        ),
        ("Vekta Typography — Variable Weight 800", 800.0, 56.0),
        ("RTL Sample: مرحبا بكم في فيكتا", 400.0, 40.0),
        ("CJK Sample: こんにちは世界・矢量设计", 400.0, 40.0),
    ];
    for (idx, (text, weight, size)) in samples.into_iter().enumerate() {
        nodes.push(SceneNode {
            id,
            shape: ShapeKind::TextStub {
                x: 80.0,
                y: 360.0 + (idx as f32) * 100.0,
                font_size: size,
                weight,
                content: text.to_string(),
            },
            fill: Some(Fill::Solid(Color::from_srgb_u8(242, 244, 248, 255))),
            stroke: None,
            opacity: 1.0,
            blend_mode: BlendMode::Normal,
            effects: Vec::new(),
            is_mask: false,
        });
        id += 1;
    }

    Scene {
        name: "S5_typography_color".to_string(),
        width,
        height,
        background: Color::from_srgb_u8(16, 17, 22, 255),
        color_profile: ColorProfile::DisplayP3,
        nodes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scenes_have_expected_counts_and_roundtrip_json() {
        let scenes = all_scenes();
        assert_eq!(scenes.len(), 5);
        assert_eq!(scenes[0].nodes.len(), 10_000);
        assert_eq!(scenes[1].nodes.len(), 50_000);
        for scene in &scenes {
            let json = serde_json::to_string(scene).expect("serialize scene");
            let decoded: Scene = serde_json::from_str(&json).expect("deserialize scene");
            assert_eq!(decoded.name, scene.name);
            assert_eq!(decoded.nodes.len(), scene.nodes.len());
        }
    }

    #[test]
    fn benchmark_report_stats() {
        let scene = s1_ui_dense();
        let report = BenchmarkReport::from_samples("test", &scene, vec![10.0, 20.0, 30.0], "ok");
        assert!((report.frame_ms_avg - 20.0).abs() < 1e-6);
        assert!((report.frame_ms_p50 - 20.0).abs() < 1e-6);
        assert!((report.fps_avg - 50.0).abs() < 1e-6);
    }
}
