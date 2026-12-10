# Third-Party Notices

Vekta's original project code is dual-licensed under **MIT OR Apache-2.0**. Third-party components retain their own licenses; this file records principal components and points to the locked dependency metadata. It is an inventory summary, not a substitute for preserving the upstream license texts and copyright notices in release packages.

## Principal Rust dependencies

Versions and license expressions below are from the current `Cargo.lock` resolution.

| Component                              |              Version | Declared license    |
| -------------------------------------- | -------------------: | ------------------- |
| `kurbo`, `peniko` (Linebender)         |    `0.13.1`, `0.6.1` | `Apache-2.0 OR MIT` |
| `vello_cpu`, `vello_gpu` (Linebender)  |              `0.5.0` | `Apache-2.0 OR MIT` |
| `wgpu` (gfx-rs)                        |             `30.0.2` | `MIT OR Apache-2.0` |
| `tauri`, `tauri-build`                 |    `2.13.0`, `2.8.0` | `Apache-2.0 OR MIT` |
| `tauri-plugin-dialog`                  |              `2.9.0` | `Apache-2.0 OR MIT` |
| `tauri-plugin-single-instance`         |              `2.5.5` | `Apache-2.0 OR MIT` |
| `serde`, `serde_json`                  | `1.0.230`, `1.0.157` | `MIT OR Apache-2.0` |
| `schemars`                             |              `1.2.3` | `MIT`               |
| `sha2`                                 |             `0.11.3` | `MIT OR Apache-2.0` |
| `thiserror`                            |             `2.0.21` | `MIT OR Apache-2.0` |
| `uuid`                                 |             `1.29.3` | `Apache-2.0 OR MIT` |
| `wasm-bindgen`, `wasm-bindgen-futures` |  `0.2.130`, `0.4.80` | `MIT OR Apache-2.0` |
| `web-sys`, `js-sys`                    |            `0.3.107` | `MIT OR Apache-2.0` |
| `zip`                                  |              `9.9.0` | `MIT`               |

These are selected direct dependencies, not the complete Rust dependency graph. Build and test dependencies may not be shipped in the application.

## Principal production JavaScript dependencies

Locked package versions and declared licenses:

| Package                                     |    Version | Declared license    |
| ------------------------------------------- | ---------: | ------------------- |
| `@tanstack/react-router`                    | `1.170.46` | `MIT`               |
| `@tauri-apps/api`                           |   `2.13.0` | `Apache-2.0 OR MIT` |
| `@tauri-apps/plugin-dialog`                 |    `2.9.0` | `MIT OR Apache-2.0` |
| `class-variance-authority`                  |    `0.7.1` | `Apache-2.0`        |
| `clsx`                                      |    `2.1.1` | `MIT`               |
| `lucide-react` (Lucide Contributors)        |   `1.88.0` | `ISC`               |
| `radix-ui`                                  |    `1.8.4` | `MIT`               |
| `react`, `react-dom` (Meta Platforms, Inc.) |   `19.3.1` | `MIT`               |
| `tailwind-merge`                            |    `3.7.3` | `MIT`               |

The production dependency graph also contains transitive packages under other licenses, including `0BSD` and `Unlicense`. The shadcn/ui-style components in `src/components/ui/` are project source files, not a separate installed npm package.

## Reproducible metadata checks

Run from the repository root with the checked-in lockfiles:

```powershell
./scripts/Report-ThirdPartyLicenses.ps1
```

The script writes the full inventory to `target/third-party-license-report.md`; CI also publishes it in the workflow step summary. This is report-only: it does not apply an allowlist or block dependencies because the project's license policy has not yet been reviewed. The current target-filtered report includes 377 Rust packages across the Windows and WASM build graphs and 89 production JavaScript packages. It found no missing declared license fields, but 15 Rust packages and 1 JavaScript package have no matching root-level license or notice file; review these entries before packaging.

The report checks package metadata and root-level file presence, not the contents of upstream license files or the final installer. Before a release, review the flagged entries, include required upstream license texts and notices in the installer or release package, and verify the resulting installer. Advisory checks and a reviewed license policy remain separate M02.5 security-hardening work.
