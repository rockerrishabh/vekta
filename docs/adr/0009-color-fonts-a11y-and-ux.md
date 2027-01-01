# ADR-0009: Linear/Display P3 Color, Font Strategy, AccessKit, i18n & Themes

- **Status**: Accepted
- **Date**: 2027-01-01

## Context
Color fidelity, font reliability across Windows and Web, accessibility, localization readiness, and theme polish are hard to retrofit into a design tool after Phase 1.

## Decision
- **Color Management**: Internal **linear-light RGBA** pipeline supporting **sRGB** and **Display P3** document profiles, plus Hex/RGB/HSL/HSB/**OKLCH**/OKLab/Display P3 pickers and gradient interpolation.
- **Fonts**: Resolve in order: (1) embedded fonts in `.vekta` (user-uploaded), (2) OS system fonts on Windows or opt-in **Local Font Access API** on Chromium Web, (3) bundled open-source fallback fonts (**Inter / Noto**), (4) missing-font substitution UI.
- **Shortcuts**: **Figma-compatible** defaults backed by a serializable keymap table (customizable JSON keymaps later).
- **Accessibility**: `AccessKit` semantics, full keyboard navigation, and a **High-Contrast** theme baked into Phase 0 UI spike & Phase 1.
- **Localization**: English-only copy in `v0.x`, wired through **Fluent** i18n-ready message keys.
- **Theming**: **Dark** (neutral dark default) and **Light** themes from day 1.

## Consequences
- Positive: Accurate gradients/blends/effects, no broken tofu text on Web, inclusive UX, clean path to community translations and pro-grade color workflows.
- Negative: Slightly higher Phase 1 setup overhead for tokens, Fluent keys, and linear-light shaders.
