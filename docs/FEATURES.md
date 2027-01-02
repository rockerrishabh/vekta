# Vekta Feature Parity Matrix (Figma Design)

Exhaustive checklist of Figma Design features tracked for **full offline parity**. Every feature maps to a target phase in [ROADMAP.md](./ROADMAP.md).

**Status legend**: `Planned` (not yet started) · `Spike` (evaluated in Phase 0) · `In Progress` · `Done` · `Out of Scope`

---

## 1. Canvas, Navigation & Workspace Chrome

| Feature | Details | Phase | Status |
| :--- | :--- | :--- | :--- |
| Infinite canvas | Smooth pan/zoom (trackpad, wheel, Space+drag, zoom presets, Fit All / Fit Selection, Zoom to 100%) | P1 | In Progress |
| Multiple pages & dividers | Create, rename, reorder, duplicate, delete pages; page divider rows; per-page background color | P1 | In Progress |
| Rulers & guides | Horizontal/vertical rulers, draggable guides, snap to guides, lock/hide guides, clear guides | P1 | Planned |
| Smart snapping & spacing guides | Edge/center/baseline alignment, equal spacing measurement badges, distance redlines (`Alt`/`Option`) | P1 | Planned |
| Pixel grid & layout grids | Subpixel preview, pixel grid on high zoom, Column/Row/Grid layout overlays (count, type, gutter, margin, color) | P1–P2 | Planned |
| Multi-window / document tabs | Tabbed local documents (Desktop + Web), restore session on launch | P1 | Planned |
| Dark, Light & High-Contrast themes | Figma-style neutral dark default, light mode, high-contrast accessibility mode | P0–P1 | In Progress |
| Quick Actions / Command Palette | `Ctrl/Cmd+/` fuzzy search over all commands, tools, plugins, styles, and AI actions | P1 | In Progress |
| Figma-compatible keymap | Default Figma shortcuts + customizable JSON keymap table later | P1 | Planned |
| Accessibility (`AccessKit`) | Screen reader tree, full keyboard navigation, focus indicators, reduced motion | P0–P1 | Spike |
| i18n-ready copy | English v0.x backed by Fluent message keys | P1 | Planned |
| Outline mode & View toggles | Wireframe/outline view (`Ctrl/Cmd+Y`), clip content preview, mask outlines, frame outlines, multi-view | P1–P2 | Planned |

---

## 2. Selection, Transform & Hierarchy

| Feature | Details | Phase | Status |
| :--- | :--- | :--- | :--- |
| Selection modes | Click, marquee (contain/intersect), deep-select (`Ctrl/Cmd+Click`), group-select, lasso selection | P1 | In Progress |
| Select matching / same | Select Same Fill, Stroke, Effect, Font, Text Properties, Instance, **Select Matching Layers** | P2 | Planned |
| **Multi-edit** | Simultaneous property editing, transform, align, and text editing across matching layers | P2 | Planned |
| Transform & geometry | X/Y/W/H, rotation, flip H/V, lock aspect ratio, transform origin, relative math in numeric inputs (`+16`, `*2`, `/3`) | P1 | In Progress |
| Scrubbable numeric inputs | Drag labels to scrub values; Shift for 10x step; Arrow nudging (small/big nudge configurable) | P1 | Planned |
| Scale tool (`K`) | Proportional scaling of geometry, strokes, corners, shadows, blurs, and text together | P1 | Planned |
| Alignment & distribution | Align L/C/R/T/M/B, distribute H/V, tidy up, smart selection drag-to-swap & spacing adjust | P1 | Planned |
| Layer tree | Nested expand/collapse, search/filter, drag reorder, lock/hide, rename (`Ctrl/Cmd+R` batch rename w/ regex & numbering) | P1 | In Progress |
| Grouping & containers | Groups, Frames (clip content, resize independent), **Sections** (canvas organization + ready-for-dev status) | P1–P2 | In Progress |
| Masks | Alpha masks, **Vector masks**, **Luminance masks**, toggle mask outline | P2 | Planned |
| Slices | Export-only slice regions independent of layer bounds | P3 | Planned |
| Copy / Paste | Internal clipboard, Copy/Paste properties (`Alt+Ctrl+C/V`), Copy as SVG/PNG/CSS, Paste over selection, Paste to replace | P1–P3 | Planned |

---

## 3. Shapes, Vector Networks & Figma Draw

| Feature | Details | Phase | Status |
| :--- | :--- | :--- | :--- |
| Primitive shapes | Rectangle (per-corner radius + **corner smoothing / squircle**), Ellipse (arc/start/sweep/inner ratio), Polygon (count + radius), Star (count + inner ratio + radius), Line, Arrow | P1 | In Progress |
| **Vector Networks** | True graph model (multi-segment vertices, T-junctions, shared edges, closed regions with independent fills & winding rules) | P1 | In Progress |
| Pen tool (`P`) & Vector Edit mode | Place vertices, drag cubic handles, Bend tool, Paint Bucket (region fill), Cut tool, Delete & Heal, Join/Split, handle mirroring modes (mirror angle & length, mirror angle, no mirroring) | P1–P2 | In Progress |
| Per-vertex & per-segment control | Per-vertex corner radius & stroke caps; per-segment stroke weights & curves | P2 | Planned |
| Boolean operations | Union, Subtract, Intersect, Exclude (non-destructive boolean groups + Flatten) | P2 | Planned |
| Outline Stroke & Flatten | Expand strokes (incl. variable-width/dashed/caps) into editable vector shapes | P2 | Planned |
| Simplify / Smooth / Offset Path | Curve simplification, smoothing, path inset/outset | P2 | Planned |
| **Variable-width strokes** | Width profile points along paths (taper, dynamic calligraphy, custom width curves) | P3 | Planned |
| **Vector brushes** | Textured, scatter, and stretch brushes along vector paths (Figma Draw parity) | P3 | Planned |
| **Multi-vector patterns** | Repeating vector tile/pattern fills with scale, spacing, angle, offset controls | P3 | Planned |
| Freehand drawing tools | **Pencil**, **Marker**, **Highlighter** with pressure/smoothing & optional brush styling | P3 | Planned |
| Light FigJam overlap | **Sticky notes** (auto-sizing colored notes) & **Connectors** (elbow/curved/straight snapped arrows) | P4 | Planned |

---

## 4. Paints, Color Management, Effects & Blend Modes

| Feature | Details | Phase | Status |
| :--- | :--- | :--- | :--- |
| Linear-light compositing | Internal f32 linear RGBA pipeline for accurate blending, blurs, and lighting | P0–P1 | In Progress |
| Color profiles | **sRGB** & **Display P3** document color profiles with gamut mapping & ICC export | P1–P3 | In Progress |
| Color pickers & models | Hex, RGB, HSL, HSB, **OKLCH**, OKLab, Display P3; eyedropper (`I`); contrast checker (WCAG AA/AAA) | P1–P3 | In Progress |
| Multiple stacked fills & strokes | Arbitrary ordered lists of fills and strokes per node, each with visibility, opacity, and blend mode | P1 | Planned |
| Gradient fills & strokes | Linear, Radial, Angular, Diamond; interactive on-canvas handles; interpolation in sRGB/Linear/P3/OKLab/OKLCH | P1–P3 | Planned |
| Image & video-frame fills | Fill/Fit/Crop/Tile modes, crop transform handles, adjustments (exposure, contrast, saturation, temperature, tint, highlights, shadows), rotate 90° | P2 | Planned |
| Stroke controls | Inside / Center / Outside align; individual side borders (top/right/bottom/left); dash/gap arrays; miter limit; round/square/butt caps; arrow/triangle/diamond/circle terminal caps; round/bevel/miter joins | P1–P2 | Planned |
| Drop & Inner Shadows | X/Y, blur, spread, color, show-behind-transparent-areas toggle | P1 | Planned |
| Layer & Background Blur | Uniform Gaussian layer blur and backdrop blur | P1–P2 | Planned |
| **Progressive Blur** | Linear and radial directional gradient blur (start/end radius + interactive handles) | P3 | Planned |
| **Glass / Refraction Effect** | Optical refraction, depth, dispersion/chromatic tint, frost, specular light angle (modern Figma Glass) | P3 | Planned |
| **Noise & Texture Fills/Effects** | Monotone, duotone, multitone procedural noise; organic/paper/grain textures with scale, density, opacity | P3 | Planned |
| Blend Modes | Normal, Darken, Multiply, Color Burn, Linear Burn, Lighten, Screen, Color Dodge, Linear Dodge, Overlay, Soft Light, Hard Light, Difference, Exclusion, Hue, Saturation, Color, Luminosity, Pass Through | P2 | Planned |

---

## 5. Layout Systems & Responsive Resizing

| Feature | Details | Phase | Status |
| :--- | :--- | :--- | :--- |
| Constraints | Horizontal (Left, Right, L+R, Center, Scale) & Vertical (Top, Bottom, T+B, Center, Scale); ignore constraints with `Ctrl/Cmd` resize | P1 | Planned |
| **Flex Auto Layout** | Horizontal/Vertical flow, Wrap, gap & cross-axis wrap gap, individual padding, 9-point alignment + text baseline, packed vs. space-between, Fixed/Hug/Fill sizing, Min/Max width & height, **Absolute position**, canvas stacking order (first/last on top), strokes included/excluded in layout, interactive on-canvas spacing/padding drag handles | P2 | Planned |
| **Grid Auto Layout** | Explicit rows/columns (`fixed`, `fr`, `hug`/auto), row/column gaps, item **col-span / row-span**, cell placement & alignment | P2–P3 | Planned |
| Ignore / Auto-convert | `Shift+A` wrap in Auto Layout, remove Auto Layout, preserve visual bounds on toggle | P2 | Planned |

---

## 6. Typography & Text

| Feature | Details | Phase | Status |
| :--- | :--- | :--- | :--- |
| Text tool (`T`) & modes | Auto-width, Auto-height, Fixed-size boxes; inline editing with full cursor/selection/word-jump/clipboard/IME | P1 | In Progress |
| Rich text spans | Mixed font family, weight, size, color, decoration, case, spacing within a single text node | P2 | Planned |
| Paragraph & box controls | Horizontal/vertical alignment, line height (auto/px/%), letter spacing (px/%), paragraph spacing, paragraph indent, hanging punctuation, list styles (bulleted, numbered, nested) | P2 | Planned |
| Truncation & vertical trim | Max lines with ellipsis (`...`), cap-height / baseline vertical trim | P2 | Planned |
| Case & decoration | Uppercase, Lowercase, Title Case, Small Caps, Underline, Strikethrough, Superscript/Subscript | P2 | Planned |
| **Variable Fonts** | Live sliders for `wght`, `wdth`, `slnt`, `ital`, `opsz`, and arbitrary custom font axes | P3 | Planned |
| **OpenType Features** | Ligatures, contextual alternates, tabular/lining/oldstyle numerals, fractions, stylistic sets (`ss01`–`ss20`), ordinals | P3 | Planned |
| **Text on Path** | Attach editable text directly to any vector path with offset, alignment, and flip controls | P3 | Planned |
| **RTL / BiDi / CJK shaping** | Unicode bidirectional layout, Arabic/Hebrew shaping, CJK line-breaking & vertical metrics fallback | P3 | Planned |
| Font discovery & embedding | Windows system fonts, bundled open-source fallback (**Inter / Noto**), user font upload/embed in `.vekta`, Web opt-in **Local Font Access API** (Chromium), missing-font substitution modal | P1–P3 | In Progress |

---

## 7. Design Systems (Styles, Components, Variables & Libraries)

| Feature | Details | Phase | Status |
| :--- | :--- | :--- | :--- |
| Local Styles | Paint/Color, Text, Effect, and Layout Grid styles; folders via `/` naming; create/edit/detach/apply | P2 | Planned |
| Components & Instances | Main component creation, detached instances, reset individual/all overrides, push changes to main, go to main, swap instance | P2 | Planned |
| Variants & Component Sets | Multi-axis variant matrix, automatic property parsing, visual grid framing, variant picker in inspector | P2 | Planned |
| Component Properties | Boolean (visibility), Text (content), Instance Swap (+ **Preferred Values**), Variant properties | P2–P3 | Planned |
| Nested Instances | Expose selected nested instance properties directly on the parent component inspector | P3 | Planned |
| **Component Slots** | Dedicated replaceable content slot regions inside components without detaching | P3 | Planned |
| **Variables & Modes** | Collections with **Color, Number, String, Boolean** types; multiple **Modes** (e.g., Light/Dark, Compact/Cozy, Brand A/B); **aliasing** (variable → variable); **scoping** (restrict where a variable appears); bind to fills, strokes, opacity, corner radius, spacing, width/height, typography, visibility, variant props | P3 | Planned |
| Code Syntax for Variables | Store Web/CSS, iOS, Android variable names for Dev Mode codegen | P4 | Planned |
| Assets Panel & Local Libraries | Searchable local component/style/variable browser; attach **another local `.vekta` file** as a read-only offline library with manual update prompts (no cloud!) | P3–P4 | Planned |

---

## 8. Prototyping & Interactive Preview

| Feature | Details | Phase | Status |
| :--- | :--- | :--- | :--- |
| Prototype Flows | Multiple starting frames per page, flow names & descriptions, visual noodle wiring | P4 | Planned |
| Triggers | On Click/Tap, On Drag, While Hovering, While Pressing, Key/Gamepad, Mouse Enter/Leave/Down/Up, After Delay | P4 | Planned |
| Actions | Navigate to, Change to (variant), Open Overlay, Swap Overlay, Close Overlay, Scroll to, Back, Open Link (safe prompt), **Set Variable**, **Conditional (`if/else`)**, Multiple chained actions | P4 | Planned |
| Transitions & **Smart Animate** | Instant, Dissolve, Move in/out, Push, Slide in/out, **Smart Animate** matching layers across frames; easing curves (linear, ease, custom cubic-bezier, **spring physics**) | P4 | Planned |
| Overlays & Scrolling | Centered/manual/relative overlay placement, background dim/click-outside-to-close; overflow scroll (vertical/horizontal/both), **Fixed / Sticky** scroll position elements | P4 | Planned |
| Interactive Player | Built-in preview window/modal + device frame presets (Desktop, iOS, Android, Responsive resize), restart flow, hotspot hints, variable debugger | P4 | Planned |

---

## 9. Dev Mode & Handoff

| Feature | Details | Phase | Status |
| :--- | :--- | :--- | :--- |
| Dev Mode toggle | Clean read-only inspect workspace (`Shift+D`) with **Ready for Dev** section/frame status markers | P4 | Planned |
| Measure & Redlines | Hover distances, pin persistent measurements between layers, padding/gap visualization | P4 | Planned |
| Annotations | Attach structured dev notes & pinned property callouts directly to layers/frames | P4 | Planned |
| Codegen | Copy-ready **CSS**, **Tailwind CSS**, **SVG**, **React/JSX**, **SwiftUI**, **Kotlin/Jetpack Compose** honoring Variables & Styles | P4 | Planned |
| Asset Export | Per-node/slice export presets (1x/2x/3x/custom, w/h constraints, suffix), batch export dialog, inspect embedded assets | P3–P4 | Planned |

---

## 10. File Format, Import/Export & Persistence

| Feature | Details | Phase | Status |
| :--- | :--- | :--- | :--- |
| Native `.vekta` format | Single-file ZIP: `manifest.json` + binary CBOR/MessagePack scene graph + SHA-256 content-addressed images/fonts + `preview.png` | P1 | Planned |
| `.vekta.json` export/import | Human-readable JSON dump for inspection, debugging, and Git diffs | P1 | Planned |
| SVG import & export | Clean semantic SVG output; faithful SVG import mapped to vector networks & groups | P2–P3 | Planned |
| Raster import & export | PNG, JPG, WebP (with ICC profiles for Display P3) | P1–P3 | Planned |
| PDF export | Vector PDF output with embedded fonts & selectable text | P3 | Planned |
| Autosave & Crash Recovery | Desktop journal + snapshot; Web **OPFS** journal + snapshot; recovery prompt after crash | P1–P2 | Planned |
| Web File Access | **File System Access API** (direct in-place `.vekta` save/open on Chromium) + download/upload fallback elsewhere | P1–P2 | Planned |

---

## 11. Offline Plugins / Scripting & BYOK AI Agent

| Feature | Details | Phase | Status |
| :--- | :--- | :--- | :--- |
| **WASM Plugin Sandbox** | Uniform WebAssembly runtime (Windows + Web), capability manifest, fuel/memory limits, undo-grouped Command Bus API | P5 | Planned |
| Plugin UI panels | Declarative/sandboxed plugin inspector panel rendered inside Vekta chrome | P5 | Planned |
| **BYOK AI Design Agent** | OpenAI, Anthropic, Gemini, OpenRouter, any OpenAI-compatible endpoint, Ollama/LM Studio; see [AI_AGENT.md](./AI_AGENT.md) | P5 | Planned |
| Full Command-Bus Tools | AI can create/modify/query/layout/style/component/variable/prototype/export anything in the doc | P5 | Planned |
| Preview / Approve & Undo | Atomic undoable transactions + optional visual diff/approve before commit | P5 | Planned |
| Vision Feedback Loop | Agent captures PNG snapshot of frame/selection to critique & self-correct layouts | P5 | Planned |
| Local Desktop **MCP Server** | `vekta-mcp` exposes Vekta's command bus + snapshots to external AI clients | P5 | Planned |

---

## 12. Explicitly Out of Scope

- Auth, user accounts, cloud storage, team permissions
- Multiplayer real-time collaboration / CRDT sync
- `.fig` file import or export
- Vekta-hosted AI proxies, cloud services, or telemetry
