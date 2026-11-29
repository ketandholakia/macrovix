#Requires -Version 7.5
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string] $ProbePath,
    [Parameter(Mandatory)][ValidateRange(1, [int]::MaxValue)][int] $CorelProcessId,
    [Parameter(Mandatory)][string] $EvidenceDirectory,
    [Parameter(Mandatory)][string] $RecoveryStatePath,
    [switch] $AllowLocalServerActivation,
    [switch] $AllowDisposableArtwork
)

$ErrorActionPreference = 'Stop'
if (-not $AllowLocalServerActivation -or -not $AllowDisposableArtwork) {
    throw 'Both activation and disposable-artwork authorizations are required.'
}
$probe = (Get-Item -LiteralPath $ProbePath).FullName
$recovery = (Get-Item -LiteralPath $RecoveryStatePath).FullName
if (Test-Path -LiteralPath $EvidenceDirectory) {
    throw 'Evidence directory already exists. Do not reuse it or retry a dispatch.'
}
$evidence = (New-Item -ItemType Directory -Path $EvidenceDirectory).FullName

function Read-Probe([string] $Command) {
    $body = & $probe $Command
    if ($LASTEXITCODE -ne 0) { throw "$Command failed: $($body -join ' ')" }
    ($body -join "`n") | ConvertFrom-Json -DateKind String
}

function Same-Process($Left, $Right) {
    $Left.Id -eq $Right.Id -and $Left.StartedUtc -ceq $Right.StartedUtc -and
        $Left.Path -ieq $Right.Path -and $Left.Architecture -eq $Right.Architecture -and
        $Left.Session -eq $Right.Session -and $Left.UserSid -eq $Right.UserSid -and
        $Left.Elevated -eq $Right.Elevated -and $Left.Integrity -eq $Right.Integrity
}

$original = $null
foreach ($unit in 'mm', 'in', 'pt') {
    $registration = (Read-Probe discover).Result
    $before = (Read-Probe snapshot).Result
    $before | ConvertTo-Json -Depth 15 | Set-Content -LiteralPath (Join-Path $evidence "$unit-before.json")
    $target = $before.CorelDraw | Where-Object Id -eq $CorelProcessId
    $caller = $before.Probe
    if (@($before.CorelDraw).Count -ne 1 -or -not $target -or $target.Path -ine $registration.Executable -or
        $registration.Build -ne '23.5.0.506' -or $registration.ProgId -ne 'CorelDRAW.Application.23' -or
        [guid] $registration.Clsid -ne [guid] '6A5C0002-73E0-4955-850D-3E7D59090A50' -or
        $target.Architecture -ne 'x64' -or $target.Session -ne $caller.Session -or
        $target.UserSid -ne $caller.UserSid -or $target.Elevated -ne $caller.Elevated -or
        $target.Integrity -ne $caller.Integrity -or ($original -and -not (Same-Process $original $target))) {
        throw "The selected lab instance is absent, ambiguous or changed. No $unit activation dispatched."
    }
    $original = $target
    $stdout = Join-Path $evidence "$unit-output.json"
    $stderr = Join-Path $evidence "$unit-stderr.txt"
    $arguments = @('rectangle', "$($target.Id)", $target.StartedUtc, $unit,
        '--allow-local-server-activation', '--allow-disposable-artwork', '--recovery-state', "`"$recovery`"")
    Write-Host "Starting ${unit}: PID $($target.Id), created $($target.StartedUtc)"
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $worker = Start-Process -FilePath $probe -ArgumentList $arguments -PassThru -NoNewWindow `
        -RedirectStandardOutput $stdout -RedirectStandardError $stderr
    $completed = $worker.WaitForExit(30000)
    $clock.Stop()
    [ordered]@{ ProbePid = $worker.Id; Completed = $completed; ElapsedMs = $clock.Elapsed.TotalMilliseconds
        ExitCode = if ($completed) { $worker.ExitCode } else { $null } } |
        ConvertTo-Json | Set-Content -LiteralPath (Join-Path $evidence "$unit-watchdog.json")
    $after = (Read-Probe snapshot).Result
    $after | ConvertTo-Json -Depth 15 | Set-Content -LiteralPath (Join-Path $evidence "$unit-after.json")
    if (-not $completed) {
        throw "$unit watchdog expired. Outcome unknown; no retry or forced shutdown. Evidence: $evidence"
    }
    $body = Get-Content -LiteralPath $stdout -Raw | ConvertFrom-Json -DateKind String
    $case = $body.Diagnostics.RectangleCase
    [ordered]@{ Unit = $unit; Outcome = $body.Outcome; Stage = $body.Stage; Error = $body.Error
        ActivationHResult = $body.Diagnostics.ActivationHResult; ActivationMs = $body.Diagnostics.ActivationElapsedMs
        Case = $case; Session = $body.Diagnostics.Session
        RetryDecisions = $body.Diagnostics.ComCalls.RetryDecisions
        FailedNativeCalls = @($body.Diagnostics.ComCalls.Calls | Where-Object Outcome -eq 'THREW') } | ConvertTo-Json -Depth 20
    if ($worker.ExitCode -ne 0 -or $body.Outcome -ne 'SUCCEEDED' -or
        $body.Diagnostics.ActivationHResult -ne '0x00000000' -or $case.Operation.Outcome -ne 'SUCCEEDED' -or
        @($case.NegativeCases).Count -ne 10 -or
        @($case.NegativeCases | Where-Object { $_.Operation.Dispatched -or $_.Operation.Outcome -ne 'NOT_DISPATCHED' }).Count -ne 0 -or
        $case.Cleanup -ne 'CONFIRMED' -or -not $case.OriginalInventoryRestored -or
        -not $body.Diagnostics.Session.DisconnectedNormally -or @($after.CorelDraw).Count -ne 1 -or
        -not (Same-Process $target $after.CorelDraw[0])) {
        throw "$unit did not meet the rectangle gate; remaining cases skipped. Evidence: $evidence"
    }
}
Write-Host "Three disposable rectangle cases passed. Evidence: $evidence"
