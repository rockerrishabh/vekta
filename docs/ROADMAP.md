# Vekta Roadmap

Phased delivery plan targeting **Windows** and **Web (WASM)** first, followed by **Linux** and **macOS**. Every phase ends with clear, testable **exit criteria** and maps to a GitHub Milestone (see [GITHUB_WORKFLOW.md](./GITHUB_WORKFLOW.md)).

```mermaid
flowchart LR
    P0["Phase 0: Spikes & Repo Setup"] --> P1["Phase 1: Core Canvas & .vekta"]
    P1 --> P2["Phase 2: Layout, Systems & Effects"]
    P2 --> P3["Phase 3: Draw, Color, Type & Export"]
    P3 --> P4["Phase 4: Prototyping & Dev Mode"]
    P4 --> P5["Phase 5: BYOK AI, MCP & Plugins"]
    P5 --> P6["Phase 6: v1.0 Polish, Linux & macOS"]
```

---

## Phase 0 — Day-1 Foundations & Architecture Spikes (`v0.0.x`) ✅ Complete

**Goal**: Lock the UI shell and rendering backend with real benchmarks; establish full GitHub Day-1 automation and hosting skeleton.

- [x] Initialize Git repo (SHA-256), dual `MIT OR Apache-2.0` license, `CONTRIBUTING.md`, `CODE_OF_CONDUCT.md`, `SECURITY.md`, GitHub Issue/PR templates, labels, Milestones, Discussions, Private Vulnerability Reporting
- [x] Set up CI (`ci.yml` SHA-pinned Actions, Dependabot)
- [x] Set up Cloudflare Pages / `mdBook` skeleton for `vekta.rockerrishabh.me` (`/` landing, `/app` stub, `/docs` `mdBook`, `_headers`, `_redirects`)
- [x] Execute **Track A (Renderer + Text)** & **Track B (UI Shell)** spikes ([SPIKE_RESULTS.md](./SPIKE_RESULTS.md), tag `spike/phase-0-results`)
- [x] Accept `ADR-0002` (`egui`/`eframe 0.38.1` + 5 guardrails) and `ADR-0003` (`vello 0.12.1` + custom WGSL + `vello_cpu 0.5.0` + `parley 0.14.0`, aligned on `wgpu 30`)

**Exit Criteria**: Met on `2027-01-02`.

---

## Phase 1 — Core Engine, Canvas & `.vekta` MVP (`v0.1.0`)

**Goal**: A genuinely usable offline vector & UI canvas on **both Windows and Web**, with reliable save/open/undo.

- Workspace scaffold (via `cargo add`): `vekta-color`, `vekta-vector`, `vekta-core`, `vekta-render`, `vekta-text`, `vekta-io`, `vekta-tools`, `vekta-ui`, `vekta-platform`, `vekta-app-desktop`, `vekta-app-web`, `vekta-cli`
- `SlotMap` arena scene graph + Transactional **Command Bus** + **Inverse-Delta Patch Stack** undo/redo
- Infinite pan/zoom canvas, spatial index (R-tree/BVH), rulers/guides, smart snapping, marquee & deep selection
- Primitives (Rect w/ corner smoothing, Ellipse/arc, Polygon, Star, Line, Arrow), Frames, Groups, Pages
- Initial **Vector Networks** + Pen tool (`P`) + basic vector editing
- Linear-light RGBA pipeline (sRGB default), solid fills, linear/radial gradients, basic strokes, drop shadow, layer blur
- Basic Text tool (`T`) with bundled **Inter/Noto** fallback fonts & Windows system font discovery
- Native **`.vekta` ZIP archive** (manifest + CBOR/MessagePack + SHA-256 assets) + `.vekta.json` export + PNG/JPG/WebP export
- Desktop autosave journal + native file dialogs; Web **OPFS** autosave + **File System Access API** (download/upload fallback)
- Dark/Light/High-Contrast themes, Figma-compatible default shortcuts, Command Palette (`Ctrl/Cmd+/`), Fluent i18n keys, `AccessKit` baseline
- First automated GitHub Release (`v0.1.0`): Windows portable `.exe` + SHA-256 + live Web build at `vekta.rockerrishabh.me/app`

**Exit Criteria**: Can design a multi-screen wireframe in Vekta on Windows & Web, save as `.vekta`, reopen cleanly with zero data loss, undo/redo complex edits, export PNG/JPG, hold 60 FPS on `S1_ui_dense` (10k nodes), **and pass all `ADR-0002` UI gates** (IME & non-Latin text input, on-canvas text editing, 10k-row layers panel, HiDPI scaling, screen reader basics).

---

## Phase 2 — Auto Layout, Core Systems, Booleans & Blend Modes (`v0.2.0`)

**Goal**: Daily-driver UI layout and vector editing parity.

- **Constraints** + full **Flex Auto Layout** (wrap, gaps, padding, 9-point + baseline align, Hug/Fill/Fixed, min/max, absolute positioning, canvas stacking, interactive drag handles)
- Complete **Vector Network Edit Mode** (bend, paint bucket regions, cut, heal, join/split, per-vertex radii/caps) + non-destructive **Boolean ops** (Union, Subtract, Intersect, Exclude, Flatten, Outline Stroke, Simplify/Offset)
- **Sections**, **Alpha/Vector/Luminance Masks**, **Multi-edit**, **Select Matching Layers**, batch rename (regex)
- Rich text spans, paragraph spacing/indent, lists, truncation, vertical trim
- Image fills with crop transform & color adjustments; full **Blend Modes**; Inner Shadow & Background Blur; Angular & Diamond gradients; individual borders & dashes
- **Local Styles** (Color, Text, Effect, Grid)
- **Components, Instances & Variants** (overrides, reset, push, swap)
- **SVG import & export** (faithful round-trip for vector art)
- Windows installer (NSIS or WiX `.msi`) added to GitHub Releases

**Exit Criteria**: Can build a complete responsive multi-page UI kit using Auto Layout, Components, Variants, Styles, Masks, and Booleans, and export clean SVG.

---

## Phase 3 — Figma Draw, Modern Effects, Display P3, Advanced Type & Variables (`v0.3.0`)

**Goal**: Full visual fidelity and modern Figma 2025–2026 design features.

- **Modern Effects**: **Progressive Blur**, **Glass / Refraction**, **Noise & Texture** procedural fills/effects
- **Figma Draw**: **Variable-width strokes**, **Vector brushes**, **Multi-vector patterns**, Freehand **Pencil / Marker / Highlighter**
- **Grid Auto Layout** (rows/cols, `fr`/fixed/hug tracks, col-span/row-span)
- **Color Management**: Full **Display P3** document profile, **OKLCH/OKLab** picker & gradient interpolation, WCAG contrast checker, ICC profile embedding on export
- **Advanced Typography**: **Variable font** axis sliders, **OpenType** feature controls, **Text on Path**, **RTL/BiDi/CJK** shaping, user font upload/embedding in `.vekta`, Web opt-in **Local Font Access API** (Chromium)
- **Design Systems+**: **Variables & Modes** (color/number/string/boolean, aliasing, scoping), **Component Properties** (boolean/text/instance swap/preferred values), **Nested Instances**, **Component Slots**
- **PDF vector export** (embedded fonts), **Slices**, batch export presets

**Exit Criteria**: Visual parity passes `S4_effects_parity` and `S5_typography_color`; full token-driven multi-mode design system works offline.

---

## Phase 4 — Prototyping, Dev Mode & Local Libraries (`v0.4.0`)

**Goal**: Close the loop from design → interactive prototype → developer handoff, plus light FigJam helpers.

- **Prototyping Engine (`vekta-proto`)**: Flows, Triggers, Actions, **Variables & Conditionals**, Overlays, Scrolling (fixed/sticky), **Smart Animate** (easing + springs), Device frames, Interactive Player
- **Dev Mode (`vekta-codegen`)**: Inspect mode, Ready-for-Dev markers, persistent Measure/Redlines, Annotations, codegen (**CSS, Tailwind, SVG, React/JSX, SwiftUI, Kotlin/Compose**) honoring Variables & Styles
- **Offline Local Libraries**: Attach local `.vekta` files as read-only component/style/variable libraries with update prompts
- Light FigJam overlap: **Sticky notes** & **Connectors**

**Exit Criteria**: Can wire a variable-driven interactive prototype, play it smoothly on Windows & Web, and hand off Ready-for-Dev specs & Tailwind/SwiftUI/Kotlin snippets completely offline.

---

## Phase 5 — BYOK AI Design Agent, Desktop MCP & WASM Plugins (`v0.5.0`)

**Goal**: Deep extensibility and AI-assisted design with zero vendor lock-in.

- **WASM Plugin Sandbox (`vekta-plugin`)**: Uniform Windows & Web runtime, capability manifests, fuel/memory limits, undo-grouped Command Bus bindings, plugin UI panels, starter SDK templates (Rust + AssemblyScript)
- **BYOK AI Agent (`vekta-ai`)**: OpenAI, Anthropic, Gemini, OpenRouter, custom OpenAI-compatible endpoints, local Ollama/LM Studio
  - Full Command-Bus tool calling with atomic undoable transactions & **Preview / Approve** mode
  - **Vision Feedback Loop**: frame/selection PNG snapshots for layout critique & self-correction
  - Windows Credential Manager (`keyring`) + Web session-only / encrypted `localStorage`
- **Desktop MCP Server (`vekta-mcp`)**: Exposes Vekta's command bus and snapshot tools to external AI clients over local stdio/localhost

**Exit Criteria**: Both the built-in BYOK agent (including Ollama offline) and an external MCP client can create, modify, visually inspect, and undo multi-step designs safely.

---

## Phase 6 — `v1.0.0` Stabilization, Linux & macOS

**Goal**: Production maturity, performance hardening, packaging, and cross-platform expansion.

- Full accessibility audit, performance tuning (50k+ node stress scenes), fuzzing for `.vekta`/SVG parsers, security audit
- Stable `.vekta` v1 format specification & backwards-compatibility test suite
- `winget` manifest & SignPath OSS free code-signing evaluation for Windows releases
- **Linux** desktop build (Wayland/X11, Flatpak/AppImage/tarball)
- **macOS** desktop build (Metal via `wgpu`, Universal `.dmg` / Homebrew cask)
- Comprehensive `mdBook` user guide, tutorials, plugin SDK handbook, and AI/MCP recipes

**Exit Criteria**: `v1.0.0` released across Windows, Web, Linux, and macOS with complete docs and zero critical P0/P1 bugs.
