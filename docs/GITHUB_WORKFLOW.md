# GitHub Day-1 Workflow & Release Strategy

Vekta uses the **Full GitHub Day-1 Suite** from the very first commit to keep open-source collaboration structured, automated, and transparent.

---

## 1. Repository Setup & Features Enabled

| GitHub Feature | How Vekta Uses It |
| :--- | :--- |
| **GitHub Projects v2** | Public roadmap board with views: *Current Phase*, *By Area (Core / Render / UI / AI / Docs)*, *Good First Issues*, *Backlog* |
| **Milestones** | One milestone per phase (`Phase 0: Spikes`, `Phase 1: v0.1.0`, `Phase 2: v0.2.0`, … `Phase 6: v1.0.0`) |
| **Discussions** | Open Q&A, *Show & Tell* designs/plugins, RFCs & Architecture proposals before opening large PRs |
| **Issues & Forms** | Structured YAML issue forms: Bug Report (OS/browser/GPU/WebGPU vs. WebGL2), Feature Request (link to `FEATURES.md` row), Renderer/Perf Issue (attach scene & FPS), AI/MCP Issue, Security (redirects to private advisory) |
| **PR Template** | Checklist: linked issue, Conventional Commit title, `cargo fmt`/`clippy`/tests/WASM check, screenshots/GIF for visual changes, ADR added if architectural, `FEATURES.md` updated if parity item shipped |
| **Branch Protection (`main`)** | No direct pushes; require PR + passing CI checks; linear history (squash merge preferred); dismiss stale reviews on new commits |
| **CODEOWNERS** | Auto-request maintainers for `docs/adr/`, `.github/`, `vekta-core/`, `vekta-render/`, `vekta-ai/`, `vekta-plugin/` |
| **Private Vulnerability Reporting** | Enabled alongside `SECURITY.md` |
| **Dependabot** | Weekly grouped updates for Cargo deps and GitHub Actions (with CI gating) |

---

## 2. Recommended Label Taxonomy

- **Type**: `type:feat`, `type:bug`, `type:perf`, `type:refactor`, `type:docs`, `type:spike`, `type:chore`, `type:security`
- **Area**: `area:core`, `area:vector`, `area:layout`, `area:text`, `area:color`, `area:render`, `area:ui`, `area:io`, `area:proto`, `area:devmode`, `area:plugin`, `area:ai`, `area:mcp`, `area:web`, `area:windows`, `area:hosting`
- **Priority**: `prio:p0-blocker`, `prio:p1-high`, `prio:p2-normal`, `prio:p3-low`
- **Community**: `good first issue`, `help wanted`, `needs reproduction`, `rfc`, `blocked`

---

## 3. Branching & Commit Conventions

- **Trunk-based**: short-lived feature branches off `main` (`feat/vector-boolean`, `fix/opfs-save`, `spike/vello-s4`, `docs/adr-0003`).
- **Conventional Commits** (strictly used for automated changelog & SemVer bumps):
  - `feat(layout): add grid auto layout span support`
  - `fix(render): handle radial progressive blur alpha edge`
  - `perf(core): batch spatial index updates per transaction`
  - `docs(adr): accept wgpu rendering backend after Phase 0 spike`
  - `chore(deps): bump wgpu via cargo add`
  - `ci: add wasm32 check job`
- **Contribution model**: Pure **"inbound = outbound"** under dual **`MIT OR Apache-2.0`** (no CLA, no DCO trailers required).

---

## 4. CI / CD Pipeline (GitHub Actions)

### 4.1 Pull Request CI (Required on `main`)
1. **Format & Lint**: `cargo fmt --all -- --check` + `cargo clippy --workspace --all-targets -- -D warnings`
2. **Unit & Integration Tests**: `cargo nextest run --workspace` (Windows runner; add Linux/macOS runners when expanding in Phase 6)
3. **WASM Build Check**: `cargo check --target wasm32-unknown-unknown -p vekta-app-web`
4. **Docs Build Check**: `mdbook build docs/book` + `cargo doc --workspace --no-deps`
5. **Supply Chain & Licenses**:
   - `cargo deny check` (enforces `MIT`/`Apache-2.0`/compatible licenses, bans duplicate/unsound crates, checks advisories)
   - `cargo audit` (vulnerability DB check)
6. **Commit / PR Title Lint**: Validates Conventional Commit format on squash-merge PR title
7. **Site Build Validation**: `deploy-vps.yml` builds and validates `dist/` (`web-site/` + `mdBook`) on PRs without exposing SSH secrets

### 4.2 Scheduled Security & Health Workflows
- **CodeQL** (weekly + on PRs touching workflow/build/security-sensitive paths)
- **Dependabot** grouped Cargo & Actions PRs
- **Cargo Audit** daily/weekly scheduled run so newly disclosed CVEs surface immediately

### 4.3 Web & Docs Deployment (on push to `main`)
- Builds `vekta-app-web` (release WASM + `wasm-opt`) → `/app`
- Builds `mdBook` → `/docs`
- Builds `rustdoc` → `/docs/api`
- Copies static landing page & `/app/` placeholder (or built `vekta-app-web`) into `dist/`
- Syncs `dist/` atomically over SSH + `rsync` to the custom VPS (`/var/www/vekta/releases/<sha>` → `current`), served by **Nginx + Certbot** at `vekta.rockerrishabh.me`

---

## 5. Versioning, Releases & Windows Packaging

- **Versioning**: SemVer (`0.x.y` during pre-1.0 development, `1.0.0` at Phase 6 exit).
- **Automation**: **`release-plz`** (or **`git-cliff`** + release workflow) automatically:
  - Opens/updates a Release PR summarizing Conventional Commits into `CHANGELOG.md`
  - Tags `vX.Y.Z` on merge and creates the GitHub Release
- **Release Artifacts (per tag)**:
  1. **Windows Portable**: `vekta-vX.Y.Z-windows-x86_64-portable.zip` (`.exe` + bundled assets/notices)
  2. **Windows Installer** (starting Phase 2): `vekta-vX.Y.Z-windows-x86_64-setup.exe` (NSIS) or `.msi` (WiX)
  3. **Web Archive**: `vekta-vX.Y.Z-web-wasm.zip` (offline-hostable static build)
  4. **Checksums**: `SHA256SUMS.txt` generated automatically in CI
  5. **Licenses**: `LICENSE-MIT`, `LICENSE-APACHE`, third-party notices
- **Future Windows Distribution (Phase 6)**:
  - Submit `winget` manifest once installers stabilize
  - Apply for **SignPath Foundation** free open-source code signing to remove SmartScreen warnings for unsigned builds
