# Release runbook

Operational procedure for Vekta releases. Channels and entry criteria are
policy set by the maintainer; this runbook only describes mechanics.

## Version change checklist

Versions must agree across all of the following (enforced by
`cargo run -p xtask -- check-versions` in CI and the release workflow):

- `Cargo.toml` workspace `version` and `Cargo.lock` (regenerate with
  `cargo update -w` equivalents via a normal build; committed lockfile
  must match with `--locked`)
- `package.json` `version`
- `src-tauri/tauri.conf.json` `version`

Tag format: `vX.Y.Z` (stable) or `vX.Y.Z-alpha.N` / `-beta.N` / `-rc.N`
(prerelease). The release workflow rejects any other shape.

## Pipeline

1. Land the version bump on `main`; confirm required CI checks are green
   on the exact commit to be tagged (`Windows Verify & Package` is the
   branch-protection required context; fuzz smoke runs alongside).
2. Tag and push: `git tag vX.Y.Z-... && git push origin vX.Y.Z-...`.
3. `release.yml` verifies the tagged commit's CI run succeeded, builds
   the NSIS installer with production WASM (fault-injection exports
   asserted absent), and attaches installer + `SHA256SUMS.txt` + SPDX
   SBOM + Sigstore attestations to a **draft** release. Draft-first
   review is mandatory: inspect assets and generated notes with
   `gh release view <tag> --json isDraft,assets` before publishing.
4. Publish deliberately: `gh release edit <tag> --draft=false`
   (prerelease flag is derived from the tag channel; see §8.1 of the
   residual matrix). Never publish by pushing a second tag.

## Integrity truths

- Installers are **not Authenticode-signed** (no code-signing cert in
  CI). Sigstore attestations cover build provenance/SBOM and are a
  separate mechanism — do not describe them as code signing.
- Verify downloads against `SHA256SUMS.txt`; verify attestations per
  `docs/testing/release-integrity.md`.

## Rollback

- Draft (unpublished) release: delete the draft and tag, fix forward.
  No user impact.
- Published release: do not delete or rewrite assets/tags. Ship a new
  patch version; optionally mark the bad release as prerelease with a
  warning in its notes. Historical releases and tags are preserved.

## Security updates

Security fixes land on `main` first, then a patch release on the oldest
supported channel that contains the vulnerable code. There is no
separate supported-branch maintenance until a stable release exists;
if/when stable ships, the supported-version policy must be updated
here in the same change.

## Channel entry criteria

| Channel | Entry criteria                                                                                                                                                     |
| ------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| alpha   | Feature-complete enough for dogfooding; known Tier A defects none open; installer builds and launches                                                              |
| beta    | No known data-loss/security defects; recovery + rendering qualification executed (incl. runtime, not only host tests); external tester report or documented waiver |
| rc      | Beta criteria + feature freeze; full verification suite green on the exact rc commit                                                                               |
| stable  | RC criteria + human qualification (physical mouse, Narrator speech, external tester) completed without waivers                                                     |

Current channel: alpha. Beta/stable infrastructure (tag classification)
exists in the workflow; no beta/stable release may be cut until its
entry criteria are met and recorded.
