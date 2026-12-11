# Pre-M03 remediation — final integration manifest & PR draft

Candidate branch: **`integrate/pre-m03-remediation-candidate`**
(this manifest is contained in the candidate; the exact head SHA
is the branch tip at push time and is reported to the maintainer
alongside this document — `dd0f703` remains in history as the
comparison baseline). Repository object format verified
**SHA-256** (`git rev-parse --show-object-format`; local and
remote HEAD are both 64-hex), so full commit identifiers are 64
characters by design. Nothing in this stack has been merged,
tagged, or released by the agent.

## Integration manifest

Stack (oldest to newest; full hashes in `git log`):

- `main` @ `7491fa9` (evidence baseline `3b36bf3` in ancestry)
- S02 revision/history atomicity → PR3A intermediate hierarchy
  safety → PR3B parent-map dedup → PR3C authoritative validation
  → S06 multi-insert placement → S05 authored-geometry policy →
  PR4B bounded atomic recovery replay → S13 recovery
  authorization → S14 asset crash consistency → PR4C degraded
  recovery (design gate + implementation) → PR4D bounded recovery
  lifecycle → S17 preview hardening → S16 production WASM
  isolation → PR4D.1 checkpoint-before-crossing-append → S15
  fault-injection qualification → `integrate/pre-m03-remediation`
  @ `6a83951` (S01 merged in)
- Residual remediation @ `dd0f703` (this is the **comparison
  baseline**, also the tip of `integrate/pre-m03-remediation-final`):
  4.2/4.5 native guards, 3.2 outcome queues, 1.5b/1.5c, 1.5e/1.5j/4.4,
  3.4 gestures, 5.2/3.3 frontend, 5.3 keyboard, 5.4 startup,
  6.3/6.4 CI/toolchain, 7.1/7.2 licensing/icons, 8.1 release
  channels, 8.3/9.2 docs, matrix reconciliation.
- Native qualification delta @ candidate (11 commits over
  `dd0f703` at time of writing): **test infrastructure and
  evidence only — zero production-code changes**
  (`tests/native/native_runtime_qualification.py`, results JSON,
  ledger + matrix updates, this manifest, native-qualification
  instructions). The qualified binary is therefore production-
  identical to the `dd0f703` binary (SHA-256 `fb960ca9…59307`);
  the final-head NSIS rebuild (`6462f2a1…ad5d1`, build-variance
  bytes only) was re-qualified 26/26 against the exact candidate
  binary before this manifest was finalized.

Diff size at `dd0f703`: 88 files, +8,160/−360 vs `main`
(46 commits). Native delta adds tests/docs only.

## PR description (draft — paste into the pull request)

### Summary

Pre-M03 engineering hardening: closes every confirmed P0/P1
data-integrity, recovery, security-boundary, and false-green
defect found by the comprehensive audit, in focused commits,
and qualifies the recovery lifecycle (RLC-01) end-to-end in the
real Tauri application. No M03 features.

### Key changes

- **Core integrity:** PR3A preflight + PR3C final validation at
  both atomic boundaries; checked revision arithmetic with typed
  `RevisionExhausted`; S01 Unicode hex panic; S05 authored
  geometry policy (legacy extremes round-trip); S06 multi-insert
  placement; 1.5b frame-traversing proportional resize; 1.5c
  manifested-entry archive enumeration; 1.5e no-op semantics.
- **Recovery:** PR4B deterministic 16M-unit work meter with
  atomic candidate replay; PR4D persisted-history pruning +
  PR4D.1 checkpoint-before-crossing-append; PR4C snapshot-only
  degraded recovery with mandatory Save As and hash-gated,
  confirmation-only original-evidence retirement; S13 recovery
  metadata never authorizes paths; S14 crash-consistent asset
  generations; 4.2 checkpoint revision binding; 4.5
  prepared-archive save fingerprint.
- **Runtime/WASM:** 3.2 bounded ordered outcome/journal queues;
  S17 preview caps + core allowlist; S16 fault-injection output
  separation with contamination asserts; 3.4 multi-pointer
  gesture guard; DPR clamp.
- **Frontend:** 5.2 preview-then-commit color editing; 5.3
  keyboard ownership (Space, menus, focus restoration); 5.4
  explicit startup-failure state.
- **CI/toolchain/licensing:** MSRV corrected to 1.100.1 with a
  dedicated job; composite pnpm setup; NSIS off the push path
  (weekly/manual); root `LICENSE` dual election; `cargo deny`
  advisories+licenses+sources enforced; Dependabot; semver
  release-channel classification; unused icons removed.
- **Native qualification:** Tauri WebDriver harness
  (`tests/native/`, 26 scenarios) with machine-readable results.

### Verification (exact candidate production code)

- Workspace debug tests PASS (core 82, storage 39); release core
  82/82; fault-injection host tests PASS; clippy `-D warnings`,
  fmt, schema drift, version alignment, wasm32 — PASS.
- `cargo deny check advisories licenses sources --deny yanked`
  PASS; license report artifact wired in CI.
- Frontend typecheck/lint/format PASS; Playwright suite 30
  passed + 1 skipped (headless device-loss); headed Chromium
  forced device-loss PASS; production WASM contamination scans
  clean (d.ts/js/wasm/dist/app/installer).
- NSIS build + install/launch/uninstall smoke PASS.
- **Native (tauri-driver 2.2.0 + msedgedriver 158.0.4370.61 =
  WebView2 158.0.4370.61): 26/26 PASS** — RLC-01 sustained/
  pruning/undo-redo crossing, failed checkpoint admission,
  stale-generation + revision-mismatch rejection, kill/restart
  exact recovery, S13 authorization, PR4C degraded + retirement
  prompt (hash-gated, confirmation-only), save/reopen, reorder,
  keyboard, inspector preview, S05 GPU extreme geometry,
  graceful shutdown protocol. Peak WS 159.5–160.0 MiB.

### Known limitations / NOT RUN

Hosted CI (incl. MSRV job, Ubuntu fuzz smoke, GPU qualification
workflow) has not executed — it runs on push to this branch.
S14 kill-mid-save timing, TDR, WASM-runtime hierarchy spot-check,
and S06 historical-binary native check are not claimed. Human
qualifications (Narrator, physical mouse, external tester)
remain outstanding under the M02.5 waiver. Remaining P1/P2
items are classified with release impact in
`docs/testing/pre-m03-residual-matrix.md`; none are claimed fixed
where they are not.

### Rollback

Revert the merge commit (focused history preserved), or close
the PR unmerged. No data-format breaking changes: valid
pre-existing `.vekta` files remain loadable (v1→v2 migration
retained and regression-tested).

## Maintainer merge checklist

### Before merge

- [ ] Confirm pushed branch is `integrate/pre-m03-remediation-candidate`
      and record its exact SHA in the PR.
- [ ] Review production diff (`git diff main...HEAD -- crates/ src/ src-tauri/`)
      with focus on `command.rs`/`session.rs` atomicity,
      `format.rs` meter, `storage.rs` guards, WASM queues.
- [ ] Confirm `dd0f703` diff contains only `tests/native/` and
      docs (no production changes slipped in).

### Hosted CI gates (must execute before final acceptance)

- [ ] **Windows Verify & Package** green (required context):
      workspace tests, clippy, fmt, schemas, versions, deny
      (advisories+licenses+sources), frontend lint/format/
      typecheck/build, Playwright UI suite, production WASM
      isolation asserts.
- [ ] **Rust MSRV (1.100.1)** job green.
- [ ] **Fuzz smoke** (Ubuntu) green — executes the corpus seeds
      that cannot run under Windows ASan locally.
- [ ] **GPU Qualification** green on the PR (`workflow_dispatch`
      requires the workflow on `main`, so the workflow carries a
      PR trigger scoped by job condition to this candidate head
      branch only; manual/weekly after merge). Must not skip
      (hard-fails on missing adapter).
- [ ] Fault-injection host tests executed with discovery
      assertion (part of Verify job).

### Merge

- [ ] Merge strategy: merge commit recommended (preserves the
      focused, reviewable stack and evidence commits).
- [ ] After merge, verify `main` CI green including the weekly
      NSIS packaging path (manual dispatch if impatient).
- [ ] Maintainer-owned cleanup afterwards: delete remote topic
      branches/drafts, confirm branch protection required-context
      is `Windows Verify & Package` (7.3).

### Release gates (separate decisions, not this PR)

- [ ] Any tag follows `docs/testing/release-runbook.md`:
      draft-first, integrity notes, channel classification
      (`vX.Y.Z` stable vs `-alpha/-beta/-rc` prerelease).
- [ ] Alpha entry criteria per runbook; beta/stable additionally
      require the qualifications listed there. No tag is created
      by this PR.

## Post-merge status (2026-12-11)

PR #33 was merged by merge commit (`gh pr merge --merge`, no
branch deletion): **`49bbd2b401cb94b6b92ee3919517607f4333932875b9e253dfddd3cd4cac8ee6`**
(tree identical to qualified head `1f09f65…`). Hosted CI executed
and passed on PR and main: Windows Verify & Package, Rust MSRV
(1.100.1), Bounded Rust Parser Fuzz (Ubuntu), Forced GPU Device
Loss (Playwright). Three genuine hosted-only defects were fixed
during verification with renewed checks on each resulting head:
missing `tool:` input on the GPU workflow's wasm-pack install
action; `Copy-Item` staging into the nonexistent gitignored
`src/wasm-pkg/` directory; headless-shell WebGPU adapter absence
resolved with env-gated SwiftShader launch flags in the GPU
workflow only. Post-merge commits on `main` add the WASM
runtime deep-hierarchy spot check
(`tests/ui/deep-hierarchy-runtime.spec.ts`, PASSED) and these
reconciliations. Remaining P1/P2 items persist as individually
tracked maintenance work (see residual matrix release-impact
classifications) — none marked fixed where they are not.
Retained targeted qualifications: S14 timed interruption, S06
historical replay compatibility, lifecycle concurrency, WASM
runtime hierarchy/recovery spot checks. Optional Cargo.toml
optimizations are deferred to a separate post-merge change.
M03 entry gates are met and the five architecture rules adopted
(`m03-architecture-preparation.md` status); M03 feature work
awaits explicit maintainer authorization. No tags or releases
were created; remote branches were not deleted.
