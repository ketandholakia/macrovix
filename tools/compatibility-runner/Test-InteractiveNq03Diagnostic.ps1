<#
.SYNOPSIS
    Offline synthetic worker-thread test for Invoke-InteractiveNq03Diagnostic.ps1.
.DESCRIPTION
    Extracts the exact C# Probe source from Invoke-InteractiveNq03Diagnostic.ps1
    (zero COM, zero GetActiveObject, zero CoCreateInstance) and verifies STA
    worker-thread message collection, result propagation, exception capture,
    finally cleanup, no PowerShell Runspace dependency on the worker thread,
    and failure exit codes.
#>
[CmdletBinding()]
param()

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$diagScript = Join-Path $PSScriptRoot 'Invoke-InteractiveNq03Diagnostic.ps1'
$scriptText = Get-Content -LiteralPath $diagScript -Raw
if ($scriptText -notmatch "(?s)\`$csSource = @'\r?\n(.*?)\r?\n'@") {
    throw "Could not extract `$csSource from $diagScript"
}
$csSource = $Matches[1]

$harnessSource = @'
namespace MacroVixInteractiveNq03Tests
{
    using System;
    using MacroVixInteractiveNq03;

    public static class SyntheticRunner
    {
        public static DiagnosticResult RunSuccessCase()
        {
            return Probe.RunSynthetic(log =>
            {
                var runspaceType = Type.GetType("System.Management.Automation.Runspaces.Runspace, System.Management.Automation");
                var defaultRunspace = runspaceType?.GetProperty("DefaultRunspace")?.GetValue(null);
                if (defaultRunspace != null)
                {
                    throw new InvalidOperationException("Worker thread unexpectedly had a PowerShell Runspace.");
                }
                log("SYNTHETIC_STEP=1");
                log("SYNTHETIC_STEP=2");
                return 0;
            });
        }

        public static DiagnosticResult RunFailureCodeCase(int code)
        {
            return Probe.RunSynthetic(log =>
            {
                log($"SYNTHETIC_FAIL_CODE={code}");
                return code;
            });
        }

        public static DiagnosticResult RunExceptionCase()
        {
            return Probe.RunSynthetic(log =>
            {
                log("BEFORE_THROW");
                throw new InvalidOperationException("Simulated worker failure");
            });
        }
    }
}
'@

if (-not ('MacroVixInteractiveNq03Tests.SyntheticRunner' -as [type])) {
    Add-Type -TypeDefinition ($csSource + "`n" + $harnessSource) -Language CSharp
}

function Assert-True([bool]$Condition, [string]$Message) {
    if (-not $Condition) {
        throw "ASSERTION FAILED: $Message"
    }
}

# 1. Successful result propagation, STA state, message collection, no Runspace dependency
$ok = [MacroVixInteractiveNq03Tests.SyntheticRunner]::RunSuccessCase()
Assert-True ($ok.ExitCode -eq 0) "Expected ExitCode 0, got $($ok.ExitCode)"
Assert-True ($ok.WorkerApartmentState -eq [System.Threading.ApartmentState]::STA) "Expected STA worker thread"
Assert-True ($ok.CleanupExecuted) "Expected CleanupExecuted=true on success"
Assert-True ([string]::IsNullOrEmpty($ok.UnhandledException)) "Expected no exception on success"
Assert-True ($ok.Messages -contains 'SYNTHETIC_STEP=1') "Missing SYNTHETIC_STEP=1"
Assert-True ($ok.Messages -contains 'SYNTHETIC_STEP=2') "Missing SYNTHETIC_STEP=2"
Assert-True (@($ok.Messages | Where-Object { $_ -like 'CLEANUP_RELEASED_OBJECTS=0*' }).Count -eq 1) "Missing cleanup message"

# 2. Failure exit codes (3=ROT fail, 4=docs!=0, 5=VBE fault)
foreach ($code in @(3, 4, 5)) {
    $fail = [MacroVixInteractiveNq03Tests.SyntheticRunner]::RunFailureCodeCase($code)
    Assert-True ($fail.ExitCode -eq $code) "Expected ExitCode $code, got $($fail.ExitCode)"
    Assert-True ($fail.CleanupExecuted) "Expected CleanupExecuted=true on exit code $code"
    Assert-True ($fail.Messages -contains "SYNTHETIC_FAIL_CODE=$code") "Missing SYNTHETIC_FAIL_CODE=$code"
}

# 3. Exception propagation without terminating PowerShell + cleanup execution
$err = [MacroVixInteractiveNq03Tests.SyntheticRunner]::RunExceptionCase()
Assert-True ($err.ExitCode -eq 1) "Expected ExitCode 1 on exception, got $($err.ExitCode)"
Assert-True ($err.CleanupExecuted) "Expected CleanupExecuted=true on exception"
Assert-True (-not [string]::IsNullOrEmpty($err.UnhandledException)) "Expected UnhandledException to be captured"
Assert-True ($err.UnhandledException -like '*Simulated worker failure*') "Missing exception message"
Assert-True ($err.Messages -contains 'BEFORE_THROW') "Missing BEFORE_THROW message"

Write-Output 'PASS: Test-InteractiveNq03Diagnostic (success, failure codes 3/4/5, exception capture, finally cleanup, STA, zero Runspace dependency)'
