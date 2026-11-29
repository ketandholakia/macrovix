#Requires -Version 7.5
$ErrorActionPreference = 'Stop'
$fixture = Join-Path $PSScriptRoot 'fixtures/MacroVixPhase00.bas'
$expectedHash = '8F45688ABEF101FFEFA0EEA07BFBE79FE839A2D71A021E53F9D4476550B0A524'
$expectedMarker = 'MACROVIX_PHASE_00_OK'

# Offline acceptance fixtures. These checks do not inspect, install or invoke a native macro project.
function Test-InvocationEligibility([string] $SourceHash, [bool] $RectangleGatePassed,
    [bool] $ExplicitlyAuthorized, [bool] $NativeProjectAndReturnBehaviorVerified) {
    ($SourceHash -ceq $expectedHash) -and $RectangleGatePassed -and $ExplicitlyAuthorized -and $NativeProjectAndReturnBehaviorVerified
}

function Test-ExactMarker($Value) {
    ($Value -is [string]) -and ($Value -ceq $expectedMarker)
}

$actualHash = (Get-FileHash -LiteralPath $fixture -Algorithm SHA256).Hash
if ($actualHash -cne $expectedHash -or (Test-InvocationEligibility ('0' * 64) $true $true $true)) {
    throw 'Fixture source identity check failed.'
}
'PASS pinned fixture fingerprint and mismatched-source rejection'

if ((Test-InvocationEligibility $actualHash $false $true $true) -or
    (Test-InvocationEligibility $actualHash $true $false $true) -or
    (Test-InvocationEligibility $actualHash $true $true $false) -or
    -not (Test-InvocationEligibility $actualHash $true $true $true)) {
    throw 'Simulated VBA eligibility policy failed.'
}
'PASS VBA eligibility requires rectangle gate, explicit approval and verified native project/return behavior'

if (-not (Test-ExactMarker $expectedMarker) -or (Test-ExactMarker $expectedMarker.ToLowerInvariant()) -or
    (Test-ExactMarker "$expectedMarker ") -or (Test-ExactMarker $null) -or (Test-ExactMarker 1)) {
    throw 'Simulated result acceptance policy failed.'
}
'PASS exact typed VBA marker acceptance (simulated values only)'
