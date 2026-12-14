# The one command that proves the surfaces agree. Run it before a commit; the
# same script runs in CI and before a release build.
#
# The contract test (desktop/core/tests/contract.rs) checks that every method
# the page calls has a Rust handler and every event Rust pushes is declared.
# It reads files only, so it never touches the signed-in account.
$ErrorActionPreference = "Continue"

Push-Location "$PSScriptRoot\desktop"
try {
    & cargo test -p ytm-core --quiet
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    & cargo clippy --workspace --quiet -- -D warnings
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
} finally {
    Pop-Location
}

Push-Location "$PSScriptRoot\ui"
try {
    & pnpm exec tsc -b
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    # --quiet hides the pre-existing react-hooks warnings; errors still fail.
    & pnpm exec eslint . --quiet
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
} finally {
    Pop-Location
}

Write-Host "checks: green"
