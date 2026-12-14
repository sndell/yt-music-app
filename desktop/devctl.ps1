# Client for the dev control surface of a running debug build (desktop\dev.ps1).
#
#   .\desktop\devctl.ps1 health
#   .\desktop\devctl.ps1 call get_volume
#   .\desktop\devctl.ps1 call search '["daft punk"]'
#   .\desktop\devctl.ps1 eval "document.title"
#   .\desktop\devctl.ps1 eval "innerHeight" -Window popout
#   .\desktop\devctl.ps1 logs -Limit 50
#   .\desktop\devctl.ps1 call quit_app
#
# A `call` reaches the same handler as the page, so a write method changes the
# signed-in account exactly like the app's own buttons.
param(
    [Parameter(Position = 0)][ValidateSet("health", "call", "eval", "logs")][string]$Command = "health",
    [Parameter(Position = 1)][string]$Target,
    [Parameter(Position = 2)][string]$Json,
    [string]$Window = "main",
    [int]$Limit = 100,
    [string]$DataDir
)

$ErrorActionPreference = "Stop"

if (-not $DataDir) {
    $DataDir = if ($env:YTM_DATA_DIR) { $env:YTM_DATA_DIR } else { Join-Path $PSScriptRoot ".data" }
}
$discovery = Join-Path $DataDir "dev.json"
if (-not (Test-Path $discovery)) {
    Write-Error "No running dev build: $discovery is missing. Start one with desktop\dev.ps1, or pass -DataDir."
    exit 1
}
$info = Get-Content $discovery -Raw | ConvertFrom-Json
$base = "http://127.0.0.1:$($info.port)"

function Send-Json([string]$Path, $Body) {
    $bytes = [System.Text.Encoding]::UTF8.GetBytes(($Body | ConvertTo-Json -Depth 50 -Compress))
    Invoke-RestMethod -Method Post -Uri "$base$Path" -Body $bytes -ContentType "application/json; charset=utf-8" -TimeoutSec 60
}

try {
    switch ($Command) {
        "health" { $result = Invoke-RestMethod -Uri "$base/health" -TimeoutSec 10 }
        "logs" {
            $result = Invoke-RestMethod -Uri "$base/logs?limit=$Limit" -TimeoutSec 10
            $result.lines
            return
        }
        "call" {
            if (-not $Target) { throw "call needs a method name" }
            # The JSON goes through as written: Windows PowerShell's ConvertTo-Json
            # mangles one-element arrays. A bare value is one argument; an array
            # is the argument list.
            $rawArgs = "[]"
            if ($Json) {
                $rawArgs = if ($Json.TrimStart().StartsWith("[")) { $Json } else { "[$Json]" }
            }
            $body = '{"method":' + ($Target | ConvertTo-Json) + ',"args":' + $rawArgs + '}'
            $result = Invoke-RestMethod -Method Post -Uri "$base/call" -Body ([System.Text.Encoding]::UTF8.GetBytes($body)) -ContentType "application/json; charset=utf-8" -TimeoutSec 60
        }
        "eval" {
            if (-not $Target) { throw "eval needs a script" }
            $result = Send-Json "/eval" @{ js = $Target; window = $Window }
        }
    }
} catch [System.Net.WebException] {
    Write-Error "The dev build (pid $($info.pid), port $($info.port)) did not answer: $($_.Exception.Message). If it was killed, delete $discovery."
    exit 1
}
$result | ConvertTo-Json -Depth 50
