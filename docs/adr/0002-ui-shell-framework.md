# ADR-0002: UI Shell / Editor Chrome Framework

- **Status**: Accepted
- **Date**: 2027-01-02 (Proposed 2027-01-01; accepted after Phase 0 Track B spike)

## Context
Vekta needs a pure-Rust UI shell for Windows and Web/WASM with zero JS bridge overhead, smooth canvas embedding, virtualized large layer trees, Figma-like density, Dark/Light/High-Contrast themes, Fluent i18n keys, and `AccessKit` accessibility. Building a custom retained-mode toolkit first would force us to re-solve text input, focus, layout, and accessibility before improving the core vector editor.

In Phase 0 Track B ([SPIKE_RESULTS.md](../SPIKE_RESULTS.md)):
- **`eframe 0.38.1` / `egui 0.38.1` + `egui-wgpu`** aligned cleanly on **`wgpu 30`** (exact match with `vello 0.12.1`), bundled `accesskit 0.25.2` + `web_screen_reader`, provided built-in `show_rows` virtualization, `DragValue` scrubbable inputs, color picker, and compiled to **6.54 MB raw / 2.60 MB gzipped** WASM (`wasm-opt -Oz`).
- **`iced 0.14.0`** compiled smaller (**1.13 MB gzip**) but pulled **`wgpu 27.0.1`** (3 majors behind Vello), duplicated older font/OS stacks (`cosmic-text 0.15`, `skrifa 0.37`, `harfrust 0.3.2`, `kurbo 0.10.4`, `windows 0.58`), lacked default `AccessKit`, and had no built-in virtualized scroll list.
- `dioxus` relies on DOM/WebView2 (diverging from `ADR-0001`), while `floem` and `gpui` remain separate/experimental for unified `wgpu 30` + `vello` Web embedding.

## Decision
Accept **`egui` / `eframe 0.38.1` + `egui-wgpu`** as Vekta's Phase 1+ editor chrome framework, subject to **5 mandatory guardrails**:

1. **Strict isolation**: Zero `egui` types in `vekta-core`, `vekta-tools`, or `vekta-render`. **Only `vekta-ui` depends on `egui`.**
2. **Independent canvas pipelines**: `vekta-render` owns its own `wgpu` pipelines and is embedded into `vekta-ui` through a paint callback or texture handle.
3. **Coordinated `wgpu` upgrades**: Do **not** bump `wgpu` ahead of `egui-wgpu` (and `vello`). Note: `wgpu 31` released Dec 2026, so `wgpu` upgrades wait for `egui-wgpu`. Enforce duplicate checks via `cargo tree -d`.
4. **Phase 1 exit verification gates**: Before Phase 1 closes, test and pass:
   - IME and non-Latin text input
   - On-canvas text editing
   - A **10,000-row** virtualized layers panel
   - HiDPI / fractional display scaling
   - Screen reader (`AccessKit`) basics
5. **Revisit trigger**: Revisit this ADR if any Phase 1 gate above fails and cannot be solved cleanly with a custom widget inside `vekta-ui`.

## Consequences
- Positive: Fastest path to a polished, accessible Windows + Web editor; exact `wgpu 30` sharing with Vello; easy incremental custom-widget overrides inside `vekta-ui`.
- Negative: `wgpu` major upgrades track `egui-wgpu` release cadence; immediate-mode styling requires intentional token discipline to achieve Figma-grade polish.
