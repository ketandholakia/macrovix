using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Text.Json.Serialization;

namespace MacroVix.Feasibility;

[JsonConverter(typeof(JsonStringEnumConverter<ComOperation>))]
internal enum ComOperation { Unclassified, ReadOnly, Activation, Mutation, Close, ReferenceManagement }
internal sealed record ComCall(string Member, ComOperation Classification, DateTimeOffset DispatchUtc,
    double ElapsedMs, string Outcome, string? HResult);
internal sealed record ComRetry(string Member, ComOperation Classification, uint RejectType, uint ElapsedTicks,
    double ElapsedMs, int RetryNumber, int DelayMs, string Decision);

internal sealed class ComJournal
{
    [ThreadStatic] private static ComJournal? current;
    private static readonly int[] Delays = [200, 500, 1000];
    private CallScope? active;
    private sealed record CallScope(string Member, ComOperation Classification, long Started)
    {
        internal int Retries { get; set; }
    }

    public List<ComCall> Calls { get; } = [];
    public List<ComRetry> RetryDecisions { get; } = [];
    public bool FilterInstalled { get; private set; }
    public bool PriorFilterRestored { get; private set; }
    public bool PreviousFilterPresent { get; private set; }
    public string? RestoreError { get; private set; }

    internal T OnSta<T>(Func<T> run)
    {
        var filter = new StaComMessageFilter(this);
        using var registration = ComFilterRegistration.Install(filter);
        FilterInstalled = true;
        PreviousFilterPresent = registration.PreviousFilterPresent;
        ComJournal? previous = current;
        current = this;
        bool completed = false;
        try
        {
            T result = run();
            completed = true;
            return result;
        }
        finally
        {
            current = previous;
            try
            {
                registration.Dispose();
                PriorFilterRestored = true;
            }
            catch (Exception failure)
            {
                RestoreError = $"0x{failure.HResult:X8}";
                if (completed)
                    throw;
            }
        }
    }

    internal static T Read<T>(string member, Func<T> call) => Invoke(member, ComOperation.ReadOnly, call);

    internal static void Invoke(string member, ComOperation operation, Action call) =>
        Invoke(member, operation, () => { call(); return true; });

    internal static T Invoke<T>(string member, ComOperation operation, Func<T> call) =>
        current is { } journal ? journal.Trace(member, operation, call) : call();

    internal T Trace<T>(string member, ComOperation operation, Func<T> call)
    {
        CallScope? previous = active;
        var scope = new CallScope(member, operation, Stopwatch.GetTimestamp());
        DateTimeOffset utc = DateTimeOffset.UtcNow;
        active = scope;
        Exception? failure = null;
        try { return call(); }
        catch (Exception error) { failure = error; throw; }
        finally
        {
            active = previous;
            Calls.Add(new(member, operation, utc, Stopwatch.GetElapsedTime(scope.Started).TotalMilliseconds,
                failure is null ? "RETURNED" : "THREW", failure is null ? null : $"0x{failure.HResult:X8}"));
        }
    }

    internal int DecideRetry(uint rejection, uint ticks)
    {
        var scope = active;
        ComOperation operation = scope?.Classification ?? ComOperation.Unclassified;
        double elapsed = scope is null ? ticks : Math.Max(ticks, Stopwatch.GetElapsedTime(scope.Started).TotalMilliseconds);
        int count = scope?.Retries ?? 0;
        int delay = -1;
        string decision;
        if (rejection != 2) // SERVERCALL_RETRYLATER
            decision = rejection == 1 ? "SERVERCALL_REJECTED" : "UNKNOWN_REJECTION";
        else if (operation != ComOperation.ReadOnly)
            decision = "OPERATION_NOT_RETRYABLE";
        else if (count >= Delays.Length)
            decision = "COUNT_EXHAUSTED";
        else if (elapsed + Delays[count] > 3000)
            decision = "WINDOW_EXHAUSTED";
        else
        {
            delay = Delays[count];
            scope!.Retries++;
            decision = "SERVERCALL_RETRYLATER";
        }
        RetryDecisions.Add(new(scope?.Member ?? "(unclassified)", operation, rejection, ticks, elapsed, count + 1, delay, decision));
        return delay;
    }
}

[ComVisible(true), Guid("00000016-0000-0000-C000-000000000046"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
public interface IStaComMessageFilter
{
    [PreserveSig] int HandleInComingCall(uint callType, nint caller, uint ticks, nint interfaceInfo);
    [PreserveSig] int RetryRejectedCall(nint callee, uint ticks, uint rejectType);
    [PreserveSig] int MessagePending(nint callee, uint ticks, uint pendingType);
}

[ComVisible(true), ClassInterface(ClassInterfaceType.None)]
public sealed class StaComMessageFilter : IStaComMessageFilter
{
    private readonly ComJournal journal;
    internal StaComMessageFilter(ComJournal journal) => this.journal = journal;

    public int HandleInComingCall(uint callType, nint caller, uint ticks, nint interfaceInfo) => 0; // SERVERCALL_ISHANDLED
    public int RetryRejectedCall(nint callee, uint ticks, uint rejectType)
    {
        try { return journal.DecideRetry(rejectType, ticks); }
        catch { return -1; } // Never throw across the COM callback.
    }
    public int MessagePending(nint callee, uint ticks, uint pendingType) => 2; // PENDINGMSG_WAITDEFPROCESS
}

internal sealed class ComFilterRegistration : IDisposable
{
    private nint previous;
    private bool disposed;
    private readonly int thread = Environment.CurrentManagedThreadId;
    internal bool PreviousFilterPresent => previous != 0;
    private ComFilterRegistration(nint previous) => this.previous = previous;

    internal static ComFilterRegistration Install(StaComMessageFilter filter)
    {
        if (Thread.CurrentThread.GetApartmentState() != ApartmentState.STA)
            throw new ProbeException("FILTER_REQUIRES_STA", "The COM message filter must be registered on the STA.");
        nint own = Marshal.GetComInterfaceForObject<StaComMessageFilter, IStaComMessageFilter>(filter);
        try
        {
            int hr = Windows.CoRegisterMessageFilter(own, out nint previous);
            if (hr != 0)
            {
                if (previous != 0) Marshal.Release(previous);
                throw new ProbeException("FILTER_REGISTRATION_FAILED", "COM did not register the filter.", hr);
            }
            return new(previous);
        }
        finally { Marshal.Release(own); }
    }

    public void Dispose()
    {
        if (thread != Environment.CurrentManagedThreadId)
            throw new ProbeException("FILTER_REQUIRES_STA", "Restore the COM message filter on the registering STA.");
        if (disposed)
            return;
        disposed = true;
        try
        {
            int hr = Windows.CoRegisterMessageFilter(previous, out nint replaced);
            if (replaced != 0) Marshal.Release(replaced);
            if (hr != 0)
                throw new ProbeException("FILTER_RESTORE_FAILED", "COM did not restore the previous message filter.", hr);
        }
        finally
        {
            if (previous != 0) Marshal.Release(previous);
            previous = 0;
        }
    }
}

internal static partial class Windows
{
    [LibraryImport("ole32.dll")]
    internal static partial int CoRegisterMessageFilter(nint filter, out nint previousFilter);
}
