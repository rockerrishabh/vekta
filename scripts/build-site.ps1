# Assemble the combined Cloudflare Pages `dist/` bundle locally.
$ErrorActionPreference = 'Stop'

$root = Split-Path -Parent $PSScriptRoot
$dist = Join-Path $root 'dist'

if (Test-Path $dist) {
    Remove-Item -Path $dist -Recurse -Force
}
New-Item -ItemType Directory -Path $dist | Out-Null

# 1. Landing page, /app stub, _headers, _redirects
Copy-Item -Path (Join-Path $root 'web-site\*') -Destination $dist -Recurse -Force

# 2. Build mdBook into dist/docs
mdbook build (Join-Path $root 'docs\book') --dest-dir (Join-Path $dist 'docs')

Write-Host "Assembled Cloudflare Pages bundle at $dist"
