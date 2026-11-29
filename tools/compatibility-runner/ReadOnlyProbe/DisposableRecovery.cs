using System.Text.Json;

namespace MacroVix.Feasibility;

internal sealed record RecoveryInventory(int DocumentCount, int RecordedBaseline, bool BaselineRestored, string Disposition);

internal sealed record RecoveryState(int Pid, DateTime StartedUtc, int InventoryCount, bool Reconciled,
    string Lifecycle, Guid? CaseId, string? OperationOutcome, string? Cleanup, DateTimeOffset RecordedUtc,
    string? CreationOutcome = null, string? ClosureOutcome = null, string? CleanupPhase = null, string? DocumentLabel = null,
    bool VbaInvocationAttempted = false)
{
    internal void RequireClear(ProcessKey process)
    {
        if (Pid != process.Id || StartedUtc != process.StartedUtc || !Reconciled || InventoryCount != 0 ||
            Lifecycle is not ("NOT_CREATED" or "CLOSED_CONFIRMED") || OperationOutcome == "UNKNOWN")
            throw new ProbeException("RECOVERY_GATE_CLOSED", "An unresolved or foreign inventory record cannot authorize a new disposable.");
    }
}

internal sealed class DisposableRecovery : IDisposable
{
    private readonly string path;
    private readonly FileStream lease;
    private RecoveryState state;
    private string? lifecycleBeforeVba;
    private DisposableRecovery(string path, FileStream lease, RecoveryState state) =>
        (this.path, this.lease, this.state) = (path, lease, state);

    internal static RecoveryInventory CompareWithEmptyBaseline(int count) => new(count, 0, count == 0,
        count == 0 ? "BASELINE_RESTORED" : "CROSS_SESSION_OWNERSHIP_UNCERTAIN");

    internal static void CreateProof(string path, ProcessKey process, RecoveryInventory inventory)
    {
        if (!inventory.BaselineRestored)
            return;
        var proof = new RecoveryState(process.Id, process.StartedUtc, inventory.DocumentCount, true,
            "NOT_CREATED", null, null, null, DateTimeOffset.UtcNow);
        using var file = new FileStream(Path.GetFullPath(path), FileMode.CreateNew, FileAccess.Write, FileShare.None);
        JsonSerializer.Serialize(file, proof);
        file.Flush(true);
    }

    internal static DisposableRecovery Open(string path, ProcessKey process)
    {
        path = Path.GetFullPath(path);
        var lease = new FileStream(path + ".lock", FileMode.OpenOrCreate, FileAccess.ReadWrite, FileShare.None);
        try
        {
            RecoveryState state = JsonSerializer.Deserialize<RecoveryState>(File.ReadAllText(path)) ??
                throw new ProbeException("RECOVERY_GATE_CLOSED", "No verified recovery state was available.");
            state.RequireClear(process);
            return new(path, lease, state);
        }
        catch { lease.Dispose(); throw; }
    }

    internal void Transition(string lifecycle, RectangleCaseEvidence result, bool completed = false)
    {
        state = state with
        {
            Lifecycle = lifecycle,
            CaseId = result.Creation.CorrelationId,
            InventoryCount = result.DocumentCountAfter ?? result.DocumentCountWithDisposable ?? result.DocumentCountBefore ?? -1,
            Reconciled = completed && lifecycle == "CLOSED_CONFIRMED" && result.OriginalInventoryRestored &&
                !result.Operation.ReconciliationRequired,
            OperationOutcome = result.Operation.Outcome,
            Cleanup = result.Cleanup,
            CreationOutcome = result.Creation.Outcome,
            ClosureOutcome = result.ClosureOutcome,
            CleanupPhase = result.CleanupPhase,
            DocumentLabel = result.DocumentName,
            RecordedUtc = DateTimeOffset.UtcNow
        };
        Persist();
    }

    internal void BeginVba(Guid correlationId)
    {
        RequireUnusedVbaApproval();
        lifecycleBeforeVba = state.Lifecycle;
        state = state with { Lifecycle = "VBA_DISPATCH_PENDING", CaseId = correlationId, Reconciled = false,
            OperationOutcome = "UNKNOWN", VbaInvocationAttempted = true, RecordedUtc = DateTimeOffset.UtcNow };
        Persist();
    }

    internal void RequireUnusedVbaApproval()
    {
        if (state.VbaInvocationAttempted)
            throw new ProbeException("MUTATION_REPLAY_DENIED", "The lab recovery record already authorized one VBA dispatch.");
    }

    internal void CompleteVba()
    {
        if (lifecycleBeforeVba is null || state.Lifecycle != "VBA_DISPATCH_PENDING")
            throw new ProbeException("MUTATION_STATE_INVALID", "No pending VBA dispatch can be completed.");
        state = state with { Lifecycle = lifecycleBeforeVba, Reconciled = true, OperationOutcome = "SUCCEEDED",
            RecordedUtc = DateTimeOffset.UtcNow };
        Persist();
    }

    private void Persist()
    {
        string next = path + $".{Guid.NewGuid():N}.tmp";
        using (var file = new FileStream(next, FileMode.CreateNew, FileAccess.Write, FileShare.None))
        {
            JsonSerializer.Serialize(file, state);
            file.Flush(true);
        }
        File.Move(next, path, overwrite: true);
    }

    public void Dispose() => lease.Dispose();
}
