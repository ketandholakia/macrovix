# T2-12 clean-checkout verification: clone the exact final commit into a fresh
# temporary directory and run doctor + the full pipeline there, verifying the
# tree stays clean. Usage: pwsh -File scripts/clean-checkout-verify.ps1 [-Commit <sha>]
param(
    [string]$Commit = ""
)
$ErrorActionPreference = "Stop"
$repo = "https://github.com/ketandholakia/macrovix.git"
if (-not $Commit) { $Commit = git rev-parse HEAD }
$destination = Join-Path ([System.IO.Path]::GetTempPath()) ("macrovix-clean-" + $Commit.Substring(0, 8) + "-" + (Get-Random))
Write-Host "clean-checkout: verifying commit $Commit into $destination"
git clone --no-checkout $repo $destination | Out-Host
git -C $destination checkout --detach $Commit | Out-Host
try {
    & (Join-Path $destination "scripts/doctor.ps1") 2>&1 | Select-String "PASS|FAIL" | Out-Host
    if ($LASTEXITCODE -ne 0) { throw "doctor failed" }
    & (Join-Path $destination "scripts/verify.ps1") 2>&1 | Select-String "PASS|FAIL|drift|VERIFY_EXIT|test result: ok|error" | Select-Object -Last 30 | Out-Host
    if ($LASTEXITCODE -ne 0) { throw "verify failed" }
    $dirty = git -C $destination status --porcelain
    if ($dirty) {
        Write-Host "UNEXPECTED tracked modifications after verification:"
        Write-Host $dirty
        throw "clean tree check failed"
    }
    Write-Host "PASS clean-checkout verification: commit $Commit, doctor + full pipeline exit 0, tree clean."
} finally {
    Remove-Item -Recurse -Force $destination -ErrorAction SilentlyContinue
}
