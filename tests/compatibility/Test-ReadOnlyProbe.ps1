#Requires -Version 7.5

param(
    [Parameter(Mandatory)]
    [string] $ProbePath,
    [ValidateRange(1, [int]::MaxValue)]
    [int] $CorelProcessId
)

$ErrorActionPreference = 'Stop'
$probe = (Get-Item -LiteralPath $ProbePath).FullName

function Invoke-Probe {
    param([int] $ExitCode, [string[]] $Arguments)

    $body = & $probe @Arguments
    $actual = $LASTEXITCODE
    $result = ($body -join "`n") | ConvertFrom-Json
    if ($actual -ne $ExitCode) {
        throw "Unexpected exit $actual for '$Arguments': $($body -join ' ')"
    }
    $result
}

function Assert-Condition {
    param([string] $Name, [bool] $Condition)
    if (-not $Condition) {
        throw "Failed: $Name"
    }
    Write-Host "PASS $Name"
}

function Test-Pump {
    param($Pump)
    $Pump.Apartment -eq 'STA' -and $Pump.ComApartment -in 'Sta', 'MainSta' -and
        $Pump.PostedMessageReceived -and $Pump.StaThreadId -ne $Pump.CallerThreadId
}

if (-not $PSBoundParameters.ContainsKey('CorelProcessId')) {
    # Infrastructure tests only. No active CorelDRAW object is acquired.
    $diagnostic = Invoke-Probe 0 @('diagnose')
    Assert-Condition 'x64 .NET diagnostic' ($diagnostic.Outcome -eq 'SUCCEEDED' -and $diagnostic.Result.Architecture -eq 'X64')
    Assert-Condition 'dedicated COM STA receives posted Windows work message' (Test-Pump $diagnostic.Result.Pump)
    $invalid = Invoke-Probe 2 @('attach', '0')
    Assert-Condition 'invalid PID rejected at the CLI' ($invalid.Stage -eq 'arguments' -and $invalid.Error.Code -eq 'INVALID_ARGUMENTS')

    $discovery = Invoke-Probe 0 @('discover')
    Assert-Condition 'x64 registration and executable discovery' (
        $discovery.Result.ProgId -eq 'CorelDRAW.Application.23' -and
        $discovery.Result.Build -eq '23.5.0.506' -and
        $discovery.Result.BinaryArchitecture -eq 'x64' -and
        (Test-Path -LiteralPath $discovery.Result.TypeLibraryPath))
    $wrongProcess = Invoke-Probe 1 @('attach', "$PID")
    Assert-Condition 'non-Corel process rejected before ROT lookup' (
        $wrongProcess.Stage -eq 'process-selection' -and $wrongProcess.Error.Code -eq 'WRONG_PROCESS')
    return
}

$corelBefore = Get-Process -Name CorelDRW
$selected = $corelBefore | Where-Object Id -eq $CorelProcessId
if (-not $selected) {
    throw 'The explicitly selected CorelDRAW process must already be running.'
}
$expectedStart = $selected.StartTime.ToUniversalTime().ToString('o')

for ($attempt = 1; $attempt -le 3; $attempt++) {
    # A fresh harness process for each planned attempt. A failure stops the suite immediately.
    $attachment = Invoke-Probe 0 @('attach', "$CorelProcessId", $expectedStart)
    $result = $attachment.Result
    $attachment | ConvertTo-Json -Depth 15
    Assert-Condition "attempt $attempt verified the selected HWND owner and build" (
        $result.Process.SelectedPid -eq $CorelProcessId -and
        $result.Process.WindowOwnerPid -eq $CorelProcessId -and
        $result.Version -eq '23.5.0.506')
    Assert-Condition "attempt $attempt received Windows work on its COM STA" (Test-Pump $result.Pump)
    Assert-Condition "attempt $attempt released owned references and disconnected" (
        $result.ReferencesReleased -ge 3 -and $result.Disconnected)
    $corelAfter = Get-Process -Name CorelDRW
    Assert-Condition "attempt $attempt did not launch or exit a CorelDRAW process" (
        -not (Compare-Object ($corelBefore.Id | Sort-Object) ($corelAfter.Id | Sort-Object)) -and
        ($corelAfter | Where-Object Id -eq $CorelProcessId).StartTime -eq $selected.StartTime)
}
