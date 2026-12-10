# Vekta roadmap

Vekta is a local-first vector editor built around a Rust document engine, GPU and CPU renderers, a Tauri desktop shell, a React interface, and `.vekta` format v2 with v1 compatibility. The project is dual-licensed under `MIT OR Apache-2.0`.

## M02.5 — stabilization and open-source readiness

**Status: in progress. M03 is blocked until every qualification gate is evidenced.**

Public tracking: [M02.5 qualification gates #27](https://github.com/rockerrishabh/vekta/issues/27), with M02.5 and blocked M03 milestones.

Current work prioritizes:

1. Native Windows layer-drag diagnosis and correction.
2. Bounded document and recovery-history validation.
3. Mutation outcomes that remain authoritative when rendering fails.
4. Recovery generation fencing and external-file conflict decisions.
5. Renderer recovery and CPU fallback.
6. Shared UI commands, accessible Layers workflows, and panel refinement.
7. Reproducible performance baselines.
8. Contributor documentation, community setup, CI hardening, and a qualified alpha.5 release.

Automated native qualification evidence now exists for layer dragging (sibling/gap reorder, reparenting with preserved world positions, multi-selection reparent in one revision, locked and descendant-cycle rejection), keyboard reorder with UIA-exposed tree items, GPU↔CPU renderer switching, forced adapter-failure fallback, and forced mid-session GPU device loss (fault-injection hook exercised in real Chrome and the native WebView2 build: first loss reattaches, second lands on CPU fallback with document/selection/camera/undo intact), external-file save conflicts, and crash recovery of unsaved work — see [`docs/testing/native-qualification-2026-12-10.md`](testing/native-qualification-2026-12-10.md). Those runs used OS-simulated pointer input, not a physical-human mouse. The installed alpha.5 release binary was also driven directly (draw, reorder, renderer toggle) with isolated app data.

Still required before M02.5 can be declared complete: a physical-human mouse pass, a human Narrator speech pass, the published alpha.6 release with verified installer/SBOM/provenance evidence, and at least one passing external Windows tester report.

## Deferred until after M02.5

- New shape primitives, pen and Bézier tools, and text rendering
- Boolean operations, components, and auto layout
- Collaboration and `.vekta` format v3
- Public browser playground

## M03 decision

M03 remains blocked until all twelve approved qualification gates are closed: milestone phases and blocker defects, physical and automated native dragging, validation regressions, recovery/save fault injection, GPU/CPU recovery, reproducible performance results, published community materials and sample, exact installer/checksum/SBOM/provenance/signing verification, public alpha.5 release, and at least one passing external Windows qualification report.

See the release and testing notes in [`docs/testing/`](testing/) for evidence and outstanding limits.
