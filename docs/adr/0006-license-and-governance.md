# ADR-0006: Dual MIT / Apache-2.0 License & Inbound=Outbound Governance

- **Status**: Accepted
- **Date**: 2027-01-01

## Context
Vekta is an open-source Rust project aiming for maximum community adoption, low contribution friction, and compatibility with the broader Rust ecosystem.

## Decision
- Dual-license Vekta under **`MIT OR Apache-2.0`**, matching idiomatic Rust ecosystem standards.
- Use pure **"inbound = outbound"** contribution terms (no CLA, no DCO trailer enforcement).
- Adopt the Contributor Covenant Code of Conduct, `SECURITY.md` with GitHub Private Vulnerability Reporting, and `cargo-deny` license enforcement in CI.

## Consequences
- Positive: Frictionless PRs, explicit Apache-2.0 patent grant option, broad ecosystem compatibility.
- Negative: Does not prevent permissive closed-source commercial forks (explicitly accepted in favor of adoption).
