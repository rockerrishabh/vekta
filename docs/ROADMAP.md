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

The automated Chromium workflows cover several editor behaviors but do not qualify native WebView2 or physical-mouse input. Manual Narrator and native Windows qualification, forced GPU/device-loss tests, measured performance baselines, release provenance/signing evidence, and an external Windows tester report remain required before M02.5 can be declared complete.

## Deferred until after M02.5

- New shape primitives, pen and Bézier tools, and text rendering
- Boolean operations, components, and auto layout
- Collaboration and `.vekta` format v3
- Public browser playground

## M03 decision

M03 remains blocked until all twelve approved qualification gates are closed: milestone phases and blocker defects, physical and automated native dragging, validation regressions, recovery/save fault injection, GPU/CPU recovery, reproducible performance results, published community materials and sample, exact installer/checksum/SBOM/provenance/signing verification, public alpha.5 release, and at least one passing external Windows qualification report.

See the release and testing notes in [`docs/testing/`](testing/) for evidence and outstanding limits.
