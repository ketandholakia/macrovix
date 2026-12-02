<#
.SYNOPSIS
    Live NQ-03b GMSManager scratch Load/Unload qualification harness (REQUIRES EXPLICIT APPROVAL).
.DESCRIPTION
    Do NOT execute without explicit operator authorization.
    Requires -AuthorizeActivation switch and zero running CorelDRW.exe processes.
    Uses verified VGCoreAuto.tlb signatures:
      IVGGMSProjects.Load(VT_BSTR FileName, VT_BOOL CopyFile=false, VT_BOOL ForAllUsers=false) -> VT_PTR (IVGGMSProject*)
      IVGGMSProject.Unload() -> VT_VOID
    Zero Application.VBE access, zero VBA execution, zero user-project modification.
#>
[CmdletBinding()]
param(
    [switch]$AuthorizeActivation
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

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

$procs = @(Get-Process -Name 'CorelDRW' -ErrorAction SilentlyContinue)
if ($procs.Count -ne 0) {
    throw "Expected 0 running CorelDRW.exe processes before activation, found $($procs.Count)."
}

if ((Get-Item -LiteralPath $ExpectedCorelPath).VersionInfo.ProductVersion -ne $ExpectedVersion) { throw 'Version mismatch' }
if ((Get-FileHash -LiteralPath $ExpectedCorelPath -Algorithm SHA256).Hash -ne $ExpectedCorelSha) { throw 'CorelDRW.exe SHA mismatch' }
if ((Get-FileHash -LiteralPath $ExpectedTlbPath -Algorithm SHA256).Hash -ne $ExpectedTlbSha) { throw 'VGCoreAuto.tlb SHA mismatch' }
if ((Get-FileHash -LiteralPath $LabGmsPath -Algorithm SHA256).Hash -ne $ExpectedLabGmsSha) { throw 'Lab GMS SHA mismatch' }
if ((Get-FileHash -LiteralPath $GlobalGmsPath -Algorithm SHA256).Hash -ne $ExpectedGlobalGmsSha) { throw 'GlobalMacros.gms SHA mismatch' }

$scratchDir = Join-Path $env:TEMP ("macrovix-nq03b-" + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $scratchDir -Force | Out-Null
$scratchGms = Join-Path $scratchDir 'MacroVixPhase00Lab.gms'
Copy-Item -LiteralPath $LabGmsPath -Destination $scratchGms -Force
$scratchSha = (Get-FileHash -LiteralPath $scratchGms -Algorithm SHA256).Hash
if ($scratchSha -ne $ExpectedLabGmsSha) { throw "Scratch copy SHA mismatch: $scratchSha" }

$csSource = @'
using System;
using System.Collections.Generic;
using System.IO;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Threading;

namespace MacroVixNq03b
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
        public int RetryRejectedCall(IntPtr hTaskCallee, int dwTickCount, int dwRejectType) => -1;
        public int MessagePending(IntPtr hTaskCallee, int dwTickCount, int dwPendingType) => 2;
    }

    public sealed class QualificationResult
    {
        public int ExitCode { get; set; }
        public string[] Messages { get; set; } = Array.Empty<string>();
        public string UnhandledException { get; set; }
    }

    public static class Runner
    {
        private static readonly Guid Corel23Clsid = new Guid("6A5C0002-73E0-4955-850D-3E7D59090A50");

        [DllImport("ole32.dll")]
        private static extern int CoRegisterMessageFilter(IMessageFilter newFilter, out IMessageFilter oldFilter);

        [DllImport("ole32.dll")]
        private static extern int CoCreateInstance([In] ref Guid rclsid, IntPtr pUnkOuter, uint dwClsContext, [In] ref Guid riid, [MarshalAs(UnmanagedType.IUnknown)] out object ppv);

        private static object GetProp(object target, string name) =>
            target.GetType().InvokeMember(name, BindingFlags.GetProperty, null, target, null);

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

        public static QualificationResult Run(string scratchPath, string expectedName, string expectedSha)
        {
            var result = new QualificationResult();
            var messages = new List<string>();
            var thread = new Thread(() =>
            {
                var owned = new List<object>();
                IMessageFilter prevFilter = null;
                bool filterRegistered = false;
                try
                {
                    int fhr = CoRegisterMessageFilter(new FailFastMessageFilter(), out prevFilter);
                    filterRegistered = (fhr == 0);
                    messages.Add($"FILTER_REGISTER_HR=0x{fhr:X8}");

                    Guid clsid = Corel23Clsid;
                    Guid iid = new Guid("00020400-0000-0000-C000-000000000046"); // IDispatch
                    int hr = CoCreateInstance(ref clsid, IntPtr.Zero, 4 /* CLSCTX_LOCAL_SERVER */, ref iid, out object app);
                    messages.Add($"COCREATE_HR=0x{hr:X8}");
                    if (hr != 0 || app == null) { result.ExitCode = 3; return; }
                    owned.Add(app);

                    messages.Add($"APP_VERSION={GetProp(app, "Version")}");
                    object docs = GetProp(app, "Documents");
                    owned.Add(docs);
                    messages.Add($"INITIAL_DOCS={GetProp(docs, "Count")}");

                    object gmsManager = GetProp(app, "GMSManager");
                    owned.Add(gmsManager);
                    object projects = GetProp(gmsManager, "Projects");
                    owned.Add(projects);
                    int initialCount = Convert.ToInt32(GetProp(projects, "Count"));
                    messages.Add($"INITIAL_GMS_COUNT={initialCount}");

                    for (int i = 1; i <= initialCount; i++)
                    {
                        object existing = projects.GetType().InvokeMember("Item", BindingFlags.GetProperty, null, projects, new object[] { i });
                        owned.Add(existing);
                        string ename = Convert.ToString(GetProp(existing, "Name"));
                        string epath = Convert.ToString(GetProp(existing, "FullFileName"));
                        if (string.Equals(ename, expectedName, StringComparison.OrdinalIgnoreCase) ||
                            string.Equals(Path.GetFullPath(epath), Path.GetFullPath(scratchPath), StringComparison.OrdinalIgnoreCase))
                        {
                            messages.Add($"COLLISION_ABORT Name={ename} FullFileName={epath}");
                            result.ExitCode = 4;
                            return;
                        }
                    }

                    // IVGGMSProjects.Load(FileName, CopyFile=false, ForAllUsers=false)
                    object loaded = InvokeMethod(projects, "Load", scratchPath, false, false);
                    owned.Add(loaded);
                    string loadedName = Convert.ToString(GetProp(loaded, "Name"));
                    string loadedPath = Convert.ToString(GetProp(loaded, "FullFileName"));
                    bool isLocked = Convert.ToBoolean(GetProp(loaded, "Locked"));
                    bool isProtected = Convert.ToBoolean(GetProp(loaded, "PasswordProtected"));
                    string loadedSha = File.Exists(loadedPath) ? Sha256Hex(loadedPath) : "MISSING";
                    messages.Add($"LOADED_PROJECT Name={loadedName} FullFileName={loadedPath} Locked={isLocked} PasswordProtected={isProtected} SHA256={loadedSha}");

                    if (isLocked || isProtected ||
                        !string.Equals(loadedName, expectedName, StringComparison.OrdinalIgnoreCase) ||
                        !string.Equals(Path.GetFullPath(loadedPath), Path.GetFullPath(scratchPath), StringComparison.OrdinalIgnoreCase) ||
                        !string.Equals(loadedSha, expectedSha, StringComparison.OrdinalIgnoreCase))
                    {
                        InvokeMethod(loaded, "Unload");
                        messages.Add("IDENTITY_OR_PROTECTION_ABORT_UNLOADED=True");
                        result.ExitCode = 5;
                        return;
                    }

                    InvokeMethod(loaded, "Unload");
                    int finalCount = Convert.ToInt32(GetProp(projects, "Count"));
                    messages.Add($"FINAL_GMS_COUNT={finalCount}");
                    result.ExitCode = (finalCount == initialCount) ? 0 : 6;
                }
                catch (Exception ex)
                {
                    result.UnhandledException = ex.ToString();
                    messages.Add($"EXCEPTION={ex.Message}");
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

Add-Type -TypeDefinition $csSource -Language CSharp
$res = [MacroVixNq03b.Runner]::Run($scratchGms, 'MacroVixPhase00Lab', $ExpectedLabGmsSha)
$res.Messages | ForEach-Object { Write-Output $_ }
if ($res.UnhandledException) { Write-Output $res.UnhandledException }

Remove-Item -LiteralPath $scratchDir -Recurse -Force -ErrorAction SilentlyContinue
Write-Output ("POST_LAB_GMS_UNCHANGED=" + ((Get-FileHash -LiteralPath $LabGmsPath -Algorithm SHA256).Hash -eq $ExpectedLabGmsSha))
Write-Output ("POST_GLOBAL_GMS_UNCHANGED=" + ((Get-FileHash -LiteralPath $GlobalGmsPath -Algorithm SHA256).Hash -eq $ExpectedGlobalGmsSha))
exit $res.ExitCode
