# Vekta System Architecture

This document defines Vekta's technical architecture for **Windows** and **Web (WASM)** first, with clean portability boundaries for **Linux** and **macOS** later.

> [!NOTE]
> The **UI shell framework** and **rendering backend** are intentionally abstracted behind traits and will be finalized by the Phase 0 benchmark suite in [SPIKE_PLAN.md](./SPIKE_PLAN.md).

---

## 1. High-Level Layered Architecture

```mermaid
flowchart TB
    subgraph Surfaces["Surfaces (Entry Points)"]
        WIN["vekta-app-desktop (Windows; later Linux/macOS)"]
        WEB["vekta-app-web (WASM / Browser)"]
        CLI["vekta-cli (headless export, validate, bench)"]
        MCP["vekta-mcp (desktop local MCP server)"]
    end

    subgraph UI["UI & Interaction Layer"]
        SHELL["vekta-ui (UI-shell trait + winner of Phase 0 spike)"]
        TOOLS["vekta-tools (select, pen, vector edit, frame, text, draw, proto)"]
        THEMES["Tokens & Themes (Dark / Light / High-Contrast) + Fluent i18n + AccessKit"]
    end

    subgraph Agents["Extensibility & AI"]
        AI["vekta-ai (BYOK providers, tool runner, vision snapshots)"]
        PLUGIN["vekta-plugin (WASM capability sandbox)"]
    end

    subgraph Engine["Platform-Agnostic Core Engine"]
        CMD["Command Bus & Transaction Manager (Inverse-Delta Undo/Redo)"]
        DOC["vekta-core (SlotMap Scene Graph, Components, Variables, Styles, Proto)"]
        LAYOUT["vekta-layout (Constraints, Flex Auto Layout, Grid Auto Layout)"]
        VEC["vekta-vector (Vector Networks, Booleans, Variable Strokes, Brushes)"]
        COLOR["vekta-color (Linear-light, sRGB, Display P3, OKLCH)"]
        TEXT["vekta-text (Shaping, Variable Fonts, OpenType, Text-on-Path, Fallback)"]
    end

    subgraph IO["Rendering & Persistence Boundaries"]
        RENDER["vekta-render (RenderBackend trait + Phase 0 spike winner + CPU fallback)"]
        FMT["vekta-io (.vekta ZIP/CBOR, .vekta.json, SVG/PDF/PNG/JPG/WebP)"]
        STORE["vekta-platform (Files, Keyring, Fonts, OPFS/FS Access API, HTTP)"]
    end

    WIN --> SHELL
    WEB --> SHELL
    CLI --> FMT
    CLI --> CMD
    MCP --> CMD

    SHELL --> TOOLS
    SHELL --> THEMES
    TOOLS --> CMD
    AI --> CMD
    AI --> RENDER
    PLUGIN --> CMD

    CMD --> DOC
    DOC --> LAYOUT
    DOC --> VEC
    DOC --> COLOR
    DOC --> TEXT
    DOC --> RENDER
    DOC --> FMT

    WIN --> STORE
    WEB --> STORE
    AI --> STORE
    FMT --> STORE
    TEXT --> STORE
```

---

## 2. Planned Cargo Workspace Layout

When Phase 0/1 scaffolding begins (using `cargo add` strictly), the monorepo will follow this crate breakdown:

| Crate | Platform | Responsibility |
| :--- | :--- | :--- |
| `vekta-color` | All | Linear-light color math, sRGB / Display P3 profiles, OKLCH/OKLab/HSL/HSB/Hex conversion & gradient interpolation |
| `vekta-vector` | All | Vector network graph (vertices/segments/loops/regions), Bézier math, boolean ops, stroke expansion, variable-width strokes, brushes, hit-testing |
| `vekta-core` | All | `SlotMap` arena scene graph, nodes, styles, components/variants/slots, variables & modes, prototyping graph, command definitions, inverse-delta patches, undo/redo transactions |
| `vekta-layout` | All | Constraint solver, Flexbox Auto Layout (wrap, min/max, absolute, hug/fill/fixed), CSS-Grid-style Grid Auto Layout, layout invalidation cache |
| `vekta-text` | All | Font database & fallback chain, BiDi/RTL/CJK shaping, OpenType features, variable font axes, rich text spans, lists, truncation, text-on-path layout |
| `vekta-io` | All | `.vekta` ZIP archive read/write (manifest + CBOR/MessagePack + SHA-256 content-addressed assets), `.vekta.json` export, SVG/PDF/PNG/JPG/WebP import & export |
| `vekta-render` | All | `RenderBackend` trait, display-list compiler, damage/dirty-rect tracking, spatial index (R-tree/BVH), zoom/pan tile & layer caches, effects graph, snapshot export for AI vision |
| `vekta-tools` | All | Interactive canvas state machines (Select, Move, Scale, Pen, Vector Network Edit, Shape, Frame, Auto Layout drag handles, Text, Draw/Brush, Comment/Sticky, Connector, Measure, Prototype wire) |
| `vekta-ui` | All | Editor chrome behind UI-shell boundary, Figma-compatible shortcut dispatcher, Fluent i18n keys, Dark/Light/High-Contrast design tokens, AccessKit semantics |
| `vekta-proto` | All | Interactive prototype runtime: trigger evaluation, conditional expressions, variable mutation, overlay stack, scroll simulation, Smart Animate spring/easing interpolator |
| `vekta-codegen` | All | Dev Mode inspector & code generators (CSS, Tailwind, SVG, React/JSX, SwiftUI, Kotlin/Compose) + measurement/redline engine |
| `vekta-plugin` | All | Uniform WebAssembly (WASM) sandbox runtime, host API bindings, capability manifest enforcement, plugin undo grouping |
| `vekta-ai` | All | BYOK provider adapters (OpenAI, Anthropic, Gemini, OpenRouter, OpenAI-compatible, Ollama/LM Studio), streaming agent loop, command-bus tool definitions, vision snapshot integration |
| `vekta-platform` | Trait + impls | Platform abstraction for file open/save, autosave/crash recovery, secret storage, font discovery, clipboard, HTTP fetch, timers |
| `vekta-mcp` | Desktop | Local MCP server exposing Vekta's command bus & snapshot API to external AI clients |
| `vekta-cli` | Desktop | Headless automation binary: export, inspect, validate `.vekta`, run renderer/layout benchmarks |
| `vekta-app-desktop` | Windows (later Linux/macOS) | Native desktop entrypoint, windowing, menu integration, OS file associations, Windows Credential Manager |
| `vekta-app-web` | Web (WASM) | Browser entrypoint (`wasm32-unknown-unknown`), OPFS autosave, File System Access API + fallback, Local Font Access API |
| `xtask` | Dev | Repo automation tasks (packaging helpers, benchmark orchestration, parity report checks) |

### Dependency Direction Rules
- `vekta-color`, `vekta-vector`, `vekta-core`, `vekta-layout`, `vekta-text`, `vekta-proto`, `vekta-codegen` **must never** depend on windowing, OS, browser, or UI shell crates.
- Only `vekta-app-desktop`, `vekta-app-web`, `vekta-mcp`, and `vekta-cli` depend on platform-specific implementations of `vekta-platform`.
- All mutations to document state **must** flow through the Command Bus — UI gestures, keyboard shortcuts, plugins, the BYOK AI agent, and the MCP server share the exact same contract.

---

## 3. Document Model, Command Bus & Undo/Redo

### 3.1 Arena / Generational Scene Graph (`SlotMap`)
- Every entity (`NodeId`, `PageId`, `StyleId`, `VariableId`, `VariableCollectionId`, `CollectionModeId`, `ComponentId`, `AssetId`, `FlowId`, `FontId`) uses a strongly typed generational key (`slotmap`).
- Zero `Rc<RefCell<...>>` cycles, cache-friendly contiguous storage, O(1) lookup/validation, deterministic serialization.
- Children are stored as ordered `Vec<NodeId>` (or small-vec) with cached parent pointer and dirty flags (`LAYOUT_DIRTY`, `GEOMETRY_DIRTY`, `PAINT_DIRTY`, `BOUNDS_DIRTY`).
- Spatial indexing: incremental R-tree/BVH updated only for dirty subtrees to keep hit-testing, marquee selection, snapping, and viewport culling fast at 10k–100k+ nodes.

### 3.2 Transactional Command Bus & Inverse-Delta Patch Stack
- Every mutation is expressed as a serializable **Command** inside a **Transaction**.
- Executing a transaction produces a list of atomic **Forward Patches** and exact **Inverse Patches** (e.g., `SetTransform { id, old, new }`, `InsertChild { parent, index, node }`, `UpdateVectorRegion { ... }`).
- **Undo** replays inverse patches in reverse order; **Redo** replays forward patches.
- **Benefits**:
  - **Low memory footprint**: stores deltas, not full document clones.
  - **Atomic grouping**: interactive drag operations, multi-step AI edits, and plugin runs collapse into a single undo entry.
  - **Preview / Approve for AI**: an agent transaction can run in a staged overlay (or apply + auto-rollback on reject) so the user can visually inspect changes before committing.
  - **Crash-recovery journal**: committed transaction batches append sequentially to an autosave log before full archive compaction.

---

## 4. Color Management Pipeline

- **Internal working space**: **Linear-light floating point** (f32 RGBA) for physically accurate alpha compositing, blurs, lighting/glass effects, and gradients.
- **Document color profiles**:
  - **sRGB** (default for maximum web/device consistency)
  - **Display P3** (wide gamut, with gamut mapping/soft-clipping on sRGB surfaces and exports)
- **Supported color models & pickers**: Hex, RGB, HSL, HSB, **OKLCH**, OKLab, Display P3.
- **Gradient interpolation modes**: sRGB, Linear sRGB, Display P3, OKLab, OKLCH (shorter/longer hue).
- **Exports**: Embed ICC profile metadata when exporting PNG/JPG/WebP/PDF from Display P3 documents.

---

## 5. Vector Networks & Geometry Engine (`vekta-vector`)

Unlike simple SVG paths, Vekta models Figma-style **Vector Networks**:
- Graph of **vertices**, **segments** (straight, quadratic, cubic Bézier with mirrored/asymmetric/independent handle modes), and closed **regions** (with independent fill rules & paints).
- Multiple segments can meet at a single vertex (T-junctions, meshes, shared edges).
- Per-vertex properties: corner radius, stroke cap override.
- Per-segment properties: stroke weight/taper/variable-width profile (Figma Draw), brush assignment.
- **Operations**: Flatten, Outline Stroke, Join/Split, Bend, Boolean Union/Subtract/Intersect/Exclude (non-destructive boolean groups + destructive flatten), simplify, offset path.

---

## 6. Layout Engine (`vekta-layout`)

- **Constraints**: Left, Right, Left+Right, Center, Scale (both horizontal and vertical axes) relative to parent frame.
- **Flex Auto Layout**: Direction (H/V), Wrap, Gap (row/column), Padding (individual sides), Alignment (9-point + baseline), Distribution (packed / space-between), Sizing (Fixed, Hug, Fill), Min/Max width & height, Absolute positioning override, Canvas stacking order (first-on-top / last-on-top), Strokes included/excluded in layout.
- **Grid Auto Layout**: Explicit column/row tracks (fixed, `fr`, hug/auto), gaps, cell spans (col-span/row-span), alignment per cell and grid container.
- **Caching**: Memoized layout pass keyed by dirty flags and parent constraints so resizing one frame never recomputes untouched pages.

---

## 7. Typography & Font Architecture (`vekta-text`)

- **Engine**: Evaluate `parley` + `skrifa`/`harfrust` vs. `cosmic-text` during Phase 0 renderer/text spike; keep behind `vekta-text` trait.
- **Features**: Variable font axes (weight, width, slant, optical size, custom axes), OpenType features (ligatures, tabular/oldstyle nums, stylistic sets, fractions, small caps), BiDi/RTL/CJK shaping, mixed inline rich-text spans, bulleted/numbered lists, truncation (`...` + max lines), line height/letter spacing/paragraph spacing/indent, vertical trim/baseline, **Text on Path**.
- **Font Discovery & Fallback Strategy**:
  1. **Embedded fonts in `.vekta`** (user-uploaded or explicitly embedded for exact portability)
  2. **System fonts**:
     - Windows: OS font enumeration (e.g., `fontdb` / DirectWrite)
     - Web: Opt-in **Local Font Access API** on Chromium browsers
  3. **Bundled open-source fallback fonts** (e.g., **Inter** + **Noto Sans** subsets) shipped with Vekta so rendering never collapses to tofu boxes
  4. **Missing-font resolver UI**: flags missing families with non-destructive substitute preview and one-click replace/upload.

---

## 8. Rendering Boundary (`vekta-render`)

- `RenderBackend` trait accepts a **compiled `SceneGraph` / `DisplayList`** (independent of `wgpu`, Vello, Skia, or CPU).
- Key requirements (tested in [SPIKE_PLAN.md](./SPIKE_PLAN.md)):
  - **60 FPS** interactive pan/zoom & drag at **10k+ nodes**
  - **WebGL2 / CPU fallback** when WebGPU/compute shaders are unavailable
  - **Effects pipeline**: Drop shadow, inner shadow, layer blur, background blur, **progressive blur** (linear/radial gradient mask), **glass / refraction** (normal/displacement + chromatic/specular pass), **noise & texture fills** (procedural shaders/tiled textures), blend modes (all standard Porter-Duff + separable CSS/Figma modes), alpha/luminance/vector masks
  - **Headless snapshot rendering**: `render_region_to_png(node_id_or_rect, scale)` used by both export (`vekta-io`) and the **BYOK AI vision feedback loop** (`vekta-ai`).

---

## 9. Native File Format (`.vekta`) & I/O

Vekta does **not** import or export `.fig`. Its native offline format is a **single-file ZIP archive** with extension `.vekta`:

```text
my-design.vekta (ZIP archive)
├── manifest.json             # format_version, app_version, title, color_profile, created_at, page index, thumbnail ref
├── document.cbor             # binary CBOR (or MessagePack — finalized in Phase 1) scene graph, styles, components, variables, flows
├── preview.png               # optional quick-look thumbnail
├── assets/
│   ├── <sha256>.png          # content-addressed deduplicated raster images
│   ├── <sha256>.webp
│   └── <sha256>.svg
└── fonts/
    └── <sha256>.ttf          # optional user-uploaded / embedded fonts
```

- **Human-readable export**: Optional `.vekta.json` export/import for debugging, inspection, or Git diffing.
- **Format migrations**: Strict `format_version` integer in `manifest.json` with deterministic forward migration functions (`v1 -> v2 -> ...`).
- **Interchange formats**:
  - **Import**: SVG, PNG, JPG, WebP, GIF/animated frame extract (later), `.vekta.json`
  - **Export**: SVG (clean semantic output), PDF (vector + embedded fonts), PNG, JPG, WebP (1x/2x/3x/custom scale & suffix presets, batch slice export)

---

## 10. Offline Persistence & Autosave (`vekta-platform`)

| Concern | Windows Desktop (later Linux/macOS) | Web (WASM) |
| :--- | :--- | :--- |
| **Document Open / Save** | Native OS file dialogs + OS `.vekta` association + recent files list | **File System Access API** (direct in-place `.vekta` save/open on Chromium); automatic download/upload fallback in Firefox/Safari |
| **Autosave & Crash Recovery** | Rolling journal file + compacted snapshot in OS app-data dir | **OPFS** (Origin Private File System) storing incremental journal + recovery snapshot |
| **BYOK Secret Storage** | Windows Credential Manager via `keyring` crate | Session-only memory by default, or opt-in encrypted `localStorage` (passphrase-derived) |
| **Font Access** | OS system fonts + bundled fallbacks + uploaded | Bundled fallbacks + uploaded + opt-in Local Font Access API (Chromium) |
| **AI Networking** | Direct HTTPS (`reqwest`) to user's configured provider or `localhost` Ollama/LM Studio | Direct browser `fetch` to CORS-enabled providers or local endpoint (no Vekta proxy) |
| **External Agent Bridge** | Local **MCP server** (`vekta-mcp`) over stdio / localhost | Not available inside browser sandbox (desktop-only) |

---

## 11. Plugin & Scripting Sandbox (`vekta-plugin`)

- **Runtime**: Uniform **WebAssembly (WASM)** sandbox across both Windows and Web (desktop: e.g., `wasmtime` / `wasmi` evaluated in Phase 5; web: native browser WebAssembly worker/instance).
- **Language-agnostic SDK**: Authors can build plugins in Rust, TypeScript (AssemblyScript), Go (TinyGo), Zig, or C.
- **Capability-based manifest** (`vekta-plugin.json`): Explicit permissions such as `document:read`, `document:write`, `selection:read`, `export:raster`, `ui:panel`, `network:none` (default offline).
- **Safety**: CPU fuel/timeout limits, memory caps, strict isolation — every plugin action executes through the Command Bus and collapses into a labeled undo step.

---

## 12. UX, Accessibility, Themes & Localization

- **Keyboard Shortcuts**: Figma-compatible defaults from day 1 (`V`, `F`, `R`, `O`, `L`, `P`, `T`, `Shift+A`, `Ctrl/Cmd+G`, `Alt+Ctrl+G`, `Ctrl/Cmd+D`, `Ctrl/Cmd+/` command palette, etc.), designed around a serializable keymap table for customizable JSON keymaps later.
- **Accessibility**: `AccessKit` semantics, full keyboard navigation across panels/layers/canvas controls, focus rings, reduced-motion respect, and a **High-Contrast** theme — baked into Phase 1 and the UI shell spike rubric.
- **Theming**: **Dark** (Figma-style neutral dark default) and **Light** themes from day 1 driven by semantic design tokens.
- **Localization (i18n)**: English-only copy for `v0.x`, wired through **i18n-ready message keys** (Fluent `.ftl` design) so community translations drop in without rewriting UI code.
