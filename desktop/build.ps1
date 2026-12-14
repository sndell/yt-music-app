# Build the release YTMusic.exe: the repo checks, `vite build --base ./` (the
# CLI's beforeBuildCommand), then a release build of desktop/app with the page
# embedded. No installer: the plain exe lands in build\dist\<yyyy-MM-dd_HHmm>\.
$ErrorActionPreference = "Continue"

$repo = Split-Path -Parent $PSScriptRoot
$ui = Join-Path $repo "ui"

& (Join-Path $repo "check.ps1")
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

if (-not (Test-Path (Join-Path $ui "node_modules"))) {
    & pnpm --dir $ui install --prefer-offline
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}

Push-Location (Join-Path $PSScriptRoot "app")
try {
    & (Join-Path $ui "node_modules\.bin\tauri.cmd") build --no-bundle
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
} finally {
    Pop-Location
}

$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $PSScriptRoot "target" }
$exe = Join-Path $target "release\YTMusic.exe"
if (-not (Test-Path $exe)) {
    Write-Error "The build finished but $exe is missing."
    exit 1
}
$out = Join-Path $repo ("build\dist\" + (Get-Date -Format "yyyy-MM-dd_HHmm"))
New-Item -ItemType Directory -Force -Path $out | Out-Null
Copy-Item $exe (Join-Path $out "YTMusic.exe") -Force
$size = (Get-Item (Join-Path $out "YTMusic.exe")).Length / 1MB
Write-Host ("Built {0} ({1:N1} MB)" -f (Join-Path $out "YTMusic.exe"), $size)
