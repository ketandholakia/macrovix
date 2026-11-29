using System.ComponentModel;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Runtime.InteropServices.ComTypes;
using System.Security.Principal;
using System.Text.Json;
using Microsoft.Win32.SafeHandles;

namespace MacroVix.Bridge;

/// <summary>
/// Qualified read-only native attach for the authorized Phase 1 handshake. Automation
/// reads go through <see cref="ComDispatch"/> (explicit IDispatch, precise HRESULTs) so
/// the host builds standalone without a Corel interop reference; the registered type
/// library is required only at run time on the qualified build. Everything here is
/// read-only: activation, identity verification, application metadata and the
/// open-document count. No artwork, VBA, GMS or multipage access. Evidence is persisted
/// incrementally at every stage so a sudden process termination still leaves the stage,
/// ownership counters and HRESULTs behind.
/// </summary>
internal static partial class NativeReadOnly
{
    private const uint ClsctxLocalServer = 4;
    private static readonly Guid IUnknownId = new("00000000-0000-0000-C000-000000000046");
    internal const string QualifiedBuild = "23.5.0.506";
    internal const string QualifiedInstallationId = "CorelDRAW.Application.23";

    /// <summary>The one activation authorization consumed per host process.</summary>
    internal sealed class Attempt
    {
        internal bool Used;
    }

    internal sealed record AttachOutcome(
        object Application,
        object Window,
        object Documents,
        int WindowHandle,
        uint WindowOwnerPid,
        string Version,
        string Name,
        int DocumentCount);

    /// <summary>Attach once, read-only. The caller owns the returned references.</summary>
    internal static AttachOutcome Attach(string installationId, Attempt attempt, SessionEvidence evidence)
    {
        if (installationId != QualifiedInstallationId)
            return Fail(evidence, "resolve-registration", -32003, "The requested installation is not the qualified lab candidate.");
        if (attempt.Used)
            return Fail(evidence, "resolve-registration", -32004, "Disconnect the native session first.");
        attempt.Used = true;
        evidence.Stage("resolve-registration");

        (Guid clsid, string executable, string build) registration = ResolveRegistration(installationId);
        if (registration.build != QualifiedBuild)
            return Fail(evidence, "resolve-registration", -32003, "The requested installation is not the qualified build.");
        evidence.InstallationId = installationId;
        evidence.Executable = registration.executable;
        evidence.Build = registration.build;
        evidence.Stage("resolve-registration-complete");

        // Census before activation: exactly one live CorelDRAW process is required, so a
        // second or hidden instance can never be activated by accident.
        List<ProcessKey> before = ProcessKeys();
        if (before.Count == 0)
            return Fail(evidence, "verify-target", -32008, "No running CorelDRAW process matches the verified registration.");
        if (before.Count != 1)
            return Fail(evidence, "verify-target", -32008, "Activation requires exactly one running CorelDRAW process.");
        evidence.CorelBefore = before;
        evidence.Stage("census-before");
        SelectedProcess selected = SelectedProcess.Open(registration.executable);
        evidence.RecordTarget(selected);
        evidence.Stage("verify-target-complete");

        var journal = new ComJournal();
        var filter = new StaComMessageFilter(journal);
        using var filterRegistration = ComFilterRegistration.Install(filter);
        evidence.FilterInstalled = true;
        evidence.PreviousFilterPresent = filterRegistration.PreviousFilterPresent;
        evidence.Stage("install-filter");

        long activationStart = Stopwatch.GetTimestamp();
        int hr = CoCreateInstance(registration.clsid, 0, ClsctxLocalServer, IUnknownId, out nint unknown);
        evidence.ActivationHResult = $"0x{hr:X8}";
        evidence.ActivationElapsedMs = Stopwatch.GetElapsedTime(activationStart).TotalMilliseconds;
        evidence.Stage("activate");
        if (hr != 0)
        {
            if (unknown != 0) Marshal.Release(unknown);
            return Fail(evidence, "activate", -32008, "Local-server activation did not return S_OK.");
        }
        object? application = null;
        try
        {
            application = Marshal.GetObjectForIUnknown(unknown) ?? throw new BridgeFailure(-32008, "Activation returned no object.");
            var ownedApplication = new OwnedReference(application, evidence, "application");
            evidence.Stage("wrap-dispatch");
            ComDispatch applicationDispatch = ComDispatch.From(application);
            evidence.Stage("wrap-dispatch-complete");
            try
            {
                // Read-only application metadata and the open-document count only, each
                // with an explicit stage record so a sudden termination still leaves the
                // exact stage, HRESULT and ownership counters behind. The window and
                // document references become the persistent session references exactly
                // when all reads and checks have succeeded.
                ComDispatch windowDispatch = applicationDispatch.InvokeObject("AppWindow");
                var ownedWindow = new OwnedReference(windowDispatch.OwningObject, evidence, "application-window");
                evidence.Stage("read-appwindow");
                try
                {
                    int hwnd = journal.Scope("AppWindow.Handle", () => windowDispatch.InvokeInt("Handle"));
                    uint owner = VerifyWindow(hwnd, selected);
                    evidence.WindowHandle = hwnd;
                    evidence.WindowOwnerPid = owner;
                    evidence.Stage("read-window-handle");
                    string version = journal.Scope("Application.Version", () => applicationDispatch.InvokeString("Version"));
                    if (NativeVersion.Normalize(version) != QualifiedBuild)
                        return Fail(evidence, "read-version", -32003, "The connected application build differs from the qualified build.");
                    evidence.Version = version.Trim();
                    evidence.Stage("read-version");
                    string name = journal.Scope("Application.Name", () => applicationDispatch.InvokeString("Name"));
                    evidence.Name = name.Trim();
                    evidence.Stage("read-name");
                    ComDispatch documentsDispatch = applicationDispatch.InvokeObject("Documents");
                    var ownedDocuments = new OwnedReference(documentsDispatch.OwningObject, evidence, "documents");
                    evidence.Stage("read-documents");
                    try
                    {
                        int count = journal.Scope("Documents.Count", () => documentsDispatch.InvokeInt("Count"));
                        evidence.DocumentCount = count;
                        if (count != 0)
                            return Fail(evidence, "read-document-count", -32009, "Open drawings exist; the read-only handshake is refused.");
                        evidence.ZeroOpenDrawings = true;
                        evidence.Stage("read-document-count");
                        // Census after activation: no new or replaced CorelDRAW process.
                        evidence.RecordCensus(before, ProcessKeys());
                        evidence.Stage("post-census");
                        // The session keeps these references alive until the authorized
                        // disconnect; the finally blocks below skip persistent scopes.
                        ownedDocuments.MarkPersistent();
                        ownedWindow.MarkPersistent();
                        ownedApplication.MarkPersistent();
                        evidence.Outcome = "ATTACHED";
                        evidence.Stage("attached");
                        return new AttachOutcome(application, ownedWindow.Value, ownedDocuments.Value, hwnd, owner, version.Trim(), name.Trim(), count);
                    }
                    finally
                    {
                        ownedDocuments.DisposeIfOwned();
                    }
                }
                finally
                {
                    ownedWindow.DisposeIfOwned();
                }
            }
            finally
            {
                ownedApplication.DisposeIfOwned();
            }
        }
        catch (BridgeFailure failure)
        {
            Fail(evidence, evidence.Stage_, failure.Code, failure.Message);
            throw;
        }
        catch (Exception error)
        {
            Fail(evidence, evidence.Stage_, -32008, $"The read-only attach stopped safely: {error.GetType().Name}");
            throw new BridgeFailure(-32008, $"The read-only attach stopped safely: {error.GetType().Name}");
        }
        finally
        {
            Marshal.Release(unknown);
            try
            {
                filterRegistration.Dispose();
                evidence.FilterRestored = true;
            }
            catch (Exception error)
            {
                evidence.FilterRestoreError = $"0x{error.HResult:X8}";
            }
            evidence.RecordJournal(journal);
        }
    }

    /// <summary>Record the failure stage and convert it into the correlated error.</summary>
    private static AttachOutcome Fail(SessionEvidence evidence, string stage, int code, string message)
    {
        evidence.Fail(stage, code, message);
        throw new BridgeFailure(code, message);
    }

    /// <summary>Release the session references and record the cleanup evidence.</summary>
    internal static void Detach(AttachOutcome outcome, SessionEvidence evidence)
    {
        SafeRelease(outcome.Documents, evidence);
        SafeRelease(outcome.Window, evidence);
        SafeRelease(outcome.Application, evidence);
        evidence.RecordCensus(
            evidence.CorelBefore.Count > 0 ? evidence.CorelBefore : [],
            evidence.CorelAfter.Count > 0 ? evidence.CorelAfter : ProcessKeys(),
            throwOnChange: false);
        evidence.Outcome = evidence.AllOwnedScopesReleased && evidence.FilterRestored
            ? "DISCONNECTED"
            : "CLEANUP_INCOMPLETE";
    }

    internal static void SafeRelease(object instance, SessionEvidence evidence)
    {
        evidence.ReferenceReleased++;
        try
        {
            Marshal.FinalReleaseComObject(instance);
        }
        catch (Exception error)
        {
            evidence.CleanupErrors.Add($"{error.GetType().Name}: 0x{error.HResult:X8}");
        }
    }

    internal static uint VerifyWindow(int hwnd, SelectedProcess selected)
    {
        uint thread = GetWindowThreadProcessId(hwnd, out uint ownerPid);
        if (hwnd == 0 || thread == 0 || ownerPid != selected.Id || selected.HasExited)
            throw new BridgeFailure(-32008, "The application window does not identify the verified live process.");
        return ownerPid;
    }

    private static (Guid Clsid, string Executable, string Build) ResolveRegistration(string installationId)
    {
        try
        {
            using var classes = Microsoft.Win32.RegistryKey.OpenBaseKey(
                Microsoft.Win32.RegistryHive.ClassesRoot, Microsoft.Win32.RegistryView.Registry64);
            using var registration = classes.OpenSubKey($@"{installationId}\CLSID");
            if (!Guid.TryParse(registration?.GetValue(null) as string, out Guid clsid))
                throw new BridgeFailure(-32003, "The requested installation id has no valid CLSID registration.");
            using var server = classes.OpenSubKey($@"CLSID\{clsid:B}\LocalServer32");
            if (server?.GetValue(null) is not string command)
                throw new BridgeFailure(-32003, "The requested installation has no LocalServer32 registration.");
            string trimmed = command.TrimStart();
            if (trimmed.StartsWith('"') && trimmed.IndexOf('"', 1) is int end && end > 1)
            {
                string executable = trimmed[1..end];
                if (File.Exists(executable))
                {
                    var info = FileVersionInfo.GetVersionInfo(executable);
                    string build = new Version(info.ProductMajorPart, info.ProductMinorPart, info.ProductBuildPart, info.ProductPrivatePart).ToString(4);
                    return (clsid, executable, build);
                }
            }
            throw new BridgeFailure(-32003, "The requested installation has no usable registered executable.");
        }
        catch (BridgeFailure) { throw; }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException or System.Security.SecurityException)
        {
            throw new BridgeFailure(-32003, "The installation registration could not be read.");
        }
    }

    internal static List<ProcessKey> ProcessKeys()
    {
        var keys = new List<ProcessKey>();
        foreach (Process process in Process.GetProcessesByName("CorelDRW"))
        {
            try { keys.Add(new(process.Id, process.StartTime.ToUniversalTime())); }
            catch (Exception) { /* An exiting candidate is excluded from the census. */ }
            finally { process.Dispose(); }
        }
        return keys;
    }

    [LibraryImport("ole32.dll")]
    private static partial int CoCreateInstance(in Guid clsid, nint outer, uint context, in Guid iid, out nint instance);

    [LibraryImport("user32.dll")]
    private static partial uint GetWindowThreadProcessId(nint window, out uint processId);
}

/// <summary>A failure the transport turns into a correlated RPC error result.</summary>
internal sealed class BridgeFailure(int code, string message) : Exception(message)
{
    internal int Code { get; } = code;
}

/// <summary>Explicitly owned COM reference with a counted, same-thread release.</summary>
internal sealed class OwnedReference : IDisposable
{
    private readonly object value;
    private readonly SessionEvidence evidence;
    private readonly string scope;
    private bool disposed;
    private bool persistent;

    internal OwnedReference(object value, SessionEvidence evidence, string scope)
    {
        this.value = value;
        this.evidence = evidence;
        this.scope = scope;
        evidence.ReferenceAcquired++;
    }

    internal bool Persistent => persistent;
    internal object Value => value;

    /// <summary>Keep the reference alive across RPC calls (session-scoped attach).</summary>
    internal void MarkPersistent() => persistent = true;

    internal void DisposeIfOwned()
    {
        if (disposed || persistent)
            return;
        disposed = true;
        evidence.ReferenceReleased++;
        try
        {
            Marshal.FinalReleaseComObject(value);
        }
        catch (Exception error)
        {
            evidence.CleanupErrors.Add($"{scope}: {error.GetType().Name}: 0x{error.HResult:X8}");
        }
    }

    public void Dispose() => DisposeIfOwned();
}

/// <summary>Normalized four-component CorelDRAW build.</summary>
internal static class NativeVersion
{
    internal static string? Normalize(string? raw)
    {
        const string prefix = "Version ";
        if (raw is null) return null;
        string value = raw.Trim();
        if (value.StartsWith(prefix, StringComparison.OrdinalIgnoreCase))
            value = value[prefix.Length..];
        string[] components = value.Split('.');
        if (components.Length != 4 || components.Any(part => part.Length == 0 || !part.All(char.IsAsciiDigit)))
            return null;
        return Version.TryParse(value, out Version? version) ? version.ToString(4) : null;
    }
}

/// <summary>Verified live CorelDRAW process context for the read-only attach.</summary>
internal sealed partial class SelectedProcess
{
    private readonly Process process;

    internal int Id => process.Id;
    internal DateTime StartedUtc { get; }
    internal int SessionId { get; }
    internal string UserSid { get; }
    internal bool HasExited => process.HasExited;

    private SelectedProcess(Process process, string executable)
    {
        this.process = process;
        _ = process.SafeHandle;
        using Process self = Process.GetCurrentProcess();
        SessionId = process.SessionId;
        if (SessionId != self.SessionId || SessionId == 0 ||
            !string.Equals(process.MainModule?.FileName, executable, StringComparison.OrdinalIgnoreCase))
        {
            process.Dispose();
            throw new BridgeFailure(-32008, "The selected process is not the registered executable in this session.");
        }
        var (targetSid, targetArchitecture) = ReadToken(process.Id);
        var (selfSid, selfArchitecture) = ReadToken(self.Id);
        if (targetSid != selfSid || targetArchitecture != "x64" || selfArchitecture != "x64")
        {
            process.Dispose();
            throw new BridgeFailure(-32008, "The selected process does not match this session, user and x64 architecture.");
        }
        UserSid = targetSid;
        StartedUtc = process.StartTime.ToUniversalTime();
    }

    internal static SelectedProcess Open(string executable)
    {
        try
        {
            return new(Process.GetProcessById(NativeReadOnly.ProcessKeys().Single().Id), executable);
        }
        catch (Exception error) when (error is ArgumentException or InvalidOperationException or Win32Exception)
        {
            throw new BridgeFailure(-32008, "The running CorelDRAW process could not be verified.");
        }
    }

    private static (string Sid, string Architecture) ReadToken(int pid)
    {
        const uint queryLimitedInformation = 0x1000;
        const uint tokenQuery = 0x0008;
        using SafeProcessHandle handle = OpenProcess(queryLimitedInformation, false, pid);
        if (handle.IsInvalid || !OpenProcessToken(handle, tokenQuery, out SafeAccessTokenHandle token))
            throw new Win32Exception(Marshal.GetLastWin32Error());
        using (token)
        using (var identity = new WindowsIdentity(token.DangerousGetHandle()))
        {
            if (!IsWow64Process2(handle, out ushort guest, out ushort host))
                throw new Win32Exception(Marshal.GetLastWin32Error());
            string architecture = (guest == 0 ? host : guest) switch
            {
                0x8664 => "x64",
                0x014C => "x86",
                0xAA64 => "arm64",
                var machine => $"0x{machine:X4}",
            };
            return (identity.User?.Value ?? throw new Win32Exception(Marshal.GetLastWin32Error()), architecture);
        }
    }

    [LibraryImport("kernel32.dll", SetLastError = true)]
    private static partial SafeProcessHandle OpenProcess(uint access, [MarshalAs(UnmanagedType.Bool)] bool inherit, int processId);

    [LibraryImport("advapi32.dll", SetLastError = true)]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool OpenProcessToken(SafeProcessHandle process, uint access, out SafeAccessTokenHandle token);

    [LibraryImport("kernel32.dll", SetLastError = true)]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool IsWow64Process2(SafeProcessHandle process, out ushort processMachine, out ushort nativeMachine);
}

/// <summary>
/// Structured evidence for the authorized handshake. Written only to the operator
/// supplied evidence file; it never enters RPC payloads.
/// </summary>
internal sealed class SessionEvidence
{
    public string InstallationId { get; set; } = "";
    public string Executable { get; set; } = "";
    public string Build { get; set; } = "";
    public int SelectedPid { get; set; }
    public DateTime StartedUtc { get; set; }
    public int SessionId { get; set; }
    public string UserSid { get; set; } = "";
    public List<ProcessKey> CorelBefore { get; set; } = [];
    public List<ProcessKey> CorelAfter { get; set; } = [];
    public double ActivationElapsedMs { get; set; }
    public string ActivationHResult { get; set; } = "";
    public int WindowHandle { get; set; }
    public uint WindowOwnerPid { get; set; }
    public string Version { get; set; } = "";
    public string Name { get; set; } = "";
    public int DocumentCount { get; set; }
    public bool ZeroOpenDrawings { get; set; }
    public List<ComCallRecord> Calls { get; set; } = [];
    public List<ComRetryRecord> Retries { get; set; } = [];
    public bool FilterInstalled { get; set; }
    public bool PreviousFilterPresent { get; set; }
    public bool FilterRestored { get; set; }
    public string? FilterRestoreError { get; set; }
    public int ReferenceAcquired { get; set; }
    public int ReferenceReleased { get; set; }
    public List<string> CleanupErrors { get; set; } = [];
    public string Outcome { get; set; } = "ATTACHED";

    /// <summary>Incremental stage tracking: persisted after every attachment step.</summary>
    public string Stage_ { get; set; } = "";
    public string FailureStage { get; set; } = "";
    public string ExceptionType { get; set; } = "";
    public int FailureCode { get; set; }
    public string FailureMessage { get; set; } = "";

    internal Action? Persist { get; set; }

    public bool AllOwnedScopesReleased => ReferenceAcquired == ReferenceReleased && CleanupErrors.Count == 0;

    /// <summary>Record the stage and persist the snapshot immediately.</summary>
    internal void Stage(string name)
    {
        Stage_ = name;
        Persist?.Invoke();
    }

    /// <summary>Record a classified failure and persist before the error surfaces.</summary>
    internal void Fail(string stage, int code, string message)
    {
        FailureStage = stage;
        FailureCode = code;
        FailureMessage = message;
        ExceptionType = "BridgeFailure";
        Outcome = "FAILED";
        Stage_ = stage;
        Persist?.Invoke();
    }

    internal void RecordTarget(SelectedProcess selected)
    {
        SelectedPid = selected.Id;
        StartedUtc = selected.StartedUtc;
        SessionId = selected.SessionId;
        UserSid = selected.UserSid;
    }

    internal void RecordCensus(List<ProcessKey> before, List<ProcessKey> after, bool throwOnChange = true)
    {
        CorelBefore = before;
        CorelAfter = after;
        bool changed = CorelBefore.Count > 0 && (after.Except(CorelBefore).Any() || CorelBefore.Except(after).Any());
        if (changed)
        {
            if (throwOnChange)
                throw new BridgeFailure(-32008, "The CorelDRAW process set changed during the authorized handshake.");
            CleanupErrors.Add("census: the CorelDRAW process set changed before the disconnect completed");
        }
    }

    internal void RecordJournal(ComJournal journal)
    {
        Calls = [.. journal.Calls];
        Retries = [.. journal.Retries];
        Persist?.Invoke();
    }

    internal string ToJson() => JsonSerializer.Serialize(new
    {
        installationId = InstallationId,
        target = new { SelectedPid, StartedUtc, SessionId, UserSid = "[REDACTED-SID-PRESENT]", Executable, Build },
        census = new { CorelBefore, CorelAfter },
        activation = new { ActivationHResult, ActivationElapsedMs },
        application = new { WindowHandle, WindowOwnerPid, Version, Name, DocumentCount, ZeroOpenDrawings },
        comCalls = Calls,
        comRetries = Retries,
        filter = new { FilterInstalled, PreviousFilterPresent, FilterRestored, FilterRestoreError },
        cleanup = new { ReferenceAcquired, ReferenceReleased, CleanupErrors, AllOwnedScopesReleased },
        progress = new { Stage_, FailureStage, ExceptionType, FailureCode, FailureMessage, Outcome },
        recordedUtc = DateTime.UtcNow,
    });
}

internal sealed record ComCallRecord(string Member, string Operation, string Outcome, string? HResult, double ElapsedMs);
internal sealed record ComRetryRecord(string Member, uint RejectType, int RetryNumber, int DelayMs, string Decision);
internal sealed record ProcessKey(int Id, DateTime StartedUtc);

/// <summary>
/// Outbound-call journal with the Phase 0 retry policy: an automatic retry is allowed
/// only for read-only calls and only after an actual SERVERCALL_RETRYLATER rejection,
/// bounded to three short delays inside a 3-second window. A final busy HRESULT is
/// never a permission to replay.
/// </summary>
internal sealed class ComJournal
{
    private const uint ServercallRetrylater = 2;
    private static readonly int[] Delays = [200, 500, 1000];
    private readonly List<ComCallRecord> calls = [];
    private readonly List<ComRetryRecord> retries = [];
    private CallScope? active;

    internal T Read<T>(string member, Func<T> call)
    {
        long started = Stopwatch.GetTimestamp();
        CallScope? previous = active;
        active = new(member, started, 0);
        Exception? failure = null;
        try { return call(); }
        catch (Exception error) { failure = error; throw; }
        finally
        {
            active = previous;
            calls.Add(new(member, "readOnly", failure is null ? "RETURNED" : "THREW",
                failure is null ? null : $"0x{failure.HResult:X8}",
                Stopwatch.GetElapsedTime(started).TotalMilliseconds));
        }
    }

    internal IReadOnlyList<ComCallRecord> Calls => calls;
    internal IReadOnlyList<ComRetryRecord> Retries => retries;

    /// <summary>Scope one automation read so the filter knows it is read-only.</summary>
    internal T Scope<T>(string member, Func<T> call)
    {
        long started = Stopwatch.GetTimestamp();
        CallScope? previous = active;
        active = new CallScope(member, started, 0);
        Exception? failure = null;
        try { return call(); }
        catch (Exception error) { failure = error; throw; }
        finally
        {
            active = previous;
            calls.Add(new(member, "readOnly", failure is null ? "RETURNED" : "THREW",
                failure is null ? null : failure.GetType().Name,
                Stopwatch.GetElapsedTime(started).TotalMilliseconds));
        }
    }

    internal int DecideRetry(uint rejection, uint ticks)
    {
        CallScope? scope = active;
        int count = scope?.Retries ?? 0;
        int delay = -1;
        string decision;
        if (rejection != ServercallRetrylater)
            decision = rejection == 1 ? "SERVERCALL_REJECTED" : "UNKNOWN_REJECTION";
        else if (count >= Delays.Length)
            decision = "COUNT_EXHAUSTED";
        else if (scope is null || Stopwatch.GetElapsedTime(scope.Started).TotalMilliseconds + Delays[count] > 3000)
            decision = "WINDOW_EXHAUSTED";
        else
        {
            delay = Delays[count];
            active = scope.With(count + 1);
            decision = "SERVERCALL_RETRYLATER";
        }
        retries.Add(new(scope?.Member ?? "(unclassified)", rejection, count + 1, delay, decision));
        return delay;
    }

    private sealed class CallScope(string member, long started, int retries)
    {
        internal string Member { get; } = member;
        internal long Started { get; } = started;
        internal int Retries { get; set; } = retries;

        internal CallScope With(int retries) => new(Member, Started, retries);
    }
}

[ComVisible(true), Guid("00000016-0000-0000-C000-000000000046"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
internal interface IStaComMessageFilter
{
    [PreserveSig] int HandleInComingCall(uint callType, nint caller, uint ticks, nint interfaceInfo);
    [PreserveSig] int RetryRejectedCall(nint callee, uint ticks, uint rejectType);
    [PreserveSig] int MessagePending(nint callee, uint ticks, uint pendingType);
}

[ComVisible(true), ClassInterface(ClassInterfaceType.None)]
internal sealed class StaComMessageFilter(ComJournal journal) : IStaComMessageFilter
{
    public int HandleInComingCall(uint callType, nint caller, uint ticks, nint interfaceInfo) => 0; // SERVERCALL_ISHANDLED
    public int RetryRejectedCall(nint callee, uint ticks, uint rejectType)
    {
        try { return journal.DecideRetry(rejectType, ticks); }
        catch { return -1; } // Never throw across the COM callback.
    }
    public int MessagePending(nint callee, uint ticks, uint pendingType) => 2; // PENDINGMSG_WAITDEFPROCESS
}

/// <summary>Registers the outbound filter on the attaching STA and restores it exactly.</summary>
internal sealed partial class ComFilterRegistration : IDisposable
{
    private nint previous;
    private bool disposed;
    private readonly int thread = Environment.CurrentManagedThreadId;
    internal bool PreviousFilterPresent => previous != 0;

    private ComFilterRegistration(nint previous) => this.previous = previous;

    internal static ComFilterRegistration Install(StaComMessageFilter filter)
    {
        if (Thread.CurrentThread.GetApartmentState() != ApartmentState.STA)
            throw new BridgeFailure(-32008, "The COM message filter must be registered on the STA.");
        nint own = Marshal.GetComInterfaceForObject<StaComMessageFilter, IStaComMessageFilter>(filter);
        try
        {
            int hr = CoRegisterMessageFilter(own, out nint previous);
            if (hr != 0)
            {
                if (previous != 0) Marshal.Release(previous);
                throw new BridgeFailure(-32008, "COM did not register the message filter.");
            }
            return new(previous);
        }
        finally { Marshal.Release(own); }
    }

    public void Dispose()
    {
        if (thread != Environment.CurrentManagedThreadId)
            throw new BridgeFailure(-32008, "Restore the COM message filter on the registering STA.");
        if (disposed) return;
        disposed = true;
        try
        {
            int hr = CoRegisterMessageFilter(previous, out nint replaced);
            if (replaced != 0) Marshal.Release(replaced);
            if (hr != 0) throw new BridgeFailure(-32008, "COM did not restore the previous message filter.");
        }
        finally
        {
            if (previous != 0) Marshal.Release(previous);
            previous = 0;
        }
    }

    [LibraryImport("ole32.dll")]
    private static partial int CoRegisterMessageFilter(nint filter, out nint previousFilter);
}
