# Vekta roadmap

Vekta is a local-first vector editor built around a Rust document engine, GPU and CPU renderers, a Tauri desktop shell, a React interface, and `.vekta` format v2 with v1 compatibility. The project is dual-licensed under `MIT OR Apache-2.0`.

## M02.5 — stabilization and open-source readiness

**Status: complete by documented waiver (2026-12-11). M03 is unblocked.**

Public tracking: [M02.5 qualification gates #27](https://github.com/rockerrishabh/vekta/issues/27) (closed), with the M02.5 milestone closed and the M03 milestone open.

Current work prioritizes:

1. Native Windows layer-drag diagnosis and correction.
2. Bounded document and recovery-history validation.
3. Mutation outcomes that remain authoritative when rendering fails.
4. Recovery generation fencing and external-file conflict decisions.
5. Renderer recovery and CPU fallback.
6. Shared UI commands, accessible Layers workflows, and panel refinement.
7. Reproducible performance baselines.
8. Contributor documentation, community setup, CI hardening, and qualified alpha.5/alpha.6 releases.

Automated native qualification evidence now exists for layer dragging (sibling/gap reorder, reparenting with preserved world positions, multi-selection reparent in one revision, locked and descendant-cycle rejection), keyboard reorder with UIA-exposed tree items, GPU↔CPU renderer switching, forced adapter-failure fallback, and forced mid-session GPU device loss (fault-injection hook exercised in real Chrome and the native WebView2 build: first loss reattaches, second lands on CPU fallback with document/selection/camera/undo intact), external-file save conflicts, and crash recovery of unsaved work — see [`docs/testing/native-qualification-2026-12-10.md`](testing/native-qualification-2026-12-10.md). Those runs used OS-simulated pointer input, not a physical-human mouse. The installed alpha.5 release binary was also driven directly (draw, reorder, renderer toggle) with isolated app data.

Alpha.5 and alpha.6 are publicly released with installer/checksum/SBOM/provenance verification recorded. Two gates were waived on 2026-12-11 rather than evidenced by a human pass: physical-human mouse dragging (gate 3 — drag paths are qualified via OS-simulated native input, real-Chrome CDP input, and Chromium automation) and the external tester report (gate 12 — no external tester was available this cycle; the qualification template remains for future reports and must be revisited before any stable release). The human Narrator speech pass is likewise waived; the UIA tree itself was audited deeply. Full rationale is recorded on issue #27.

## M02.9 — Reliability and Architecture Consolidation (closed 2026-12-15)

**Status: complete; alpha.8 published (`v0.2.0-alpha.8`).**
M02.9 hardened save/recovery correctness (native save-queue
deadlock and picker error boundary, browser File System Access
save semantics, autosave fencing and storage-health demotion,
archive ingress bounds), recovery retirement ordering, the
recovery flush queue (bounded retries, fencing, ack-after-durable),
the shared appearance contract, and CI file-size ratchet, and
extracted the save pipeline (P8 tranche 1) — with no document,
archive, or recovery format changes. Full record, evidence, and
the explicit maintainer N14 release-gate exception (N14 remains
FAIL of record for a reopened-dialog automation limitation;
revisit before stable) are in
[`docs/testing/m029-reliability-consolidation-plan.md`](testing/m029-reliability-consolidation-plan.md).
Historical attempt-3 attribution remains UNRESOLVED there. M03a
development is authorized from this closure.

## M03a — Shape primitives & appearance (authorized 2026-12-15, target v0.3.0-alpha.1)

Ellipse/circle, polygon, and star primitives with parameterized
geometry; stroke, opacity, and corner-radius controls; creation
tools, inspector/layer integration, and full command/inverse/
recovery compatibility on scene schema v4 (container format v2).
Line/Arrow, Frame stroke/radii, pen, and text are deferred beyond
alpha.1. Detailed plan, inventory, and acceptance criteria:
[`docs/testing/m03a-implementation-plan.md`](testing/m03a-implementation-plan.md).

## Deferred until after M02.5

- New shape primitives, pen and Bézier tools, and text rendering
- Boolean operations, components, and auto layout
- Collaboration and `.vekta` format v3
- Public browser playground

## M03 decision

M03 was blocked until all twelve approved qualification gates were closed. Ten gates are evidenced (milestone phases and blocker defects, automated native dragging, validation regressions, recovery/save fault injection, GPU/CPU recovery including forced device loss, reproducible performance results, published community materials and sample, exact installer/checksum/SBOM/provenance/signing verification for alpha.5 and alpha.6, and both public releases). Gates 3 (physical-human mouse) and 12 (external tester report) were waived on 2026-12-11 with documented rationale on issue #27, which unblocks M03. If an external tester later files a report, or field reports implicate input handling, those gates should be re-opened as follow-ups.

See the release and testing notes in [`docs/testing/`](testing/) for evidence and outstanding limits.

## UI overhaul & expanded M03 (Phase 0 specification complete)

The combined UI-overhaul + expanded-M03 milestone is specified in
[`docs/testing/phase0-ui-m03-specification.md`](testing/phase0-ui-m03-specification.md):
Phase 1 workspace UI overhaul (themes, floating tool dock,
Pages/Layers/inspector redesign), Phase 2 continuous canvas with
additive schema-v3 page surface modes (legacy documents preserved
exactly), Phase 3 frame presets, and Phase 3W experimental web
support, then M03a shape primitives + shared appearance, M03b
pen/Bézier paths, and M03c text — all under the five adopted
architecture rules (additive compatibility, journal compatibility,
inverse completeness, bounded inputs, determinism). Dependency
consolidation (Phase −1) completed on the qualified baseline; see
the evidence ledger addendum.

Status (2026-12-12): Phases 1, 1B, 2, 3, and 3W are implemented and
merged (PRs #44–#49). `v0.2.0-alpha.7` (UI + continuous-canvas
overhaul release, schema v3) follows Phase 3W qualification. The
0.3.0 series is planned to begin at Phase 4 (shape primitives):
alpha.1 after Phase 4, alpha.2 after pen, alpha.3 after text, and
alpha.4 at M03 closure.
