# Run the Tauri app in dev: Vite on port 1420 (started by the Tauri CLI through
# beforeDevCommand) and a debug build of desktop/app that loads it.
#
#   .\desktop\dev.ps1
#   .\desktop\dev.ps1 -DataDir C:\path\to\data
#
# State (sign-in, preferences, cache, the WebView2 profile, dev.json, the log)
# lives in -DataDir, else $env:YTM_DATA_DIR, else desktop\.data.
# Drive the running app with .\desktop\devctl.ps1.
param(
    [string]$DataDir,
    [Parameter(ValueFromRemainingArguments = $true)][string[]]$TauriArgs
)

# Native tools write progress to stderr; under "Stop" Windows PowerShell 5.1
# turns the first line into a terminating error.
$ErrorActionPreference = "Continue"

$repo = Split-Path -Parent $PSScriptRoot
$ui = Join-Path $repo "ui"

if (-not $DataDir) {
    $DataDir = if ($env:YTM_DATA_DIR) { $env:YTM_DATA_DIR } else { Join-Path $PSScriptRoot ".data" }
}
$env:YTM_DATA_DIR = (New-Item -ItemType Directory -Force -Path $DataDir).FullName
Write-Host "Data dir: $env:YTM_DATA_DIR"

if (-not (Test-Path (Join-Path $ui "node_modules"))) {
    if (-not (Get-Command pnpm -ErrorAction SilentlyContinue)) {
        Write-Error "pnpm is not on PATH, and ui\node_modules is missing."
        exit 1
    }
    & pnpm --dir $ui install --prefer-offline
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}

$tauri = Join-Path $ui "node_modules\.bin\tauri.cmd"
Push-Location (Join-Path $PSScriptRoot "app")
try {
    & $tauri dev @TauriArgs
    exit $LASTEXITCODE
} finally {
    Pop-Location
}
