# Vekta Documentation

Welcome to Vekta's blueprint and engineering documentation hub. Return to the repository overview in [README.md](../README.md).

---

## Architecture & Core Design

| Document | Summary |
| :--- | :--- |
| [ARCHITECTURE.md](./ARCHITECTURE.md) | Workspace crate layout, `SlotMap` + transactional Command Bus + inverse-delta undo, linear/Display P3 color, vector networks, Auto Layout, typography, `.vekta` ZIP/CBOR format, OPFS/FS Access API persistence, WASM plugins, UX/A11y/i18n |
| [SPIKE_PLAN.md](./SPIKE_PLAN.md) | Phase 0 evaluation protocol & pass/fail rubric for **Track A (Renderer & Text)** and **Track B (UI Shell)** |
| [SPIKE_RESULTS.md](./SPIKE_RESULTS.md) | Recorded Phase 0 benchmark tables, WASM sizes, and winning outcomes (archived at `spike/phase-0-results`) |
| [AI_AGENT.md](./AI_AGENT.md) | BYOK multi-provider AI design agent, Command Bus tool mirror, vision feedback loop, Preview/Approve safety, key storage, and desktop MCP server (`vekta-mcp`) |
| [adr/README.md](./adr/README.md) | Architecture Decision Records (`ADR-0001`–`ADR-0009`) |

## Product & Delivery

| Document | Summary |
| :--- | :--- |
| [FEATURES.md](./FEATURES.md) | Exhaustive Figma Design Parity Matrix across every pillar |
| [ROADMAP.md](./ROADMAP.md) | Phased delivery roadmap from Phase 0 Spikes through `v1.0.0` (Windows & Web first, then Linux & macOS) |

## Engineering, GitHub & Hosting

| Document | Summary |
| :--- | :--- |
| [GITHUB_WORKFLOW.md](./GITHUB_WORKFLOW.md) | Day-1 GitHub setup: Projects v2, milestones, labels, templates, branch protection, CI, security audits, Conventional Commits, automated releases, Windows packaging |
| [HOSTING_AND_DOCS.md](./HOSTING_AND_DOCS.md) | Custom VPS (Nginx + Certbot) hosting on `vekta.rockerrishabh.me` (`/` `/app/` `/docs/`), atomic SSH/`rsync` deploys, `mdBook` + `rustdoc` pipeline |
| [TOOLCHAIN.md](./TOOLCHAIN.md) | Strict `cargo add` / `cargo install` policy, verified baseline tools, and verification commands |

---

## Suggested Reading Order for New Contributors
1. [../README.md](../README.md) — Principles & non-goals
2. [ARCHITECTURE.md](./ARCHITECTURE.md) — How the crates fit together
3. [adr/README.md](./adr/README.md) — Locked decisions & open Phase 0 spikes
4. [SPIKE_PLAN.md](./SPIKE_PLAN.md) & [ROADMAP.md](./ROADMAP.md) — What we are building right now
5. [TOOLCHAIN.md](./TOOLCHAIN.md) & [GITHUB_WORKFLOW.md](./GITHUB_WORKFLOW.md) — How to develop and contribute
