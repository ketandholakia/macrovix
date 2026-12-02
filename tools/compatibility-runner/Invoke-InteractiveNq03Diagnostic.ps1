<#
.SYNOPSIS
    Standalone interactive PowerShell 7 STA diagnostic for NQ-03 (read-only ROT attach).
.DESCRIPTION
    Run manually by the operator from D:\ketan\github\macrovix in an interactive
    PowerShell 7 STA session (pwsh -NoProfile -STA -File tools/compatibility-runner/Invoke-InteractiveNq03Diagnostic.ps1).
    Performs preflight identity/hash checks, a single read-only ROT GetActiveObject
    attempt on a dedicated STA thread with IMessageFilter (zero CoCreateInstance fallback),
    zero-document verification, GMSManager.Projects inventory, and read-only
    Application.VBE / VBProjects identity inspection (no VBComponents enumeration).
    Worker-thread messages are buffered in pure C# and emitted on the caller PowerShell thread.
#>
[CmdletBinding()]
param(
    [switch]$LoadTypeOnly
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$csSource = @'
using System;
using System.Collections.Generic;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Threading;

namespace MacroVixInteractiveNq03
{
    [ComImport, Guid("00000016-0000-0000-C000-000000000046"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    internal interface IMessageFilter
    {
        [PreserveSig] int HandleInComingCall(int dwCallType, IntPtr hTaskCaller, int dwTickCount, IntPtr lpInterfaceInfo);
        [PreserveSig] int RetryRejectedCall(IntPtr hTaskCallee, int dwTickCount, int dwRejectType);
        [PreserveSig] int MessagePending(IntPtr hTaskCallee, int dwTickCount, int dwPendingType);
    }

    internal sealed class FailFastMessageFilter : IMessageFilter
    {
        public int HandleInComingCall(int dwCallType, IntPtr hTaskCaller, int dwTickCount, IntPtr lpInterfaceInfo) => 0;
        public int RetryRejectedCall(IntPtr hTaskCallee, int dwTickCount, int dwRejectType) => -1; // Fail fast, no retry
        public int MessagePending(IntPtr hTaskCallee, int dwTickCount, int dwPendingType) => 2; // PENDINGMSG_WAITDEFPROCESS
    }

    public sealed class DiagnosticResult
    {
        public int ExitCode { get; set; }
        public string[] Messages { get; set; } = Array.Empty<string>();
        public string UnhandledException { get; set; }
        public bool CleanupExecuted { get; set; }
        public int ReleasedObjects { get; set; }
        public bool FilterRestored { get; set; }
        public ApartmentState WorkerApartmentState { get; set; }
    }

    public static class Probe
    {
        private static readonly Guid Corel23Clsid = new Guid("6A5C0002-73E0-4955-850D-3E7D59090A50");

        [DllImport("ole32.dll")]
        private static extern int CoRegisterMessageFilter(IMessageFilter newFilter, out IMessageFilter oldFilter);

        [DllImport("oleaut32.dll")]
        private static extern int GetActiveObject([In] ref Guid rclsid, IntPtr pvReserved, [MarshalAs(UnmanagedType.IUnknown)] out object ppunk);

        private static object GetProp(object target, string name) =>
            target.GetType().InvokeMember(name, BindingFlags.GetProperty, null, target, null);

        private static object GetItem(object collection, object index) =>
            collection.GetType().InvokeMember("Item", BindingFlags.GetProperty, null, collection, new[] { index });

        public static DiagnosticResult Run()
        {
            return RunStaCore(null);
        }

        /// <summary>
        /// Offline test seam: runs a synthetic C# operation on the dedicated STA
        /// worker thread with identical message buffering, exception capture, and
        /// finally cleanup guarantees, without touching COM or PowerShell Runspaces.
        /// </summary>
        public static DiagnosticResult RunSynthetic(Func<Action<string>, int> syntheticOperation)
        {
            if (syntheticOperation == null) throw new ArgumentNullException(nameof(syntheticOperation));
            return RunStaCore(syntheticOperation);
        }

        private static DiagnosticResult RunStaCore(Func<Action<string>, int> syntheticOperation)
        {
            var result = new DiagnosticResult();
            var messages = new List<string>();

            var thread = new Thread(() =>
            {
                result.WorkerApartmentState = Thread.CurrentThread.GetApartmentState();
                var owned = new List<object>();
                IMessageFilter prevFilter = null;
                bool filterRegistered = false;
                try
                {
                    if (syntheticOperation != null)
                    {
                        result.ExitCode = syntheticOperation(msg => messages.Add(msg));
                        return;
                    }

                    var filter = new FailFastMessageFilter();
                    int fhr = CoRegisterMessageFilter(filter, out prevFilter);
                    filterRegistered = (fhr == 0);
                    messages.Add($"FILTER_REGISTER_HR=0x{fhr:X8} PREV_PRESENT={prevFilter != null}");

                    Guid clsid = Corel23Clsid;
                    int rotHr = GetActiveObject(ref clsid, IntPtr.Zero, out object app);
                    if (rotHr != 0 || app == null)
                    {
                        messages.Add($"ROT_ATTACH_STATUS=FAILED HRESULT=0x{rotHr:X8}");
                        result.ExitCode = 3;
                        return;
                    }
                    owned.Add(app);
                    messages.Add("ROT_ATTACH_STATUS=OK");

                    string version = Convert.ToString(GetProp(app, "Version"));
                    messages.Add($"APP_VERSION={version}");

                    object docs = GetProp(app, "Documents");
                    owned.Add(docs);
                    int docCount = Convert.ToInt32(GetProp(docs, "Count"));
                    messages.Add($"DOCUMENTS_COUNT={docCount}");
                    if (docCount != 0)
                    {
                        messages.Add("STOP_REASON=Documents.Count != 0; aborting without inspecting VBE.");
                        result.ExitCode = 4;
                        return;
                    }

                    object gmsManager = GetProp(app, "GMSManager");
                    owned.Add(gmsManager);
                    object gmsProjects = GetProp(gmsManager, "Projects");
                    owned.Add(gmsProjects);
                    int gmsCount = Convert.ToInt32(GetProp(gmsProjects, "Count"));
                    messages.Add($"GMS_PROJECTS_COUNT={gmsCount}");
                    for (int i = 1; i <= gmsCount; i++)
                    {
                        object gp = GetItem(gmsProjects, i);
                        owned.Add(gp);
                        messages.Add($"GMS_PROJECT[{i}] Name={GetProp(gp, "Name")} FullFileName={GetProp(gp, "FullFileName")} Locked={GetProp(gp, "Locked")} PasswordProtected={GetProp(gp, "PasswordProtected")}");
                    }

                    object vbe = null;
                    try
                    {
                        vbe = GetProp(app, "VBE");
                        owned.Add(vbe);
                        messages.Add("VBE_ACCESS=OK");
                    }
                    catch (TargetInvocationException tie) when (tie.InnerException is COMException cex)
                    {
                        messages.Add($"VBE_ACCESS=FAILED HRESULT=0x{cex.HResult:X8} MESSAGE={cex.Message}");
                        result.ExitCode = 5;
                        return;
                    }
                    catch (COMException cex)
                    {
                        messages.Add($"VBE_ACCESS=FAILED HRESULT=0x{cex.HResult:X8} MESSAGE={cex.Message}");
                        result.ExitCode = 5;
                        return;
                    }

                    object vbProjects = GetProp(vbe, "VBProjects");
                    owned.Add(vbProjects);
                    int vbCount = Convert.ToInt32(GetProp(vbProjects, "Count"));
                    messages.Add($"VB_PROJECTS_COUNT={vbCount}");
                    for (int i = 1; i <= vbCount; i++)
                    {
                        object vp = GetItem(vbProjects, i);
                        owned.Add(vp);
                        string vpName = Convert.ToString(GetProp(vp, "Name"));
                        string vpProt = Convert.ToString(GetProp(vp, "Protection"));
                        string vpFile;
                        try
                        {
                            vpFile = Convert.ToString(GetProp(vp, "FileName"));
                        }
                        catch (Exception ex)
                        {
                            var inner = ex.InnerException ?? ex;
                            vpFile = $"UNAVAILABLE(0x{inner.HResult:X8})";
                        }
                        messages.Add($"VB_PROJECT[{i}] Name={vpName} Protection={vpProt} FileName={vpFile}");
                    }
                }
                catch (Exception ex)
                {
                    result.UnhandledException = ex.ToString();
                    messages.Add($"WORKER_EXCEPTION={ex.GetType().FullName}: {ex.Message}");
                    if (result.ExitCode == 0)
                    {
                        result.ExitCode = 1;
                    }
                }
                finally
                {
                    int released = 0;
                    for (int i = owned.Count - 1; i >= 0; i--)
                    {
                        if (owned[i] != null && Marshal.IsComObject(owned[i]))
                        {
                            Marshal.ReleaseComObject(owned[i]);
                            released++;
                        }
                    }
                    if (filterRegistered)
                    {
                        CoRegisterMessageFilter(prevFilter, out _);
                    }
                    result.ReleasedObjects = released;
                    result.FilterRestored = filterRegistered;
                    result.CleanupExecuted = true;
                    messages.Add($"CLEANUP_RELEASED_OBJECTS={released} FILTER_RESTORED={filterRegistered}");
                }
            });
            thread.SetApartmentState(ApartmentState.STA);
            thread.Start();
            thread.Join();

            result.Messages = messages.ToArray();
            return result;
        }
    }
}
'@

if (-not ('MacroVixInteractiveNq03.Probe' -as [type])) {
    Add-Type -TypeDefinition $csSource -Language CSharp
}

if ($LoadTypeOnly) {
    return
}

$ExpectedVersion = '23.5.0.506'
$ExpectedCorelPath = 'C:\Program Files\Corel\CorelDRAW Graphics Suite 2021\Programs64\CorelDRW.exe'
$ExpectedCorelSha = '0A5EBD1327B1B15536AA0AA0E19758E1F2CDFADA7C670ECCB7A9FC85722C5EF7'
$LabGmsPath = Join-Path $env:APPDATA 'Corel\CorelDRAW Graphics Suite 2021\Draw\GMS\MacroVixPhase00Lab.gms'
$ExpectedLabGmsSha = '4389C8EB35B87A2CABFEC41FD155EBB340F3502CD17032BD219FF81B5A10A14B'
$GlobalGmsPath = 'C:\Program Files\Corel\CorelDRAW Graphics Suite 2021\Draw\GlobalMacros.gms'
$ExpectedGlobalGmsSha = '04BA5056D62B567FAA8FE60DE0672188F836EDFD6E99E20232E1811E6B1D6FDD'

Write-Output '=== NQ-03 Interactive Diagnostic: Preflight ==='
if (-not (Test-Path -LiteralPath $ExpectedCorelPath)) {
    throw "Missing CorelDRW.exe at $ExpectedCorelPath"
}
$ver = (Get-Item -LiteralPath $ExpectedCorelPath).VersionInfo.ProductVersion
$corelSha = (Get-FileHash -LiteralPath $ExpectedCorelPath -Algorithm SHA256).Hash
$labSha = if (Test-Path -LiteralPath $LabGmsPath) { (Get-FileHash -LiteralPath $LabGmsPath -Algorithm SHA256).Hash } else { 'MISSING' }
$globalSha = if (Test-Path -LiteralPath $GlobalGmsPath) { (Get-FileHash -LiteralPath $GlobalGmsPath -Algorithm SHA256).Hash } else { 'MISSING' }

Write-Output "COREL_PATH=$ExpectedCorelPath"
Write-Output "COREL_VERSION=$ver (expected=$ExpectedVersion)"
Write-Output "COREL_SHA256=$corelSha"
Write-Output "LAB_GMS_SHA256=$labSha"
Write-Output "GLOBAL_GMS_SHA256=$globalSha"

if ($ver -ne $ExpectedVersion) { throw "Version mismatch: $ver" }
if ($corelSha -ne $ExpectedCorelSha) { throw "CorelDRW.exe SHA-256 mismatch: $corelSha" }
if ($labSha -ne $ExpectedLabGmsSha) { throw "Lab GMS SHA-256 mismatch: $labSha" }
if ($globalSha -ne $ExpectedGlobalGmsSha) { throw "GlobalMacros.gms SHA-256 mismatch: $globalSha" }

$currentSession = (Get-Process -Id $PID).SessionId
$procs = @(Get-Process -Name 'CorelDRW' -ErrorAction SilentlyContinue)
Write-Output "RUNNING_COREL_COUNT=$($procs.Count) CURRENT_SESSION_ID=$currentSession"
foreach ($p in $procs) {
    Write-Output ("PROC pid={0} session={1} hwnd=0x{2:X} title={3} start={4:o}" -f $p.Id, $p.SessionId, $p.MainWindowHandle.ToInt64(), $p.MainWindowTitle, $p.StartTime)
}
Write-Output 'NOTE=MainWindowHandle != 0 does NOT prove ROT registration.'

if ($procs.Count -ne 1) {
    Write-Output 'STOP_REASON=Expected exactly 1 interactive CorelDRW.exe process; aborting before COM.'
    exit 2
}
if ($procs[0].SessionId -ne $currentSession) {
    Write-Output 'STOP_REASON=CorelDRW.exe is not in the current interactive session; aborting before COM.'
    exit 2
}

Write-Output '=== NQ-03 Interactive Diagnostic: Single ROT Attach ==='
$diagResult = [MacroVixInteractiveNq03.Probe]::Run()

foreach ($msg in $diagResult.Messages) {
    Write-Output $msg
}
if (-not [string]::IsNullOrEmpty($diagResult.UnhandledException)) {
    Write-Output ("UNHANDLED_EXCEPTION={0}" -f $diagResult.UnhandledException)
}

$postLabSha = if (Test-Path -LiteralPath $LabGmsPath) { (Get-FileHash -LiteralPath $LabGmsPath -Algorithm SHA256).Hash } else { 'MISSING' }
$postGlobalSha = if (Test-Path -LiteralPath $GlobalGmsPath) { (Get-FileHash -LiteralPath $GlobalGmsPath -Algorithm SHA256).Hash } else { 'MISSING' }
Write-Output "POST_LAB_GMS_SHA256=$postLabSha (unchanged=$($postLabSha -eq $ExpectedLabGmsSha))"
Write-Output "POST_GLOBAL_GMS_SHA256=$postGlobalSha (unchanged=$($postGlobalSha -eq $ExpectedGlobalGmsSha))"
Write-Output "DIAGNOSTIC_EXIT_CODE=$($diagResult.ExitCode)"
exit $diagResult.ExitCode
