<#
.SYNOPSIS
    Offline synthetic worker-thread test for Invoke-GmsScratchQualification.ps1.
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
    using MacroVixNq03b;

    public static class SyntheticRunner
    {
        public static QualificationResult RunOk()
        {
            return Runner.RunSynthetic(log =>
            {
                var rt = Type.GetType("System.Management.Automation.Runspaces.Runspace, System.Management.Automation");
                if (rt?.GetProperty("DefaultRunspace")?.GetValue(null) != null)
                    throw new InvalidOperationException("Unexpected PowerShell Runspace on worker thread.");
                log("SYNTHETIC_OK=1");
                return 0;
            });
        }

        public static QualificationResult RunFail(int code) =>
            Runner.RunSynthetic(log => { log($"SYNTHETIC_FAIL={code}"); return code; });

        public static QualificationResult RunThrow() =>
            Runner.RunSynthetic(log => { log("BEFORE_THROW"); throw new InvalidOperationException("Simulated fault"); });
    }
}
'@

if (-not ('MacroVixNq03bTests.SyntheticRunner' -as [type])) {
    Add-Type -TypeDefinition ($csSource + "`n" + $harnessSource) -Language CSharp
}

function Assert-True([bool]$Cond, [string]$Msg) {
    if (-not $Cond) { throw "ASSERTION FAILED: $Msg" }
}

$ok = [MacroVixNq03bTests.SyntheticRunner]::RunOk()
Assert-True ($ok.ExitCode -eq 0) "Expected ExitCode 0"
Assert-True ($ok.WorkerApartmentState -eq [System.Threading.ApartmentState]::STA) "Expected STA"
Assert-True ($ok.CleanupExecuted) "Expected CleanupExecuted"
Assert-True ($ok.Messages -contains 'SYNTHETIC_OK=1') "Missing SYNTHETIC_OK=1"

foreach ($code in @(3, 4, 5, 6)) {
    $f = [MacroVixNq03bTests.SyntheticRunner]::RunFail($code)
    Assert-True ($f.ExitCode -eq $code) "Expected ExitCode $code"
    Assert-True ($f.CleanupExecuted) "Expected CleanupExecuted on $code"
}

$ex = [MacroVixNq03bTests.SyntheticRunner]::RunThrow()
Assert-True ($ex.ExitCode -eq 1) "Expected ExitCode 1"
Assert-True ($ex.CleanupExecuted) "Expected CleanupExecuted on exception"
Assert-True ($ex.UnhandledException -like '*Simulated fault*') "Missing exception detail"

Write-Output 'PASS: Test-GmsScratchQualification (STA, zero Runspace, exit codes 0/3/4/5/6, exception capture, finally cleanup)'
