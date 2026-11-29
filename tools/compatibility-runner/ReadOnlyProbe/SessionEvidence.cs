namespace MacroVix.Feasibility;

internal sealed class SessionEvidence
{
    public ComCleanupEvidence Cleanup { get; } = new();
    public StaShutdownEvidence Sta { get; } = new();
    public ProcessKey[]? CorelBefore { get; set; }
    public ProcessKey[]? CorelAfter { get; set; }
    public string? FinalSnapshotError { get; set; }
    public string Outcome { get; set; } = "FAILED";
    public bool DisconnectedNormally => Cleanup.ReferencesAcquired > 0 && Cleanup.AllOwnedScopesReleased && Sta.WorkerExitedNormally;
}

internal sealed class StaShutdownEvidence
{
    public bool ComInitialized { get; set; }
    public bool ComUninitialized { get; set; }
    public bool WorkerJoined { get; set; }
    // A rejected operation can still shut down the apartment normally.
    public bool WorkerExitedNormally => ComInitialized && ComUninitialized && WorkerJoined;
}

internal sealed record ComCleanupError(string Scope, string ExceptionType, string HResult);

internal sealed class ComCleanupEvidence
{
    private readonly List<ComCleanupError> errors = [];

    public int ReferencesAcquired { get; private set; }
    public int OwnedReferenceScopesReleased { get; private set; }
    public IReadOnlyList<ComCleanupError> Errors => errors;
    public bool AllOwnedScopesReleased => ReferencesAcquired == OwnedReferenceScopesReleased && errors.Count == 0;

    internal OwnedReference<T> Own<T>(T? instance, string scope) where T : class =>
        Track(instance ?? throw new ProbeException("NULL_COM_REFERENCE", "An expected automation reference was absent."),
            scope, ComReferences.Release);

    internal OwnedReference<T> Track<T>(T instance, string scope, Action<T> release) where T : class
    {
        ReferencesAcquired++;
        return new(instance, value =>
        {
            try
            {
                release(value);
                OwnedReferenceScopesReleased++;
            }
            catch (Exception failure)
            {
                // Keep the primary failure intact and let outer scopes continue releasing.
                errors.Add(new(scope, failure.GetType().Name, $"0x{failure.HResult:X8}"));
            }
        });
    }

    internal void RequireComplete()
    {
        if (!AllOwnedScopesReleased)
            throw new ProbeException("COM_CLEANUP_INCOMPLETE", "One or more owned COM references were not released normally.");
    }
}
