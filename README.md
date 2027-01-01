# Vekta

> **An open-source, fully offline, pure-Rust design tool aiming for full Figma Design parity — with a BYOK AI design agent and local MCP server.**

Vekta is built for designers and developers who want the power and speed of a modern vector/UI design system tool without accounts, subscriptions, cloud lock-in, or telemetry. Everything runs locally on **Windows** and the **Web (WASM)** first, with **Linux** and **macOS** planned as follow-up targets.

---

## Core Principles

1. **Offline-First & Zero Telemetry** — No accounts, no cloud collab, no Vekta-operated backend or proxy, no analytics. Your files and API keys stay on your machine.
2. **Pure Rust, Single Core** — Core document model, layout engine, vector geometry, rendering abstractions, plugin runtime, and documentation (`mdBook` + `rustdoc`) are built in Rust. No Node.js runtime required.
3. **Full Figma Design Parity** — Vector networks, Auto Layout (flex + grid), Components/Variants/Slots, Variables & Modes, modern effects (progressive blur, glass/refraction, noise/texture, variable-width strokes, vector brushes), typography, prototyping, dev mode handoff, freehand/stickies, and WASM plugins.
4. **Evidence-Driven Foundations** — Both the **UI shell** and **rendering backend** go through a structured Phase 0 spike and benchmark suite before we lock in production crates.
5. **AI as a First-Class Local Collaborator** — Bring-Your-Own-Key (BYOK) multi-provider design agent with full access to Vekta's transactional command bus, vision feedback snapshots, preview/approve safety, and an optional desktop **MCP server**.
6. **Strict Cargo Discipline** — All dependencies and CLI tools are added via `cargo add` / `cargo install` (never hand-edited version pins).
7. **Open Source from Day 1** — Dual-licensed **`MIT OR Apache-2.0`**, pure "inbound = outbound" contributions (no CLA/DCO), full GitHub workflow, transparent ADRs.

---

## Explicit Non-Goals (Out of Scope)

- User authentication, accounts, teams, or cloud permissions
- Real-time multiplayer / CRDT cloud collaboration
- Figma `.fig` file import or export (Vekta uses its own open `.vekta` format plus SVG / PDF / PNG / JPG / WebP)
- Vekta-hosted AI proxy servers or telemetry endpoints

---

## Blueprint Documentation

| Document | Purpose |
| :--- | :--- |
| [docs/README.md](./docs/README.md) | Documentation hub and reading guide |
| [docs/ARCHITECTURE.md](./docs/ARCHITECTURE.md) | System architecture, workspace crate graph, `SlotMap` + command bus state model, linear/Display P3 color pipeline, `.vekta` archive format, fonts, persistence, WASM plugins |
| [docs/SPIKE_PLAN.md](./docs/SPIKE_PLAN.md) | Phase 0 evaluation protocol & pass/fail rubric for **UI shell** and **rendering backend** spikes |
| [docs/FEATURES.md](./docs/FEATURES.md) | Exhaustive Figma Design Parity Matrix across every pillar (core, draw, layout, typography, design systems, prototyping, dev mode, plugins, freehand) |
| [docs/ROADMAP.md](./docs/ROADMAP.md) | Phased delivery roadmap from Phase 0 Spikes through v1.0 and Linux/macOS expansion |
| [docs/AI_AGENT.md](./docs/AI_AGENT.md) | BYOK multi-provider AI agent design, command-bus tool schema, vision feedback loop, desktop MCP server, key storage, and Web CORS strategy |
| [docs/GITHUB_WORKFLOW.md](./docs/GITHUB_WORKFLOW.md) | Day-1 GitHub setup: Projects v2, milestones, labels, templates, branch protection, CI, security audits, Conventional Commits, automated releases, Windows packaging |
| [docs/HOSTING_AND_DOCS.md](./docs/HOSTING_AND_DOCS.md) | Cloudflare Pages hosting on `vekta.rockerrishabh.me`, path routing (`/` `/app` `/docs`), COOP/COEP headers, `mdBook` + `rustdoc` pipeline |
| [docs/TOOLCHAIN.md](./docs/TOOLCHAIN.md) | Strict `cargo add` / `cargo install` conventions, required CLI tools, linting, security, and verification commands |
| [docs/adr/](./docs/adr/README.md) | Architecture Decision Records capturing every locked decision and open Phase 0 spike |

---

## Planned Public URLs

Hosted on Cloudflare Pages under a single-level subdomain of `rockerrishabh.me` (covered by Cloudflare Free Universal SSL):

- **Landing**: `https://vekta.rockerrishabh.me/`
- **Web Editor (WASM)**: `https://vekta.rockerrishabh.me/app`
- **Docs (`mdBook` + `rustdoc`)**: `https://vekta.rockerrishabh.me/docs`

---

## License

Dual-licensed under **`MIT OR Apache-2.0`**, at your option. See [ADR-0006](./docs/adr/0006-license-and-governance.md).

> Note: This repository is currently in the **blueprint & architecture stage**. No `Cargo.toml` workspace or application code has been scaffolded yet.
