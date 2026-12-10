param(
  [string]$OutputPath = "target/third-party-license-report.md"
)

$ErrorActionPreference = "Stop"
$releaseWorkspaceNames = @("vekta-core", "vekta-render", "vekta-wasm", "vekta-desktop")

function Get-RootLicenseFiles([string]$Directory) {
  if (-not (Test-Path -LiteralPath $Directory -PathType Container)) {
    return @("Source not downloaded")
  }
  $files = @(
    Get-ChildItem -LiteralPath $Directory -File |
      Where-Object { $_.Name -match "^(LICENSE|COPYING|NOTICE)(?:$|[._-])" } |
      ForEach-Object { $_.Name }
  )
  if ($files.Count -eq 0) {
    return @("No matching root file")
  }
  return $files
}

function Get-TargetCargoPackages([string]$Target) {
  $cargoOutput = & cargo metadata --locked --format-version 1 --filter-platform $Target
  if ($LASTEXITCODE -ne 0) {
    throw "Cargo metadata failed for target '$Target' with exit code $LASTEXITCODE."
  }
  $metadata = ($cargoOutput -join [Environment]::NewLine) | ConvertFrom-Json
  $packagesById = @{}
  foreach ($package in $metadata.packages) {
    $packagesById[$package.id] = $package
  }
  $nodesById = @{}
  foreach ($node in $metadata.resolve.nodes) {
    $nodesById[$node.id] = $node
  }

  $visited = @{}
  $stack = [System.Collections.Generic.List[string]]::new()
  foreach ($packageId in $metadata.workspace_members) {
    if ($packagesById[$packageId].name -in $releaseWorkspaceNames) {
      [void]$stack.Add($packageId)
    }
  }
  while ($stack.Count -gt 0) {
    $last = $stack.Count - 1
    $packageId = $stack[$last]
    $stack.RemoveAt($last)
    if ($visited.ContainsKey($packageId)) {
      continue
    }
    $visited[$packageId] = $true
    $node = $nodesById[$packageId]
    if (-not $node) {
      continue
    }
    foreach ($dependency in $node.deps) {
      $isBuildDependency = $false
      foreach ($dependencyKind in $dependency.dep_kinds) {
        if ($null -eq $dependencyKind.kind -or $dependencyKind.kind -eq "build") {
          $isBuildDependency = $true
          break
        }
      }
      if ($isBuildDependency) {
        [void]$stack.Add($dependency.pkg)
      }
    }
  }

  foreach ($packageId in $visited.Keys) {
    $package = $packagesById[$packageId]
    if ($package.source) {
      [PSCustomObject]@{
        Id = $package.id
        Name = $package.name
        Version = $package.version
        License = $package.license
        ManifestPath = $package.manifest_path
      }
    }
  }
}

$rustPackagesById = @{}
foreach ($target in @("x86_64-pc-windows-msvc", "wasm32-unknown-unknown")) {
  foreach ($package in @(Get-TargetCargoPackages -Target $target)) {
    if (-not $rustPackagesById.ContainsKey($package.Id)) {
      $rustPackagesById[$package.Id] = [PSCustomObject]@{
        Name = $package.Name
        Version = $package.Version
        License = $package.License
        ManifestPath = $package.ManifestPath
        Targets = [System.Collections.Generic.List[string]]::new()
      }
    }
    [void]$rustPackagesById[$package.Id].Targets.Add($target)
  }
}
$rustPackages = @($rustPackagesById.Values)

$pnpmOutput = & pnpm licenses list --prod --json
if ($LASTEXITCODE -ne 0) {
  throw "pnpm license metadata report failed with exit code $LASTEXITCODE."
}
$pnpmReport = ($pnpmOutput -join [Environment]::NewLine) | ConvertFrom-Json
$javascriptPackages = @(
  foreach ($licenseGroup in $pnpmReport.PSObject.Properties) {
    foreach ($package in $licenseGroup.Value) {
      $packageLicenseFiles = @(
        foreach ($packagePath in $package.paths) {
          Get-RootLicenseFiles -Directory $packagePath
        }
      )
      [PSCustomObject]@{
        Name = $package.name
        Version = $package.versions -join ", "
        License = $package.license
        LicenseFiles = ($packageLicenseFiles | Sort-Object -Unique) -join ", "
      }
    }
  }
)

$rustPackages = @(
  foreach ($package in $rustPackages) {
    $licenseFiles = Get-RootLicenseFiles -Directory (Split-Path -Parent $package.ManifestPath)
    [PSCustomObject]@{
      Name = $package.Name
      Version = $package.Version
      License = $package.License
      Targets = $package.Targets -join ", "
      LicenseFiles = ($licenseFiles -join ", ")
    }
  }
)

$missingRustLicense = @($rustPackages | Where-Object { [string]::IsNullOrWhiteSpace($_.License) })
$missingJavaScriptLicense = @(
  $javascriptPackages | Where-Object { [string]::IsNullOrWhiteSpace($_.License) }
)
$missingRustText = @(
  $rustPackages |
    Where-Object { $_.LicenseFiles -match "No matching root file|Source not downloaded" }
)
$missingJavaScriptText = @(
  $javascriptPackages |
    Where-Object { $_.LicenseFiles -match "No matching root file|Source not downloaded" }
)
$lines = [System.Collections.Generic.List[string]]::new()
$lines.Add("# Third-party license metadata report")
$lines.Add("")
$lines.Add("Report-only inventory from locked dependency metadata. It does not approve license terms or replace upstream license texts and notices.")
$lines.Add("")
$lines.Add("## Summary")
$lines.Add("")
$lines.Add("| Ecosystem | Packages | Missing declared license | No matching root license/notice file |")
$lines.Add("| --- | ---: | ---: | ---: |")
$lines.Add("| Windows + WASM Rust build graph | $($rustPackages.Count) | $($missingRustLicense.Count) | $($missingRustText.Count) |")
$lines.Add("| Production JavaScript graph | $($javascriptPackages.Count) | $($missingJavaScriptLicense.Count) | $($missingJavaScriptText.Count) |")
$lines.Add("")
$lines.Add("## Rust packages")
$lines.Add("")
$lines.Add("| Target(s) | Package | Version | Declared license | Root license/notice files |")
$lines.Add("| --- | --- | --- | --- | --- |")
foreach ($package in ($rustPackages | Sort-Object Name, Version)) {
  $license = if ([string]::IsNullOrWhiteSpace($package.License)) {
    "MISSING"
  } else {
    $package.License
  }
  $lines.Add("| $($package.Targets) | ``$($package.Name)`` | ``$($package.Version)`` | ``$license`` | $($package.LicenseFiles) |")
}
$lines.Add("")
$lines.Add("## Production JavaScript packages")
$lines.Add("")
$lines.Add("| Package | Version | Declared license | Root license/notice files |")
$lines.Add("| --- | --- | --- | --- |")
foreach ($package in ($javascriptPackages | Sort-Object Name, Version)) {
  $license = if ([string]::IsNullOrWhiteSpace($package.License)) {
    "MISSING"
  } else {
    $package.License
  }
  $lines.Add("| ``$($package.Name)`` | ``$($package.Version)`` | ``$license`` | $($package.LicenseFiles) |")
}
$lines.Add("")

$resolvedOutputPath = [System.IO.Path]::GetFullPath($OutputPath)
$outputDirectory = [System.IO.Path]::GetDirectoryName($resolvedOutputPath)
if (-not [string]::IsNullOrWhiteSpace($outputDirectory)) {
  New-Item -ItemType Directory -Path $outputDirectory -Force | Out-Null
}
$report = $lines -join [Environment]::NewLine
Set-Content -LiteralPath $resolvedOutputPath -Value $report -Encoding utf8
Write-Host "Wrote report for $($rustPackages.Count) Rust and $($javascriptPackages.Count) production JavaScript packages to $resolvedOutputPath"

if (-not [string]::IsNullOrWhiteSpace($env:GITHUB_STEP_SUMMARY)) {
  Add-Content -LiteralPath $env:GITHUB_STEP_SUMMARY -Value $report -Encoding utf8
}
