# Architecture Decision Records (ADRs)

ADRs record Vekta's significant technical and governance decisions, the context behind them, and their trade-offs.

| ADR | Title | Status | Date |
| :--- | :--- | :--- | :--- |
| [ADR-0001](./0001-pure-rust-offline-scope.md) | Pure-Rust, Offline-First Scope (Windows + Web First) | Accepted | 2027-01-01 |
| [ADR-0002](./0002-ui-shell-framework.md) | UI Shell / Editor Chrome Framework (`egui` / `eframe 0.38.1`) | Accepted | 2027-01-02 |
| [ADR-0003](./0003-rendering-backend.md) | Rendering Backend (`vello` + WGSL + `vello_cpu`) & Text (`parley`) | Accepted | 2027-01-02 |
| [ADR-0004](./0004-document-state-command-bus.md) | SlotMap Scene Graph, Command Bus & Inverse-Delta Undo | Accepted | 2027-01-01 |
| [ADR-0005](./0005-vekta-file-format-and-persistence.md) | Native `.vekta` Format, Persistence & No `.fig` Support | Accepted | 2027-01-01 |
| [ADR-0006](./0006-license-and-governance.md) | Dual MIT / Apache-2.0 License & Inbound=Outbound Governance | Accepted | 2027-01-01 |
| [ADR-0007](./0007-hosting-domain-and-docs.md) | Custom VPS (Nginx + Certbot), `vekta.rockerrishabh.me` & mdBook Docs | Accepted | 2027-01-02 |
| [ADR-0008](./0008-byok-ai-and-wasm-plugins.md) | BYOK AI Agent, Local MCP Server & WASM Plugin Sandbox | Accepted | 2027-01-01 |
| [ADR-0009](./0009-color-fonts-a11y-and-ux.md) | Linear/Display P3 Color, Font Strategy, AccessKit, i18n & Themes | Accepted | 2027-01-01 |

## ADR Lifecycle
- **Proposed (Spike Pending)**: Waiting on Phase 0 benchmark results before locking.
- **Accepted**: Active architectural rule.
- **Superseded**: Replaced by a newer ADR (link both ways).
