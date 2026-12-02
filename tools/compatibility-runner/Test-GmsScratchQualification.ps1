<#
.SYNOPSIS
    Offline synthetic worker-thread & startup-readiness test for Invoke-GmsScratchQualification.ps1.
#>
[CmdletBinding()]
param()

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$scriptPath = Join-Path $PSScriptRoot 'Invoke-GmsScratchQualification.ps1'
$scriptText = Get-Content -LiteralPath $scriptPath -Raw
if ($scriptText -notmatch "(?s)\`$csSource = @'\r?\n(.*?)\r?\n'@") {
    throw "Could not extract `$csSource from $scriptPath"
}
$csSource = $Matches[1]

$harnessSource = @'
namespace MacroVixNq03bTests
{
    using System;
    using System.Collections.Generic;
    using System.Diagnostics;
    using System.Runtime.InteropServices;
    using MacroVixNq03b;

    public static class SyntheticRunner
    {
        public static QualificationResult RunImmediateVersionOk()
        {
            return Runner.RunSynthetic((filter, log, res) =>
            {
                var rt = Type.GetType("System.Management.Automation.Runspaces.Runspace, System.Management.Automation");
                if (rt?.GetProperty("DefaultRunspace")?.GetValue(null) != null)
                    throw new InvalidOperationException("Unexpected PowerShell Runspace on worker thread.");

                var sw = Stopwatch.StartNew();
                var msgs = new List<string>();
                string ver = Runner.ProbeStartupReadiness(() => "23.5.0.506", sw, 500, 10, msgs, out int attempts, out int exit);
                foreach (var m in msgs) log(m);
                res.ReadinessAttempts = attempts;
                filter.Mode = ComFilterMode.MutationFailFast;
                res.FilterModeBeforeMutation = filter.Mode;
                return ver == "23.5.0.506" ? 0 : exit;
            });
        }

        public static QualificationResult RunTransientRejectThenSuccess()
        {
            return Runner.RunSynthetic((filter, log, res) =>
            {
                int calls = 0;
                var sw = Stopwatch.StartNew();
                var msgs = new List<string>();
                string ver = Runner.ProbeStartupReadiness(() =>
                {
                    calls++;
                    if (calls == 1) throw new COMException("Rejected", Runner.HResultRpcCallRejected);
                    if (calls == 2) throw new COMException("RetryLater", Runner.HResultServerCallRetryLater);
                    return "23.5.0.506";
                }, sw, 2000, 10, msgs, out int attempts, out int exit);
                foreach (var m in msgs) log(m);
                res.ReadinessAttempts = attempts;
                filter.Mode = ComFilterMode.MutationFailFast;
                res.FilterModeBeforeMutation = filter.Mode;
                return ver == "23.5.0.506" ? 0 : exit;
            });
        }

        public static QualificationResult RunDeadlineExhaustion()
        {
            return Runner.RunSynthetic((filter, log, res) =>
            {
                var sw = Stopwatch.StartNew();
                var msgs = new List<string>();
                string ver = Runner.ProbeStartupReadiness(
                    () => throw new COMException("StillStarting", Runner.HResultRpcCallRejected),
                    sw, 40, 15, msgs, out int attempts, out int exit);
                foreach (var m in msgs) log(m);
                res.ReadinessAttempts = attempts;
                return ver == null ? exit : 0;
            });
        }

        public static QualificationResult RunServerFaultImmediateReject()
        {
            return Runner.RunSynthetic((filter, log, res) =>
            {
                var sw = Stopwatch.StartNew();
                var msgs = new List<string>();
                string ver = Runner.ProbeStartupReadiness(
                    () => throw new COMException("ServerFault", Runner.HResultServerFault),
                    sw, 2000, 10, msgs, out int attempts, out int exit);
                foreach (var m in msgs) log(m);
                res.ReadinessAttempts = attempts;
                return ver == null ? exit : 0;
            });
        }

        public static QualificationResult RunUnexpectedHresultReject()
        {
            return Runner.RunSynthetic((filter, log, res) =>
            {
                var sw = Stopwatch.StartNew();
                var msgs = new List<string>();
                string ver = Runner.ProbeStartupReadiness(
                    () => throw new COMException("E_FAIL", unchecked((int)0x80004005)),
                    sw, 2000, 10, msgs, out int attempts, out int exit);
                foreach (var m in msgs) log(m);
                res.ReadinessAttempts = attempts;
                return ver == null ? exit : 0;
            });
        }

        public static QualificationResult RunUncertainMutationPreservesMarker()
        {
            return Runner.RunSynthetic((filter, log, res) =>
            {
                filter.Mode = ComFilterMode.MutationFailFast;
                res.FilterModeBeforeMutation = filter.Mode;
                res.UncertainMutation = true;
                log("SIMULATED_UNCERTAIN_MUTATION=True");
                return 5;
            });
        }

        public static QualificationResult RunThrow() =>
            Runner.RunSynthetic((filter, log, res) => { log("BEFORE_THROW"); throw new InvalidOperationException("Simulated fault"); });
    }
}
'@

if (-not ('MacroVixNq03bTests.SyntheticRunner' -as [type])) {
    Add-Type -TypeDefinition ($csSource + "`n" + $harnessSource) -Language CSharp
}

function Assert-True([bool]$Cond, [string]$Msg) {
    if (-not $Cond) { throw "ASSERTION FAILED: $Msg" }
}

$r1 = [MacroVixNq03bTests.SyntheticRunner]::RunImmediateVersionOk()
Assert-True ($r1.ExitCode -eq 0) "Immediate OK failed"
Assert-True ($r1.ReadinessAttempts -eq 1) "Expected 1 attempt"
Assert-True ($r1.WorkerApartmentState -eq [System.Threading.ApartmentState]::STA) "Expected STA"
Assert-True ($r1.FilterModeBeforeMutation -eq [MacroVixNq03b.ComFilterMode]::MutationFailFast) "Expected MutationFailFast"
Assert-True ($r1.CleanupExecuted -and $r1.FilterRestored) "Expected cleanup & filter restore"

$r2 = [MacroVixNq03bTests.SyntheticRunner]::RunTransientRejectThenSuccess()
Assert-True ($r2.ExitCode -eq 0) "Transient reject + retry later should succeed"
Assert-True ($r2.ReadinessAttempts -eq 3) "Expected 3 attempts, got $($r2.ReadinessAttempts)"
Assert-True ($r2.FilterModeBeforeMutation -eq [MacroVixNq03b.ComFilterMode]::MutationFailFast) "Expected MutationFailFast"
Assert-True ($r2.CleanupExecuted) "Expected cleanup"

$r3 = [MacroVixNq03bTests.SyntheticRunner]::RunDeadlineExhaustion()
Assert-True ($r3.ExitCode -eq 7) "Expected ExitCode 7 on deadline exhaustion, got $($r3.ExitCode)"
Assert-True ($r3.ReadinessAttempts -ge 2) "Expected multiple attempts before deadline"
Assert-True ($r3.CleanupExecuted) "Expected cleanup on deadline"

$r4 = [MacroVixNq03bTests.SyntheticRunner]::RunServerFaultImmediateReject()
Assert-True ($r4.ExitCode -eq 8) "Expected ExitCode 8 on SERVERFAULT, got $($r4.ExitCode)"
Assert-True ($r4.ReadinessAttempts -eq 1) "SERVERFAULT must not retry"

$r5 = [MacroVixNq03bTests.SyntheticRunner]::RunUnexpectedHresultReject()
Assert-True ($r5.ExitCode -eq 9) "Expected ExitCode 9 on unexpected HRESULT, got $($r5.ExitCode)"
Assert-True ($r5.ReadinessAttempts -eq 1) "Unexpected HRESULT must not retry"

$r6 = [MacroVixNq03bTests.SyntheticRunner]::RunUncertainMutationPreservesMarker()
Assert-True ($r6.ExitCode -eq 5 -and $r6.UncertainMutation) "Expected UncertainMutation=true and ExitCode 5"
Assert-True ($r6.CleanupExecuted) "Expected cleanup"

$r7 = [MacroVixNq03bTests.SyntheticRunner]::RunThrow()
Assert-True ($r7.ExitCode -eq 1 -and $r7.CleanupExecuted) "Expected ExitCode 1 and cleanup"
Assert-True ($r7.UnhandledException -like '*Simulated fault*') "Expected captured exception"

Write-Output 'PASS: Test-GmsScratchQualification (immediate OK, transient 0x80010001/0x8001010A, deadline=7, SERVERFAULT=8 no-retry, unexpected=9 no-retry, MutationFailFast, uncertain marker, STA, cleanup)'
