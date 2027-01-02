# Toolchain & Cargo Policy

Full rules and commands: [`docs/TOOLCHAIN.md`](https://github.com/rockerrishabh/vekta/blob/main/docs/TOOLCHAIN.md).

- Always use `cargo add` / `cargo install` (never hand-edit dependency versions).
- Never bump `wgpu` ahead of `egui-wgpu` / `vello`; verify with `cargo tree -d`.
- Pure Rust toolchain — no Node.js required for core, Web, or docs builds.
