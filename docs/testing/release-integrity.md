# Release artifact integrity

The Windows release workflow waits for successful CI on the tagged commit, then builds the NSIS installer. It stages the installer with a Syft-generated SPDX JSON SBOM, SHA-256 checksums, and signed GitHub artifact-attestation bundles for the installer’s SBOM and SLSA build provenance.

The SBOM is generated from the repository and its dependency metadata before packaging, then attested against the exact installer. It describes the source/build dependency inventory and may include development or platform-specific dependencies; it is not a claim that every listed package is embedded in the installer.
The checksum file covers the installer, SBOM, and both attestation bundles; it does not checksum itself.

## Verify downloaded assets

Run from the directory containing the downloaded files:

```powershell
foreach ($line in Get-Content .\SHA256SUMS.txt) {
  if ($line -notmatch '^(?<hash>[0-9a-f]{64})  (?<file>.+)$') {
    throw "Invalid checksum line: $line"
  }
  $expected = $Matches.hash
  $file = $Matches.file
  $actual = (Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash.ToLowerInvariant()
  if ($actual -cne $expected) {
    throw "SHA-256 mismatch for $file"
  }
}
```

Find the downloaded installer, then verify its attestations online with GitHub CLI:

```powershell
$installer = Get-ChildItem -File .\Vekta_*.exe | Select-Object -First 1
if (-not $installer) {
  throw "No Vekta installer found."
}
$tag = 'v0.2.0-alpha.5'
$expectedCommit = gh api "repos/rockerrishabh/vekta/commits/$tag" --jq .sha
if ($LASTEXITCODE -ne 0 -or $expectedCommit -notmatch '^(?:[0-9a-f]{40}|[0-9a-f]{64})$') {
  throw "Could not resolve release tag $tag to a commit."
}
gh attestation verify $installer.FullName --repo rockerrishabh/vekta --predicate-type https://slsa.dev/provenance/v1 --source-digest $expectedCommit
gh attestation verify $installer.FullName --repo rockerrishabh/vekta --predicate-type https://spdx.dev/Document/v2.3
```

For verification using the downloaded bundles instead of fetching attestations from GitHub:

```powershell
$installer = Get-ChildItem -File .\Vekta_*.exe | Select-Object -First 1
$provenance = Get-ChildItem -File .\Vekta_*_provenance.attestation.json | Select-Object -First 1
$sbom = Get-ChildItem -File .\Vekta_*_SBOM.attestation.json | Select-Object -First 1
$tag = 'v0.2.0-alpha.5'
$expectedCommit = gh api "repos/rockerrishabh/vekta/commits/$tag" --jq .sha
if (-not $installer -or -not $provenance -or -not $sbom) {
  throw "Installer or attestation bundle is missing."
}
if ($LASTEXITCODE -ne 0 -or $expectedCommit -notmatch '^(?:[0-9a-f]{40}|[0-9a-f]{64})$') {
  throw "Could not resolve release tag $tag to a commit."
}
gh attestation verify $installer.FullName --repo rockerrishabh/vekta --predicate-type https://slsa.dev/provenance/v1 --source-digest $expectedCommit --bundle $provenance.FullName
gh attestation verify $installer.FullName --repo rockerrishabh/vekta --predicate-type https://spdx.dev/Document/v2.3 --bundle $sbom.FullName
```

GitHub Sigstore attestations do **not** Authenticode-sign the Windows installer. The workflow has no Authenticode signing step and appends the unsigned status to each draft release’s notes.
