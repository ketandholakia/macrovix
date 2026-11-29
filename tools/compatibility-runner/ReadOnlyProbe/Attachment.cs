using System.Diagnostics;
using System.Globalization;
using System.Runtime.InteropServices;
using System.Runtime.InteropServices.ComTypes;

namespace MacroVix.Feasibility;

internal enum AttachmentStrategy { Rot, LocalServerActivation }

internal sealed record AttachmentRequest(AttachmentStrategy Strategy, int Pid, DateTime? StartedUtc)
{
    internal static AttachmentRequest Parse(string[] args)
    {
        if (args is ["attach", var pid] && TryPid(pid, out int legacyPid))
            return new(AttachmentStrategy.Rot, legacyPid, null);
        if (args is ["attach", var rotPid, var rotStart] && TryPid(rotPid, out int expectedPid) && TryStart(rotStart, out DateTime started))
            return new(AttachmentStrategy.Rot, expectedPid, started);
        if (args.FirstOrDefault() == "activate")
        {
            if (args is not [_, var selectedPid, var selectedStart, "--allow-local-server-activation"] ||
                !TryPid(selectedPid, out int activationPid) || !TryStart(selectedStart, out DateTime activationStart))
                throw new ProbeException("ACTIVATION_AUTHORIZATION_REQUIRED", "Activation requires an explicit launch-risk flag, selected PID and fresh UTC creation time.");
            return new(AttachmentStrategy.LocalServerActivation, activationPid, activationStart);
        }
        throw new ProbeException("INVALID_ARGUMENTS", "Usage: diagnose | discover | snapshot | rot-diagnose | attach <PID> [creation-time-UTC] | activate <PID> <creation-time-UTC> --allow-local-server-activation");
    }

    private static bool TryPid(string value, out int pid) =>
        int.TryParse(value, NumberStyles.None, CultureInfo.InvariantCulture, out pid) && pid > 0;

    private static bool TryStart(string value, out DateTime date) =>
        DateTime.TryParseExact(value, "O", CultureInfo.InvariantCulture, DateTimeStyles.RoundtripKind, out date) &&
        date.Kind == DateTimeKind.Utc;
}

internal static class Attachment
{
    private const uint LocalServer = 4; // CLSCTX_LOCAL_SERVER, no in-process or remote activation.
    private static readonly Guid IUnknownId = new("00000000-0000-0000-C000-000000000046");

    internal static OwnedReference<object> Acquire(Installation installation, SelectedProcess process, AttachmentStrategy strategy,
        Action<string> setStage, Action<string, object> evidence, ComCleanupEvidence cleanup)
    {
        Guid clsid = installation.Clsid;
        if (strategy == AttachmentStrategy.Rot)
        {
            setStage("rot-lookup");
            object? instance = null;
            int result = ComJournal.Invoke("GetActiveObject", ComOperation.Activation,
                () => Windows.GetActiveObject(in clsid, 0, out instance));
            return OwnResult(strategy, result, instance, cleanup);
        }
        if (strategy != AttachmentStrategy.LocalServerActivation)
            throw new ProbeException("UNSUPPORTED_ATTACHMENT_STRATEGY", "No native call is defined for this attachment strategy.");

        setStage("activation-preflight");
        ProcessKey[] before = ProcessSnapshot.CorelProcessKeys();
        var selected = new ProcessKey(process.Id, process.StartedUtc);
        evidence("ActivationBefore", before);
        if (!before.Contains(selected))
            throw new ProbeException("STALE_PROCESS_SNAPSHOT", "Selected process exited or changed before activation.");
        if (before.Length != 1)
            throw new ProbeException("AMBIGUOUS_CORELDRAW_PROCESS", "Activation requires exactly one pre-existing CorelDRAW process.");

        setStage("local-server-activation");
        Guid iid = IUnknownId;
        long activationStart = Stopwatch.GetTimestamp();
        object? candidate = null;
        int activationResult = ComJournal.Invoke("CoCreateInstance", ComOperation.Activation,
            () => Windows.CoCreateInstance(in clsid, 0, LocalServer, in iid, out candidate));
        evidence("ActivationElapsedMs", Stopwatch.GetElapsedTime(activationStart).TotalMilliseconds);
        evidence("ActivationHResult", $"0x{activationResult:X8}");
        return ValidateActivationAttempt(activationResult, candidate, before, selected, () =>
        {
            setStage("activation-process-check");
            ProcessKey[] after = ProcessSnapshot.CorelProcessKeys();
            evidence("ActivationAfter", after);
            return after;
        }, cleanup, ComReferences.Release, setStage);
    }

    internal static OwnedReference<object> ValidateActivationAttempt(int hr, object? candidate, ProcessKey[] before, ProcessKey selected,
        Func<ProcessKey[]> snapshotAfter, ComCleanupEvidence cleanup, Action<object> release, Action<string> setStage)
    {
        // Own any returned reference before the process checks so rejection also releases it.
        OwnedReference<object>? reference = candidate is null ? null : cleanup.Track(candidate, "application", release);
        try
        {
            VerifyActivationSnapshot(before, snapshotAfter(), selected);
            setStage("local-server-activation");
            CheckResult(AttachmentStrategy.LocalServerActivation, hr, candidate);
            return reference!;
        }
        catch
        {
            reference?.Dispose();
            throw;
        }
    }

    internal static void VerifyActivationSnapshot(ProcessKey[] before, ProcessKey[] after, ProcessKey selected)
    {
        if (after.Except(before).Any())
            throw new ProbeException("UNEXPECTED_CORELDRAW_PROCESS", "A new CorelDRAW process appeared during activation. No process was terminated.");
        if (!after.Contains(selected))
            throw new ProbeException("STALE_PROCESS_SNAPSHOT", "Selected process exited or was replaced during activation.");
    }

    internal static OwnedReference<object> OwnResult(AttachmentStrategy strategy, int hr, object? instance, ComCleanupEvidence cleanup)
    {
        OwnedReference<object>? reference = instance is null ? null : cleanup.Own(instance, "application");
        try
        {
            CheckResult(strategy, hr, instance);
            return reference!;
        }
        catch
        {
            reference?.Dispose();
            throw;
        }
    }

    private static void CheckResult(AttachmentStrategy strategy, int hr, object? instance)
    {
        if (strategy == AttachmentStrategy.Rot && hr == unchecked((int)0x800401E3))
            throw new ProbeException("ACTIVE_OBJECT_UNAVAILABLE", "No active object was registered for this CLSID in the probe's OLE context.", hr);
        // Preserve the origin HRESULT rather than using ambient IErrorInfo.
        Marshal.ThrowExceptionForHR(hr, new IntPtr(-1));
        if (instance is null)
            throw new ProbeException("NULL_COM_REFERENCE", "The attachment strategy returned no object.");
    }

    internal static object InspectRot(PumpEvidence pump)
    {
        const int limit = 512;
        Marshal.ThrowExceptionForHR(Windows.GetRunningObjectTable(0, out IRunningObjectTable table));
        using var rot = ComReferences.Own(table);
        rot.Value.EnumRunning(out IEnumMoniker monikers);
        using var enumerator = ComReferences.Own(monikers);
        var current = new IMoniker[1];
        int count = 0;
        while (count < limit)
        {
            int result = enumerator.Value.Next(1, current, 0);
            Marshal.ThrowExceptionForHR(result);
            if (result == 1) // S_FALSE: no more monikers.
                return new { VisibleMonikers = count, Capped = false, ObjectsBound = 0, Pump = pump };
            // Count only. No moniker names, bind contexts, or object binding.
            using var moniker = ComReferences.Own(current[0]);
            Array.Clear(current);
            count++;
        }
        return new { VisibleMonikers = count, Capped = true, ObjectsBound = 0, Pump = pump };
    }
}

internal sealed class OwnedReference<T>(T value, Action<T> release) : IDisposable where T : class
{
    private bool disposed;
    private readonly int ownerThread = Environment.CurrentManagedThreadId;
    public T Value
    {
        get
        {
            VerifyOwner();
            ObjectDisposedException.ThrowIf(disposed, this);
            return value;
        }
    }

    public void Dispose()
    {
        VerifyOwner();
        if (disposed)
            return;
        disposed = true;
        release(value);
    }

    private void VerifyOwner()
    {
        if (Environment.CurrentManagedThreadId != ownerThread)
            throw new InvalidOperationException("Access and release the reference on its owning thread.");
    }
}

internal static class ComReferences
{
    internal static OwnedReference<T> Own<T>(T? instance) where T : class =>
        new(instance ?? throw new ProbeException("NULL_COM_REFERENCE", "An expected automation reference was absent."),
            Release);

    internal static void Release(object value) =>
        ComJournal.Invoke("Marshal.ReleaseComObject", ComOperation.ReferenceManagement, () => Marshal.ReleaseComObject(value));
}

internal static partial class Windows
{
    [DllImport("ole32.dll", ExactSpelling = true)]
    internal static extern int CoCreateInstance(in Guid clsid, nint outer, uint context, in Guid iid,
        [MarshalAs(UnmanagedType.IUnknown)] out object? instance);

    [DllImport("ole32.dll", ExactSpelling = true)]
    internal static extern int GetRunningObjectTable(uint reserved, out IRunningObjectTable table);
}
