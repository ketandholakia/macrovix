using System.Diagnostics;
using System.Globalization;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using Corel.Interop.VGCore;

namespace MacroVix.Feasibility;

internal sealed record VbaRequest(VbaFixture Fixture, VbaApproval? Approval, bool InspectVbe = false);
internal sealed record VbaCandidate(string Name, string DisplayName, string Path, bool Dirty, bool Locked, bool PasswordProtected);

internal static class VbaProbe
{
    internal static VbaEvidence Run(IVGApplication app, Version version, VbaRequest request, DisposableRecovery? recovery,
        ComCleanupEvidence cleanup, Action verifyProcess, Action<string, object> evidence, long started)
    {
        var registry = new ArtworkRegistry();
        var result = new VbaEvidence(registry.Session, request.Fixture.Sha256);
        evidence("VbaFixture", result);
        using var documents = cleanup.Own(ComJournal.Read("Application.Documents", () => app.Documents), "vba-document-inventory");
        var targetSession = registry.Session;
        result.DocumentsBefore = CountDocuments();
        if (request.Approval is not null)
            RequireSession(true, registry.Session, targetSession, result.DocumentsBefore);
        bool invocationFailed = true;
        try
        {
            using var manager = cleanup.Own(ComJournal.Read("Application.GMSManager", () => app.GMSManager), "gms-manager");
            result.UserGmsDirectory = ComJournal.Read("GMSManager.UserGMSPath", () => manager.Value.UserGMSPath);
            result.ApplicationGmsDirectory = ComJournal.Read("GMSManager.GMSPath", () => manager.Value.GMSPath);
            result.StandardInstalledCopyFound = new[] { result.UserGmsDirectory, result.ApplicationGmsDirectory }
                .Any(path => !string.IsNullOrEmpty(path) && Path.IsPathFullyQualified(path) &&
                    File.Exists(Path.Combine(path, VbaFixture.Project + ".gms")));
            InspectProjects(manager.Value, cleanup, result);
            if (request.InspectVbe)
            {
                if (result.DocumentsBefore != 0)
                    throw new ProbeException("VBE_BASELINE_NOT_EMPTY", "VBE inspection requires an empty drawing inventory.");
                string labPath = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData),
                    VbaFixture.ApprovedGmsRelativePath);
                RequireProject(result.Candidates, labPath);
                using var file = File.Open(VbaFixture.LocalFile(labPath, ".gms"), FileMode.Open, FileAccess.Read, FileShare.Read);
                result.LoadedProjectHash = ReadDigest(file);
                if (result.LoadedProjectHash != VbaFixture.ApprovedGmsHash)
                    throw new ProbeException("VBA_PROJECT_HASH_MISMATCH", "VBE inspection requires the unchanged lab GMS.");
                verifyProcess();
                VbeMetadataProbe.Read(app, labPath, cleanup, evidence);
                result.ProjectHashAfter = ReadDigest(file);
                if (result.ProjectHashAfter != result.LoadedProjectHash)
                    throw new ProbeException("VBA_PROJECT_HASH_MISMATCH", "The lab GMS changed during metadata inspection.");
            }
            if (request.Approval is { } approval)
            {
                VbaCandidate project = RequireProject(result.Candidates, approval.ProjectPath);
                string binding = RequireCallableBinding(result, approval, version);
                using var file = File.Open(approval.ProjectPath, FileMode.Open, FileAccess.Read, FileShare.Read);
                result.LoadedProjectHash = ReadDigest(file);
                approval.RequireProjectDigest(result.LoadedProjectHash);
                var refreshed = new VbaEvidence(registry.Session, request.Fixture.Sha256);
                InspectProjects(manager.Value, cleanup, refreshed);
                RequireProject(refreshed.Candidates, project.Path);
                if (RequireCallableBinding(refreshed, approval, version) != binding)
                    throw new ProbeException("VBA_PROCEDURE_INVENTORY_CHANGED", "The callable binding evidence changed before dispatch.");
                result.CallableBinding = binding;
                if (approval.AllowSourceVerifiedLabBinding)
                    request.Fixture.RequireApprovedLabExport(VbaFixture.ReadSmallFile(approval.ExportedSourcePath));
                RequireSession(true, registry.Session, targetSession, CountDocuments());
                verifyProcess();
                if (Stopwatch.GetElapsedTime(started) >= TimeSpan.FromSeconds(25))
                    throw new ProbeException("MUTATION_DEADLINE", "No macro may start after the probe deadline.");
                recovery!.BeginVba(result.Operation.CorrelationId);
                object[] arguments = Array.Empty<object>();
                result.Invocation = new(VbaFixture.Project, VbaFixture.QualifiedProcedure, arguments.Length);
                bool returnedExpected = false;
                try
                {
                    Invoke(result, () => ComJournal.Invoke("GMSManager.RunMacro", ComOperation.Mutation,
                        () => manager.Value.RunMacro(VbaFixture.Project, VbaFixture.QualifiedProcedure, ref arguments)), cleanup);
                    returnedExpected = true;
                }
                finally
                {
                    try
                    {
                        result.ProjectHashAfter = ReadDigest(file);
                        approval.RequireProjectDigest(result.ProjectHashAfter);
                    }
                    catch (Exception error)
                    {
                        result.ProjectIntegrityError = error is ProbeException failure ? failure.Code : $"0x{error.HResult:X8}";
                        if (returnedExpected) throw;
                    }
                }
            }
            invocationFailed = false;
        }
        finally
        {
            registry.AdvanceGeneration();
            try { result.DocumentsAfter = CountDocuments(); }
            catch (Exception error)
            {
                result.InventoryError = $"0x{error.HResult:X8}";
                if (!invocationFailed) throw;
            }
        }
        if (result.DocumentsBefore != result.DocumentsAfter || (request.Approval is not null && result.DocumentsAfter != 0))
            throw new ProbeException("VBA_DOCUMENT_INVENTORY_CHANGED", "The document inventory did not stay at the approved baseline.");
        return result;

        int CountDocuments() => ComJournal.Read("Documents.Count", () => documents.Value.Count);
    }

    private static string ReadDigest(FileStream file)
    {
        file.Position = 0;
        return Convert.ToHexString(SHA256.HashData(file));
    }

    private static void InspectProjects(IVGGMSManager manager, ComCleanupEvidence cleanup, VbaEvidence result)
    {
        using var projects = cleanup.Own(ComJournal.Read("GMSManager.Projects", () => manager.Projects), "gms-projects");
        result.ProjectCount = ComJournal.Read("GMSProjects.Count", () => projects.Value.Count);
        RequireBounded(result.ProjectCount);
        for (int index = 1; index <= result.ProjectCount; index++)
        {
            using var project = cleanup.Own(ComJournal.Read("GMSProjects.Item", () => projects.Value[index]), "gms-project");
            string name = ComJournal.Read("GMSProject.Name", () => project.Value.Name);
            string displayName = ComJournal.Read("GMSProject.DisplayName", () => project.Value.DisplayName);
            string path = ComJournal.Read("GMSProject.FullFileName", () => project.Value.FullFileName);
            if (IsLabCandidate(name, displayName, path))
            {
                var candidate = new VbaCandidate(name, displayName, path,
                    ComJournal.Read("GMSProject.Dirty", () => project.Value.Dirty),
                    ComJournal.Read("GMSProject.Locked", () => project.Value.Locked),
                    ComJournal.Read("GMSProject.PasswordProtected", () => project.Value.PasswordProtected));
                result.Candidates.Add(candidate);
                // Do not enumerate protected projects or publish metadata for unrelated procedures.
                if (!candidate.Locked && !candidate.PasswordProtected)
                    ReadProcedures(project.Value, cleanup, result);
            }
        }
        if (ComJournal.Read("GMSProjects.Count", () => projects.Value.Count) != result.ProjectCount)
            throw new ProbeException("VBA_PROJECT_INVENTORY_CHANGED", "The loaded project inventory changed while inspecting it.");
    }

    private static void ReadProcedures(IVGGMSProject project, ComCleanupEvidence cleanup, VbaEvidence result)
    {
        using var macros = cleanup.Own(ComJournal.Read("GMSProject.Macros", () => project.Macros), "gms-macros");
        int count = ComJournal.Read("GMSMacros.Count", () => macros.Value.Count);
        RequireBounded(count);
        result.LabMacroCount = count;
        for (int index = 1; index <= count; index++)
        {
            using var macro = cleanup.Own(ComJournal.Read("GMSMacros.Item", () => macros.Value[index]), "gms-macro");
            string name = ComJournal.Read("GMSMacro.Name", () => macro.Value.Name);
            if (string.Equals(name, VbaFixture.QualifiedProcedure, StringComparison.OrdinalIgnoreCase) ||
                string.Equals(name, VbaFixture.Procedure, StringComparison.OrdinalIgnoreCase))
                result.Procedures.Add(name);
        }
        if (ComJournal.Read("GMSMacros.Count", () => macros.Value.Count) != count)
            throw new ProbeException("VBA_PROCEDURE_INVENTORY_CHANGED", "The lab macro inventory changed during inspection.");
    }

    internal static bool IsLabCandidate(string? name, string? displayName, string? path) =>
        string.Equals(name, VbaFixture.Project, StringComparison.OrdinalIgnoreCase) ||
        string.Equals(displayName, VbaFixture.Project, StringComparison.OrdinalIgnoreCase) ||
        string.Equals(Path.GetFileNameWithoutExtension(path), VbaFixture.Project, StringComparison.OrdinalIgnoreCase);

    internal static VbaCandidate RequireProject(IReadOnlyList<VbaCandidate> candidates, string path)
    {
        if (candidates.Count == 0)
            throw new ProbeException("VBA_PROJECT_MISSING", "The dedicated laboratory GMS project is not loaded.");
        if (candidates.Count != 1)
            throw new ProbeException("VBA_PROJECT_AMBIGUOUS", "More than one loaded project collides with the lab name.");
        VbaCandidate candidate = candidates[0];
        if (candidate.Name != VbaFixture.Project || !string.Equals(candidate.Path, path, StringComparison.OrdinalIgnoreCase) ||
            candidate.Dirty || candidate.Locked || candidate.PasswordProtected)
            throw new ProbeException("VBA_PROJECT_IDENTITY_MISMATCH", "The loaded lab project differs, is unsaved, or is protected.");
        return candidate;
    }

    internal static void RequireProcedure(IReadOnlyList<string> procedures)
    {
        if (procedures.Count != 1 || procedures[0] != VbaFixture.QualifiedProcedure)
            throw new ProbeException("VBA_PROCEDURE_UNVERIFIED", "Require one exact module-qualified fixture procedure in the loaded project.");
    }

    internal static string RequireCallableBinding(VbaEvidence evidence, VbaApproval approval, Version version)
    {
        if (approval.AllowSourceVerifiedLabBinding)
        {
            approval.RequireSourceVerifiedLabApproval(version);
            if (evidence.LabMacroCount == 0 && evidence.Procedures.Count == 0)
                return "OPERATOR_REVIEWED_PINNED_SOURCE";
            if (evidence.LabMacroCount != 1)
                throw new ProbeException("VBA_PROCEDURE_UNVERIFIED", "Native procedure evidence conflicts with the approved lab project.");
        }
        RequireProcedure(evidence.Procedures);
        return "NATIVE_ENUMERATION";
    }

    internal static void RequireSession(bool authorized, ArtworkSession current, ArtworkSession issued, int documents)
    {
        if (!authorized)
            throw new ProbeException("VBA_EXECUTION_DENIED", "The lab macro requires explicit execution authorization.");
        if (issued != current)
            throw new ProbeException("STALE_SESSION", "The macro target does not belong to the current session generation.");
        if (documents != 0)
            throw new ProbeException("VBA_DOCUMENT_BASELINE_NOT_EMPTY", "The lab macro requires a verified zero-document baseline.");
    }

    internal static void Invoke(VbaEvidence result, Func<object?> invoke, ComCleanupEvidence cleanup)
    {
        result.Operation.Begin();
        long time = Stopwatch.GetTimestamp();
        object? value;
        try { value = invoke(); }
        catch (Exception error)
        {
            result.Operation.NativeHResult = $"0x{error.HResult:X8}";
            result.Operation.ErrorCode = "VBA_NATIVE_OUTCOME_UNKNOWN";
            throw;
        }
        finally { result.Operation.DurationMs = Stopwatch.GetElapsedTime(time).TotalMilliseconds; }

        result.Operation.Returned();
        result.ReturnType = value?.GetType().FullName ?? "(null)";
        if (value is not null && Marshal.IsComObject(value))
            cleanup.Own(value, "unexpected-vba-return-object").Dispose();
        result.ReturnText = value switch
        {
            string text => text[..Math.Min(256, text.Length)],
            bool flag => flag ? "true" : "false",
            DateTime date => date.ToString("O", CultureInfo.InvariantCulture),
            sbyte or byte or short or ushort or int or uint or long or ulong or float or double or decimal =>
                Convert.ToString(value, CultureInfo.InvariantCulture),
            _ => null
        };
        bool match = value is string marker && marker == VbaFixture.Marker;
        result.Operation.Verify(match);
        if (!match)
        {
            result.Operation.ErrorCode = "VBA_UNEXPECTED_RESULT";
            throw new ProbeException("VBA_UNEXPECTED_RESULT", "Native invocation did not return the exact approved string.");
        }
    }

    private static void RequireBounded(int count)
    {
        if (count is < 0 or > 512)
            throw new ProbeException("VBA_INVENTORY_LIMIT", "Unexpected native collection size for a lab probe.");
    }
}

internal sealed record VbaInvocation(string ModuleName, string MacroName, int ArgumentCount);

internal sealed class VbaEvidence(ArtworkSession session, string fixtureHash)
{
    public ArtworkSession Session { get; } = session;
    public string FixtureSha256 { get; } = fixtureHash;
    public int ProjectCount { get; set; }
    public string? UserGmsDirectory { get; set; }
    public string? ApplicationGmsDirectory { get; set; }
    public bool StandardInstalledCopyFound { get; set; }
    public List<VbaCandidate> Candidates { get; } = [];
    public List<string> Procedures { get; } = [];
    public int? LabMacroCount { get; set; }
    public string? CallableBinding { get; set; }
    public VbaInvocation? Invocation { get; set; }
    public int DocumentsBefore { get; set; }
    public int? DocumentsAfter { get; set; }
    public string? InventoryError { get; set; }
    public string? LoadedProjectHash { get; set; }
    public string? ProjectHashAfter { get; set; }
    public string? ProjectIntegrityError { get; set; }
    public string? ReturnType { get; set; }
    public string? ReturnText { get; set; }
    public MutationEvidence Operation { get; } = new();
}
