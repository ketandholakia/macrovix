<#
.SYNOPSIS
    Live NQ-03b GMSManager scratch Load/Unload qualification harness (REQUIRES EXPLICIT APPROVAL).
.DESCRIPTION
    Do NOT execute without explicit operator authorization.
    Requires -AuthorizeActivation switch and zero running CorelDRW.exe processes.
    Uses verified VGCoreAuto.tlb signatures:
      IVGGMSProjects.Load(VT_BSTR FileName, VT_BOOL CopyFile=false, VT_BOOL ForAllUsers=false) -> VT_PTR (IVGGMSProject*)
      IVGGMSProject.Unload() -> VT_VOID
    Bounded startup readiness (<= 15s monotonic deadline) applies ONLY to initial
    Application.Version reads; MutationFailFast mode is enforced before Load/Unload.
    Zero Application.VBE access, zero VBA execution, zero user-project modification.
#>
[CmdletBinding()]
param(
    [switch]$AuthorizeActivation,
    [switch]$LoadTypeOnly
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$csSource = @'
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Threading;

namespace MacroVixNq03b
{
    public enum ComFilterMode
    {
        StartupReadiness = 0,
        ReadOnly = 1,
        MutationFailFast = 2
    }

    [ComImport, Guid("00000016-0000-0000-C000-000000000046"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    internal interface IMessageFilter
    {
        [PreserveSig] int HandleInComingCall(int dwCallType, IntPtr hTaskCaller, int dwTickCount, IntPtr lpInterfaceInfo);
        [PreserveSig] int RetryRejectedCall(IntPtr hTaskCallee, int dwTickCount, int dwRejectType);
        [PreserveSig] int MessagePending(IntPtr hTaskCallee, int dwTickCount, int dwPendingType);
    }

    internal sealed class ScopedMessageFilter : IMessageFilter
    {
        private readonly Stopwatch _sw;
        private readonly int _startupDeadlineMs;
        public ComFilterMode Mode { get; set; } = ComFilterMode.StartupReadiness;

        public ScopedMessageFilter(Stopwatch sw, int startupDeadlineMs)
        {
            _sw = sw;
            _startupDeadlineMs = startupDeadlineMs;
        }

        public int HandleInComingCall(int dwCallType, IntPtr hTaskCaller, int dwTickCount, IntPtr lpInterfaceInfo) => 0;

        public int RetryRejectedCall(IntPtr hTaskCallee, int dwTickCount, int dwRejectType)
        {
            if (Mode == ComFilterMode.MutationFailFast)
            {
                return -1; // Never retry mutations
            }
            if (dwRejectType == 2 /* SERVERCALL_RETRYLATER */)
            {
                if (Mode == ComFilterMode.StartupReadiness && (_sw.ElapsedMilliseconds + 150) < _startupDeadlineMs)
                {
                    return 150;
                }
                if (Mode == ComFilterMode.ReadOnly && dwTickCount < 2500)
                {
                    return 150;
                }
            }
            return -1; // Let outer readiness loop handle RPC_E_CALL_REJECTED or fail fast
        }

        public int MessagePending(IntPtr hTaskCallee, int dwTickCount, int dwPendingType) => 2; // PENDINGMSG_WAITDEFPROCESS
    }

    public sealed class QualificationResult
    {
        public int ExitCode { get; set; }
        public string[] Messages { get; set; } = Array.Empty<string>();
        public string UnhandledException { get; set; }
        public bool CleanupExecuted { get; set; }
        public int ReleasedObjects { get; set; }
        public bool FilterRestored { get; set; }
        public ApartmentState WorkerApartmentState { get; set; }
        public bool UncertainMutation { get; set; }
        public int ReadinessAttempts { get; set; }
        public double ReadinessElapsedMs { get; set; }
        public int ActivationAttempts { get; set; }
        public int LoadAttempts { get; set; }
        public int UnloadAttempts { get; set; }
        public ComFilterMode FilterModeBeforeMutation { get; set; }
    }

    public static class Runner
    {
        private static readonly Guid Corel23Clsid = new Guid("6A5C0002-73E0-4955-850D-3E7D59090A50");
        public const int HResultRpcCallRejected = unchecked((int)0x80010001);
        public const int HResultServerCallRetryLater = unchecked((int)0x8001010A);
        public const int HResultServerFault = unchecked((int)0x80010105);
        public const int DefaultStartupDeadlineMs = 15000;

        [StructLayout(LayoutKind.Sequential)]
        private struct MSG
        {
            public IntPtr hwnd;
            public uint message;
            public IntPtr wParam;
            public IntPtr lParam;
            public uint time;
            public int ptX;
            public int ptY;
        }

        [DllImport("ole32.dll")]
        private static extern int CoRegisterMessageFilter(IMessageFilter newFilter, out IMessageFilter oldFilter);

        [DllImport("ole32.dll")]
        private static extern int CoCreateInstance([In] ref Guid rclsid, IntPtr pUnkOuter, uint dwClsContext, [In] ref Guid riid, [MarshalAs(UnmanagedType.IUnknown)] out object ppv);

        [DllImport("user32.dll")]
        private static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint lpdwProcessId);

        [DllImport("user32.dll")]
        private static extern bool PeekMessage(out MSG lpMsg, IntPtr hWnd, uint wMsgFilterMin, uint wMsgFilterMax, uint wRemoveMsg);

        [DllImport("user32.dll")]
        private static extern bool TranslateMessage([In] ref MSG lpMsg);

        [DllImport("user32.dll")]
        private static extern IntPtr DispatchMessage([In] ref MSG lpMsg);

        private static void PumpStaMessages()
        {
            while (PeekMessage(out MSG msg, IntPtr.Zero, 0, 0, 1 /* PM_REMOVE */))
            {
                TranslateMessage(ref msg);
                DispatchMessage(ref msg);
            }
        }

        private static object GetProp(object target, string name) =>
            target.GetType().InvokeMember(name, BindingFlags.GetProperty, null, target, null);

        private static object GetItem(object collection, object index) =>
            collection.GetType().InvokeMember("Item", BindingFlags.GetProperty, null, collection, new[] { index });

        private static object InvokeMethod(object target, string name, params object[] args) =>
            target.GetType().InvokeMember(name, BindingFlags.InvokeMethod, null, target, args);

        private static string Sha256Hex(string path)
        {
            using (var sha = SHA256.Create())
            using (var fs = File.OpenRead(path))
            {
                return BitConverter.ToString(sha.ComputeHash(fs)).Replace("-", "");
            }
        }

        private static bool IsUnderDirectory(string candidatePath, string dirPath)
        {
            if (string.IsNullOrWhiteSpace(dirPath)) return false;
            string fullCand = Path.GetFullPath(candidatePath).TrimEnd(Path.DirectorySeparatorChar, Path.AltDirectorySeparatorChar);
            string fullDir = Path.GetFullPath(dirPath).TrimEnd(Path.DirectorySeparatorChar, Path.AltDirectorySeparatorChar) + Path.DirectorySeparatorChar;
            return fullCand.StartsWith(fullDir, StringComparison.OrdinalIgnoreCase);
        }

        public static string ProbeStartupReadiness(
            Func<string> readVersion,
            Stopwatch sw,
            int deadlineMs,
            int delayBetweenMs,
            List<string> messages,
            out int attempts,
            out int exitCode)
        {
            attempts = 0;
            exitCode = 0;
            while (true)
            {
                attempts++;
                try
                {
                    string ver = readVersion();
                    messages.Add($"READINESS_ATTEMPT={attempts} STATUS=OK ELAPSED_MS={sw.Elapsed.TotalMilliseconds:F2} VERSION={ver}");
                    return ver;
                }
                catch (TargetInvocationException tie) when (tie.InnerException is COMException cex)
                {
                    int hr = cex.HResult;
                    messages.Add($"READINESS_ATTEMPT={attempts} HRESULT=0x{hr:X8} ELAPSED_MS={sw.Elapsed.TotalMilliseconds:F2}");
                    if (hr == HResultServerFault)
                    {
                        messages.Add("READINESS_ABORT=RPC_E_SERVERFAULT (immediate fail-closed, no retry)");
                        exitCode = 8;
                        return null;
                    }
                    if (hr != HResultRpcCallRejected && hr != HResultServerCallRetryLater)
                    {
                        messages.Add($"READINESS_ABORT=UNEXPECTED_HRESULT 0x{hr:X8} (fail-closed, no retry)");
                        exitCode = 9;
                        return null;
                    }
                }
                catch (COMException cex)
                {
                    int hr = cex.HResult;
                    messages.Add($"READINESS_ATTEMPT={attempts} HRESULT=0x{hr:X8} ELAPSED_MS={sw.Elapsed.TotalMilliseconds:F2}");
                    if (hr == HResultServerFault)
                    {
                        messages.Add("READINESS_ABORT=RPC_E_SERVERFAULT (immediate fail-closed, no retry)");
                        exitCode = 8;
                        return null;
                    }
                    if (hr != HResultRpcCallRejected && hr != HResultServerCallRetryLater)
                    {
                        messages.Add($"READINESS_ABORT=UNEXPECTED_HRESULT 0x{hr:X8} (fail-closed, no retry)");
                        exitCode = 9;
                        return null;
                    }
                }

                if (sw.ElapsedMilliseconds >= deadlineMs)
                {
                    messages.Add($"READINESS_ABORT=DEADLINE_EXHAUSTED ({deadlineMs} ms)");
                    exitCode = 7;
                    return null;
                }

                int remaining = deadlineMs - (int)sw.ElapsedMilliseconds;
                int sleepMs = Math.Min(delayBetweenMs, Math.Max(1, remaining));
                Thread.Sleep(sleepMs);
                PumpStaMessages();
            }
        }

        public static QualificationResult Run(string scratchPath, string expectedName, string expectedSha, string recoveryMarkerPath)
        {
            return RunStaCore(scratchPath, expectedName, expectedSha, recoveryMarkerPath, null);
        }

        public static QualificationResult RunSynthetic(Func<ScopedMessageFilterAccessor, Action<string>, QualificationResult, int> syntheticOperation)
        {
            if (syntheticOperation == null) throw new ArgumentNullException(nameof(syntheticOperation));
            return RunStaCore(null, null, null, null, syntheticOperation);
        }

        public sealed class ScopedMessageFilterAccessor
        {
            private readonly ScopedMessageFilter _filter;
            internal ScopedMessageFilterAccessor(ScopedMessageFilter filter) { _filter = filter; }
            public ComFilterMode Mode
            {
                get => _filter.Mode;
                set => _filter.Mode = value;
            }
        }

        private static QualificationResult RunStaCore(
            string scratchPath,
            string expectedName,
            string expectedSha,
            string recoveryMarkerPath,
            Func<ScopedMessageFilterAccessor, Action<string>, QualificationResult, int> syntheticOperation)
        {
            var result = new QualificationResult();
            var messages = new List<string>();
            var thread = new Thread(() =>
            {
                result.WorkerApartmentState = Thread.CurrentThread.GetApartmentState();
                var owned = new List<object>();
                IMessageFilter prevFilter = null;
                bool filterRegistered = false;
                var readinessSw = new Stopwatch();
                var filter = new ScopedMessageFilter(readinessSw, DefaultStartupDeadlineMs);
                try
                {
                    int fhr = CoRegisterMessageFilter(filter, out prevFilter);
                    filterRegistered = (fhr == 0);
                    messages.Add($"FILTER_REGISTER_HR=0x{fhr:X8} PREV_PRESENT={prevFilter != null}");

                    if (syntheticOperation != null)
                    {
                        result.ExitCode = syntheticOperation(new ScopedMessageFilterAccessor(filter), msg => messages.Add(msg), result);
                        return;
                    }

                    Guid clsid = Corel23Clsid;
                    Guid iid = new Guid("00020400-0000-0000-C000-000000000046"); // IDispatch
                    var actSw = Stopwatch.StartNew();
                    result.ActivationAttempts = 1;
                    int hr = CoCreateInstance(ref clsid, IntPtr.Zero, 4 /* CLSCTX_LOCAL_SERVER */, ref iid, out object app);
                    actSw.Stop();
                    messages.Add($"COCREATE_HR=0x{hr:X8} ELAPSED_MS={actSw.Elapsed.TotalMilliseconds:F2} ATTEMPTS=1");
                    if (hr != 0 || app == null) { result.ExitCode = 3; return; }
                    owned.Add(app);

                    // Bounded startup readiness window (max 15,000 ms) for Version property only
                    readinessSw.Start();
                    filter.Mode = ComFilterMode.StartupReadiness;
                    string version = ProbeStartupReadiness(
                        () => Convert.ToString(GetProp(app, "Version")),
                        readinessSw,
                        DefaultStartupDeadlineMs,
                        250,
                        messages,
                        out int rAttempts,
                        out int rExit);
                    readinessSw.Stop();
                    result.ReadinessAttempts = rAttempts;
                    result.ReadinessElapsedMs = readinessSw.Elapsed.TotalMilliseconds;
                    if (version == null)
                    {
                        result.ExitCode = rExit;
                        return;
                    }

                    // Disable startup-specific retry behavior immediately after readiness
                    filter.Mode = ComFilterMode.ReadOnly;

                    long hwndVal = Convert.ToInt64(GetProp(app, "AppWindow") != null ? GetProp(GetProp(app, "AppWindow"), "Handle") : 0);
                    uint ownerPid = 0;
                    if (hwndVal != 0) GetWindowThreadProcessId(new IntPtr(hwndVal), out ownerPid);
                    string startIso = "UNKNOWN";
                    if (ownerPid != 0)
                    {
                        using (var p = Process.GetProcessById((int)ownerPid))
                        {
                            startIso = p.StartTime.ToString("o");
                        }
                    }

                    object docs = GetProp(app, "Documents");
                    owned.Add(docs);
                    int initialDocs = Convert.ToInt32(GetProp(docs, "Count"));
                    messages.Add($"APP_VERSION={version} HWND=0x{hwndVal:X} OWNER_PID={ownerPid} START={startIso} INITIAL_DOCS={initialDocs}");
                    if (initialDocs != 0)
                    {
                        messages.Add("ABORT_REASON=INITIAL_DOCS != 0");
                        result.ExitCode = 4;
                        return;
                    }

                    object gmsManager = GetProp(app, "GMSManager");
                    owned.Add(gmsManager);
                    string appGmsPath = Convert.ToString(GetProp(gmsManager, "GMSPath"));
                    string userGmsPath = Convert.ToString(GetProp(gmsManager, "UserGMSPath"));
                    messages.Add($"GMS_PATH={appGmsPath}");
                    messages.Add($"USER_GMS_PATH={userGmsPath}");

                    if (IsUnderDirectory(scratchPath, appGmsPath) || IsUnderDirectory(scratchPath, userGmsPath))
                    {
                        messages.Add("ABORT_REASON=Scratch path is inside CorelDRAW auto-load GMS directory.");
                        result.ExitCode = 4;
                        return;
                    }

                    object projects = GetProp(gmsManager, "Projects");
                    owned.Add(projects);
                    int initialCount = Convert.ToInt32(GetProp(projects, "Count"));
                    messages.Add($"INITIAL_GMS_COUNT={initialCount}");

                    for (int i = 1; i <= initialCount; i++)
                    {
                        object existing = GetItem(projects, i);
                        owned.Add(existing);
                        string ename = Convert.ToString(GetProp(existing, "Name"));
                        string epath = Convert.ToString(GetProp(existing, "FullFileName"));
                        messages.Add($"INITIAL_GMS[{i}] Name={ename} FullFileName={epath}");
                        if (string.Equals(ename, expectedName, StringComparison.OrdinalIgnoreCase) ||
                            (!string.IsNullOrWhiteSpace(epath) && string.Equals(Path.GetFullPath(epath), Path.GetFullPath(scratchPath), StringComparison.OrdinalIgnoreCase)))
                        {
                            messages.Add($"COLLISION_ABORT Name={ename} FullFileName={epath}");
                            result.ExitCode = 4;
                            return;
                        }
                    }

                    // Enforce fail-fast mutation policy BEFORE Load or Unload
                    filter.Mode = ComFilterMode.MutationFailFast;
                    result.FilterModeBeforeMutation = filter.Mode;
                    messages.Add($"MUTATION_FILTER_MODE={filter.Mode}");

                    File.WriteAllText(recoveryMarkerPath, $"{{\"stage\":\"before_load\",\"scratchPath\":\"{scratchPath.Replace("\\", "\\\\")}\",\"expectedSha\":\"{expectedSha}\",\"initialGmsCount\":{initialCount}}}");
                    messages.Add($"RECOVERY_MARKER_WRITTEN={recoveryMarkerPath}");

                    // IVGGMSProjects.Load(FileName, CopyFile=false, ForAllUsers=false)
                    result.UncertainMutation = true;
                    result.LoadAttempts = 1;
                    object loaded = InvokeMethod(projects, "Load", scratchPath, false, false);
                    if (loaded == null)
                    {
                        messages.Add("LOAD_FAILED=Returned null project");
                        result.ExitCode = 5;
                        return;
                    }
                    owned.Add(loaded);
                    int postLoadCount = Convert.ToInt32(GetProp(projects, "Count"));
                    string loadedName = Convert.ToString(GetProp(loaded, "Name"));
                    string loadedPath = Convert.ToString(GetProp(loaded, "FullFileName"));
                    bool isLocked = Convert.ToBoolean(GetProp(loaded, "Locked"));
                    bool isProtected = Convert.ToBoolean(GetProp(loaded, "PasswordProtected"));
                    string loadedSha = File.Exists(loadedPath) ? Sha256Hex(loadedPath) : "MISSING";
                    messages.Add($"POST_LOAD_GMS_COUNT={postLoadCount}");
                    messages.Add($"LOADED_PROJECT Name={loadedName} FullFileName={loadedPath} Locked={isLocked} PasswordProtected={isProtected} SHA256={loadedSha}");

                    if (isLocked || isProtected ||
                        !string.Equals(loadedName, expectedName, StringComparison.OrdinalIgnoreCase) ||
                        string.IsNullOrWhiteSpace(loadedPath) ||
                        !string.Equals(Path.GetFullPath(loadedPath), Path.GetFullPath(scratchPath), StringComparison.OrdinalIgnoreCase) ||
                        !string.Equals(loadedSha, expectedSha, StringComparison.OrdinalIgnoreCase) ||
                        postLoadCount != initialCount + 1)
                    {
                        messages.Add("IDENTITY_OR_PROTECTION_MISMATCH=Preserving state without ambiguous unload.");
                        result.ExitCode = 5;
                        return;
                    }

                    File.WriteAllText(recoveryMarkerPath, $"{{\"stage\":\"loaded_verified\",\"scratchPath\":\"{scratchPath.Replace("\\", "\\\\")}\",\"loadedName\":\"{loadedName}\"}}");
                    result.UnloadAttempts = 1;
                    InvokeMethod(loaded, "Unload");
                    int finalCount = Convert.ToInt32(GetProp(projects, "Count"));
                    int finalDocs = Convert.ToInt32(GetProp(docs, "Count"));
                    messages.Add($"UNLOAD_CALLED=True FINAL_GMS_COUNT={finalCount} FINAL_DOCS={finalDocs}");

                    if (finalCount == initialCount && finalDocs == 0)
                    {
                        result.UncertainMutation = false;
                        result.ExitCode = 0;
                    }
                    else
                    {
                        messages.Add("INVENTORY_MISMATCH_AFTER_UNLOAD=True");
                        result.ExitCode = 6;
                    }
                }
                catch (Exception ex)
                {
                    result.UnhandledException = ex.ToString();
                    messages.Add($"WORKER_EXCEPTION={ex.GetType().FullName}: {ex.Message}");
                    if (result.ExitCode == 0) result.ExitCode = 1;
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
                    if (filterRegistered) CoRegisterMessageFilter(prevFilter, out _);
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

if (-not ('MacroVixNq03b.Runner' -as [type])) {
    Add-Type -TypeDefinition $csSource -Language CSharp
}

if ($LoadTypeOnly) {
    return
}

if (-not $AuthorizeActivation) {
    Write-Output 'STOP_REASON=Live CoCreateInstance activation requires explicit operator approval (-AuthorizeActivation).'
    exit 2
}

$ExpectedVersion = '23.5.0.506'
$ExpectedCorelPath = 'C:\Program Files\Corel\CorelDRAW Graphics Suite 2021\Programs64\CorelDRW.exe'
$ExpectedCorelSha = '0A5EBD1327B1B15536AA0AA0E19758E1F2CDFADA7C670ECCB7A9FC85722C5EF7'
$ExpectedTlbPath = 'C:\Program Files\Corel\CorelDRAW Graphics Suite 2021\Programs64\TypeLibs\VGCoreAuto.tlb'
$ExpectedTlbSha = 'B88F272EF6A831537FD6ABC52017E47A5F08D1CB33E9F3F9DCD26C32CDEB9DE1'
$LabGmsPath = Join-Path $env:APPDATA 'Corel\CorelDRAW Graphics Suite 2021\Draw\GMS\MacroVixPhase00Lab.gms'
$ExpectedLabGmsSha = '4389C8EB35B87A2CABFEC41FD155EBB340F3502CD17032BD219FF81B5A10A14B'
$GlobalGmsPath = 'C:\Program Files\Corel\CorelDRAW Graphics Suite 2021\Draw\GlobalMacros.gms'
$ExpectedGlobalGmsSha = '04BA5056D62B567FAA8FE60DE0672188F836EDFD6E99E20232E1811E6B1D6FDD'
$Phase0BasPath = Join-Path $PSScriptRoot '..\..\tests\compatibility\fixtures\MacroVixPhase00.bas'
$ExpectedPhase0BasSha = '8F45688ABEF101FFEFA0EEA07BFBE79FE839A2D71A021E53F9D4476550B0A524'
$ExportedBasPath = Join-Path $PSScriptRoot '..\..\MacroVixPhase00.exported.bas'
$ExpectedExportedBasSha = 'B651CA14CBC8CD0D31A30015A6A290932308AA9F8FF378A7897E8894AD8A3CF6'

$procs = @(Get-Process -Name 'CorelDRW' -ErrorAction SilentlyContinue)
Write-Output "PRE_COREL_COUNT=$($procs.Count)"
if ($procs.Count -ne 0) {
    throw "Expected 0 running CorelDRW.exe processes before activation, found $($procs.Count)."
}

$corelVer = (Get-Item -LiteralPath $ExpectedCorelPath).VersionInfo.ProductVersion
$corelSha = (Get-FileHash -LiteralPath $ExpectedCorelPath -Algorithm SHA256).Hash
$tlbSha = (Get-FileHash -LiteralPath $ExpectedTlbPath -Algorithm SHA256).Hash
$labSha = (Get-FileHash -LiteralPath $LabGmsPath -Algorithm SHA256).Hash
$globalSha = (Get-FileHash -LiteralPath $GlobalGmsPath -Algorithm SHA256).Hash
$phase0BasSha = (Get-FileHash -LiteralPath $Phase0BasPath -Algorithm SHA256).Hash
$exportedBasSha = (Get-FileHash -LiteralPath $ExportedBasPath -Algorithm SHA256).Hash

Write-Output "COREL_VER=$corelVer COREL_SHA256=$corelSha"
Write-Output "TLB_SHA256=$tlbSha"
Write-Output "PRE_LAB_GMS_SHA256=$labSha"
Write-Output "PRE_GLOBAL_GMS_SHA256=$globalSha"
Write-Output "PHASE0_BAS_SHA256=$phase0BasSha EXPORTED_BAS_SHA256=$exportedBasSha"

if ($corelVer -ne $ExpectedVersion) { throw 'Version mismatch' }
if ($corelSha -ne $ExpectedCorelSha) { throw 'CorelDRW.exe SHA mismatch' }
if ($tlbSha -ne $ExpectedTlbSha) { throw 'VGCoreAuto.tlb SHA mismatch' }
if ($labSha -ne $ExpectedLabGmsSha) { throw 'Lab GMS SHA mismatch' }
if ($globalSha -ne $ExpectedGlobalGmsSha) { throw 'GlobalMacros.gms SHA mismatch' }
if ($phase0BasSha -ne $ExpectedPhase0BasSha) { throw 'Phase 0 source fixture SHA mismatch' }
if ($exportedBasSha -ne $ExpectedExportedBasSha) { throw 'Exported Phase 0 source SHA mismatch' }

$phase0Norm = (Get-Content -LiteralPath $Phase0BasPath -Raw) -replace "`r`n", "`n"
$exportedNorm = (Get-Content -LiteralPath $ExportedBasPath -Raw) -replace "`r`n", "`n"
if ($phase0Norm -ne $exportedNorm) { throw 'Normalized BAS source mismatch' }

foreach ($hook in @('AutoExec', 'AutoOpen', 'Document_', 'Application_', 'GlobalMacroStorage', 'Class_Initialize', 'UserForm_')) {
    if ($exportedNorm -match [regex]::Escape($hook)) {
        throw "Startup/event hook '$hook' found in Phase 0 source."
    }
}
Write-Output 'STARTUP_CODE_SAFETY=VERIFIED_NO_AUTO_OR_EVENT_HOOKS NORMALIZED_SOURCE_MATCH=True'

$scratchDir = Join-Path $env:TEMP ("macrovix-nq03b-" + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $scratchDir -Force | Out-Null
$scratchGms = Join-Path $scratchDir 'MacroVixPhase00Lab.gms'
$recoveryMarker = Join-Path $scratchDir 'nq03b-recovery-marker.json'
Copy-Item -LiteralPath $LabGmsPath -Destination $scratchGms -Force
$scratchSha = (Get-FileHash -LiteralPath $scratchGms -Algorithm SHA256).Hash
if ($scratchSha -ne $ExpectedLabGmsSha) { throw "Scratch copy SHA mismatch: $scratchSha" }
Write-Output "SCRATCH_COPY_CREATED path=$scratchGms sha256=$scratchSha"

$res = [MacroVixNq03b.Runner]::Run($scratchGms, 'MacroVixPhase00Lab', $ExpectedLabGmsSha, $recoveryMarker)
$res.Messages | ForEach-Object { Write-Output $_ }
if ($res.UnhandledException) { Write-Output "UNHANDLED_EXCEPTION=$($res.UnhandledException)" }

$postLabSha = (Get-FileHash -LiteralPath $LabGmsPath -Algorithm SHA256).Hash
$postGlobalSha = (Get-FileHash -LiteralPath $GlobalGmsPath -Algorithm SHA256).Hash
$labUnchanged = ($postLabSha -eq $ExpectedLabGmsSha)
$globalUnchanged = ($postGlobalSha -eq $ExpectedGlobalGmsSha)
Write-Output "POST_LAB_GMS_SHA256=$postLabSha unchanged=$labUnchanged"
Write-Output "POST_GLOBAL_GMS_SHA256=$postGlobalSha unchanged=$globalUnchanged"

if ($res.ExitCode -eq 0 -and (-not $res.UncertainMutation) -and $labUnchanged -and $globalUnchanged) {
    Remove-Item -LiteralPath $scratchDir -Recurse -Force -ErrorAction SilentlyContinue
    Write-Output 'SCRATCH_CLEANUP_DELETED=True'
} else {
    Write-Output "SCRATCH_CLEANUP_DELETED=False PRESERVED_DIR=$scratchDir"
}

$postProcs = @(Get-Process -Name 'CorelDRW' -ErrorAction SilentlyContinue)
Write-Output "POST_COREL_COUNT=$($postProcs.Count)"
foreach ($p in $postProcs) {
    Write-Output ("POST_PROC pid={0} hwnd={1} start={2:o}" -f $p.Id, $p.MainWindowHandle, $p.StartTime)
}
Write-Output "QUALIFICATION_EXIT_CODE=$($res.ExitCode)"
exit $res.ExitCode
