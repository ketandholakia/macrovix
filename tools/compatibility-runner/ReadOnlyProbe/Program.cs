using System.ComponentModel;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Text.Json;

namespace MacroVix.Feasibility;

internal static class Program
{
    private static int Main(string[] args)
    {
        long started = Stopwatch.GetTimestamp();
        string stage = "arguments";
        var diagnostics = new Dictionary<string, object>();
        try
        {
            object result;
            if (args is ["diagnose"])
            {
                stage = "sta-diagnostic";
                result = StaProbe.Run(pump => new
                {
                    Architecture = RuntimeInformation.ProcessArchitecture.ToString(),
                    Runtime = RuntimeInformation.FrameworkDescription,
                    Pump = pump
                });
            }
            else if (args is ["discover"])
            {
                stage = "discovery";
                result = Installation.Discover();
            }
            else if (args is ["snapshot"])
            {
                stage = "process-snapshot";
                using Process probe = Process.GetCurrentProcess();
                result = new { Probe = ProcessSnapshot.Read(probe), CorelDraw = ProcessSnapshot.WithCorelProcesses(ProcessSnapshot.Read) };
            }
            else if (args is ["rot-diagnose"])
            {
                stage = "rot-enumeration";
                result = StaProbe.Run(Attachment.InspectRot);
            }
            else
            {
                MeasureUnit? rectangleUnit = null;
                string? recoveryPath = null;
                VbaRequest? vba = null;
                if (args.FirstOrDefault() is "vba-discover" or "vbe-discover" or "vba-run")
                {
                    string pid;
                    string processStart;
                    if (args is ["vba-discover" or "vbe-discover", var discoveryPid, var discoveryStart, "--allow-local-server-activation", "--fixture", var source])
                    {
                        pid = discoveryPid;
                        processStart = discoveryStart;
                        vba = new(ReadVbaFixture(source), null, InspectVbe: args[0] == "vbe-discover");
                    }
                    else if (args is ["vba-run", var invocationPid, var invocationStart, "--allow-local-server-activation", "--allow-pinned-fixture",
                        "--fixture", var pinned, "--vba-approval", var approvalPath, "--recovery-state", var vbaRecovery])
                    {
                        pid = invocationPid;
                        processStart = invocationStart;
                        recoveryPath = VbaFixture.LocalFile(vbaRecovery, ".json");
                        VbaFixture fixture = ReadVbaFixture(pinned);
                        vba = new(fixture, VbaApproval.Read(approvalPath, fixture));
                    }
                    else
                    {
                        throw new ProbeException("VBA_EXECUTION_DENIED", "Use the explicit lab discovery or approved fixed-fixture invocation command.");
                    }
                    args = ["activate", pid, processStart, "--allow-local-server-activation"];
                }
                bool reconcile = args.FirstOrDefault() == "reconcile";
                if (reconcile)
                {
                    if (args is not [_, var reconciliationPid, var reconciliationStart, "--allow-local-server-activation", "--recovery-state", var proofPath])
                        throw new ProbeException("RECOVERY_AUTHORIZATION_REQUIRED", "Reconciliation requires explicit activation and a new recovery evidence path.");
                    recoveryPath = Path.GetFullPath(proofPath);
                    if (File.Exists(recoveryPath))
                        throw new ProbeException("RECOVERY_EVIDENCE_EXISTS", "Do not overwrite previous recovery evidence.");
                    args = ["activate", reconciliationPid, reconciliationStart, "--allow-local-server-activation"];
                }
                bool inspectIdentity = args.FirstOrDefault() == "identity";
                if (inspectIdentity)
                {
                    if (args is not [_, var identityPid, var identityStart, "--allow-local-server-activation", "--allow-disposable-identity"])
                        throw new ProbeException("IDENTITY_AUTHORIZATION_REQUIRED", "Identity requires a PID, UTC start and both explicit authorization flags.");
                    args = ["activate", identityPid, identityStart, "--allow-local-server-activation"];
                }
                if (args.FirstOrDefault() == "rectangle")
                {
                    if (args is not [_, var pid, var processStart, var unit, "--allow-local-server-activation", "--allow-disposable-artwork", "--recovery-state", var statePath])
                        throw new ProbeException("ARTWORK_AUTHORIZATION_REQUIRED", "Rectangle requires a PID, UTC start, mm/in/pt, both authorization flags and verified recovery state.");
                    recoveryPath = statePath;
                    rectangleUnit = unit switch
                    {
                        "mm" => MeasureUnit.Mm, "in" => MeasureUnit.In, "pt" => MeasureUnit.Pt,
                        _ => throw new ProbeException("UNSUPPORTED_UNIT", "Expected mm, in or pt.")
                    };
                    args = ["activate", pid, processStart, "--allow-local-server-activation"];
                }
                AttachmentRequest request = AttachmentRequest.Parse(args);
                diagnostics["Strategy"] = request.Strategy.ToString();
                stage = "discovery";
                Installation installation = Installation.Discover();
                diagnostics["Installation"] = installation;
                result = RunAttachment(request, installation, diagnostics, step => stage = step, rectangleUnit, inspectIdentity, reconcile, recoveryPath, vba, started);
            }
            Write(new { Outcome = "SUCCEEDED", Stage = stage, Result = result, Diagnostics = diagnostics });
            return 0;
        }
        catch (Exception exception)
        {
            string code = exception switch
            {
                ProbeException failure => failure.Code,
                COMException => "COM_ERROR",
                Win32Exception => "WINDOWS_ERROR",
                _ => "PROBE_ERROR"
            };
            // Native exception messages may contain document details; keep those out of evidence.
            string message = exception is ProbeException ? exception.Message : exception.GetType().Name;
            Write(new { Outcome = "FAILED", Stage = stage, Error = new { Code = code, HResult = $"0x{exception.HResult:X8}", Message = message }, Diagnostics = diagnostics });
            return stage == "arguments" ? 2 : 1;
        }
    }

    private static VbaFixture ReadVbaFixture(string source) =>
        VbaFixture.Verify(VbaFixture.ReadSmallFile(VbaFixture.LocalFile(source, ".bas")));

    private static object RunAttachment(AttachmentRequest request, Installation installation,
        Dictionary<string, object> diagnostics, Action<string> setStage, MeasureUnit? rectangleUnit, bool inspectIdentity,
        bool reconcile, string? recoveryPath, VbaRequest? vba, long started)
    {
        var session = new SessionEvidence();
        diagnostics["Session"] = session;
        var journal = new ComJournal();
        diagnostics["ComCalls"] = journal;
        object result;
        ProcessKey selectedKey;
        DisposableRecovery? gate = null;
        using var recoveryLease = new RecoveryLease(() => gate?.Dispose());
        try
        {
            setStage("initial-process-snapshot");
            session.CorelBefore = ProcessSnapshot.CorelProcessKeys();
            if (request.Strategy == AttachmentStrategy.LocalServerActivation && session.CorelBefore.Length != 1)
                throw new ProbeException("AMBIGUOUS_CORELDRAW_PROCESS", "Activation requires exactly one pre-existing CorelDRAW process.");
            setStage("process-selection");
            using var selected = SelectedProcess.Open(request.Pid, installation, request.StartedUtc);
            selectedKey = new(selected.Id, selected.StartedUtc);
            diagnostics["SelectedProcess"] = selected.Snapshot;
            if (rectangleUnit is not null || vba?.Approval is not null)
            {
                setStage("disposable-recovery-gate");
                gate = DisposableRecovery.Open(recoveryPath!, selectedKey);
                if (vba?.Approval is not null)
                    gate.RequireUnusedVbaApproval();
            }
            setStage("sta-dispatch");
            result = StaProbe.Run(pump =>
            {
                diagnostics["Pump"] = pump;
                return journal.OnSta(() => CorelReader.Read(installation, selected, request.Strategy, pump, setStage,
                    (key, value) => diagnostics[key] = value, session.Cleanup, rectangleUnit, inspectIdentity, reconcile, gate, vba, started));
            }, session.Sta);
        }
        finally
        {
            try { session.CorelAfter = ProcessSnapshot.CorelProcessKeys(); }
            catch (Exception failure)
            {
                // An unavailable final census must not hide the original COM or validation error.
                session.FinalSnapshotError = $"{failure.GetType().Name}: 0x{failure.HResult:X8}";
            }
        }

        setStage("final-process-check");
        if (session.CorelAfter is null)
            throw new ProbeException("FINAL_PROCESS_SNAPSHOT_UNAVAILABLE", "The final process census could not be verified.");
        Attachment.VerifyActivationSnapshot(session.CorelBefore, session.CorelAfter, selectedKey);
        if (!session.DisconnectedNormally)
            throw new ProbeException("SESSION_SHUTDOWN_INCOMPLETE", "The probe could not confirm normal reference release and STA shutdown.");
        if (reconcile && diagnostics["RecoveryInventory"] is RecoveryInventory inventory)
            DisposableRecovery.CreateProof(recoveryPath!, selectedKey, inventory);
        if (rectangleUnit is not null && gate is not null && diagnostics["RectangleCase"] is RectangleCaseEvidence rectangle)
            gate.Transition(rectangle.Lifecycle, rectangle, completed: true);
        if (vba?.Approval is not null && diagnostics["VbaFixture"] is VbaEvidence { Operation.Outcome: "SUCCEEDED", DocumentsAfter: 0 })
            gate!.CompleteVba();
        session.Outcome = "SUCCEEDED";
        setStage("disconnected");
        return result;
    }

    private sealed class RecoveryLease(Action release) : IDisposable
    {
        public void Dispose() => release();
    }

    private static void Write(object value) =>
        Console.WriteLine(JsonSerializer.Serialize(value, new JsonSerializerOptions { WriteIndented = true }));
}

internal sealed class ProbeException : Exception
{
    public ProbeException(string code, string message, int? nativeHResult = null) : base(message)
    {
        Code = code;
        if (nativeHResult is int value)
            HResult = value;
    }

    public string Code { get; }
}
