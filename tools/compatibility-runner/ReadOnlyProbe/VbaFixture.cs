using System.Security.Cryptography;
using System.Text;
using System.Text.Json;

namespace MacroVix.Feasibility;

internal sealed record VbaFixture(string Sha256, string Source)
{
    internal const string ApprovedHash = "8F45688ABEF101FFEFA0EEA07BFBE79FE839A2D71A021E53F9D4476550B0A524";
    internal const string ApprovedExportHash = "B651CA14CBC8CD0D31A30015A6A290932308AA9F8FF378A7897E8894AD8A3CF6";
    internal const string ApprovedGmsHash = "4389C8EB35B87A2CABFEC41FD155EBB340F3502CD17032BD219FF81B5A10A14B";
    internal const string ApprovedGmsRelativePath = @"Corel\CorelDRAW Graphics Suite 2021\Draw\GMS\MacroVixPhase00Lab.gms";
    internal const string Project = "MacroVixPhase00Lab";
    internal const string Module = "MacroVixPhase00";
    internal const string Procedure = "MacroVixPhase00Probe";
    internal const string QualifiedProcedure = Module + "." + Procedure;
    internal const string Marker = "MACROVIX_PHASE_00_OK";

    internal static VbaFixture Verify(byte[] bytes)
    {
        string digest = Convert.ToHexString(SHA256.HashData(bytes));
        if (digest != ApprovedHash)
            throw new ProbeException("VBA_FIXTURE_HASH_MISMATCH", "The fixture bytes do not match the approved SHA-256.");
        return new(digest, Encoding.UTF8.GetString(bytes));
    }

    internal void RequireMatchingExport(byte[] bytes)
    {
        // The editor can rewrite line endings and omit trailing blank lines.
        string exported = NormalizeExport(new UTF8Encoding(false, true).GetString(bytes));
        if (!string.Equals(exported, NormalizeExport(Source), StringComparison.Ordinal))
            throw new ProbeException("VBA_EXPORTED_SOURCE_MISMATCH", "The operator export differs from the pinned VBA module.");
    }

    private static string NormalizeExport(string source) => source.Replace("\r\n", "\n").TrimEnd('\n', ' ', '\t');

    internal void RequireApprovedLabExport(byte[] bytes)
    {
        if (Convert.ToHexString(SHA256.HashData(bytes)) != ApprovedExportHash)
            throw new ProbeException("VBA_EXPORT_HASH_MISMATCH", "The exported module differs from the approved lab export.");
        if (!string.Equals(Source, new UTF8Encoding(false, true).GetString(bytes).Replace("\r\n", "\n"), StringComparison.Ordinal))
            throw new ProbeException("VBA_EXPORTED_SOURCE_MISMATCH", "The approved export must match the pinned module after newline conversion.");
    }

    internal static string LocalFile(string? path, string extension)
    {
        if (string.IsNullOrWhiteSpace(path) || !Path.IsPathFullyQualified(path) ||
            path.Length < 3 || !char.IsAsciiLetter(path[0]) || path[1] != ':' ||
            !string.Equals(Path.GetExtension(path), extension, StringComparison.OrdinalIgnoreCase))
            throw new ProbeException("VBA_LOCAL_PATH_REQUIRED", "Use an explicit local drive file of the expected type.");
        string fullPath = Path.GetFullPath(path);
        if (new DriveInfo(Path.GetPathRoot(fullPath)!).DriveType != DriveType.Fixed)
            throw new ProbeException("VBA_LOCAL_PATH_REQUIRED", "Use a fixed local drive.");
        for (string? component = fullPath; component is not null; component = Path.GetDirectoryName(component))
        {
            if (File.GetAttributes(component).HasFlag(FileAttributes.ReparsePoint))
                throw new ProbeException("VBA_REPARSE_POINT_DENIED", "The fixture path contains a reparse point.");
        }
        return fullPath;
    }

    internal static byte[] ReadSmallFile(string path)
    {
        using var file = File.Open(path, FileMode.Open, FileAccess.Read, FileShare.Read);
        if (file.Length > 16384)
            throw new ProbeException("VBA_PROOF_TOO_LARGE", "Unexpected file size for lab source or approval.");
        var bytes = new byte[(int)file.Length];
        file.ReadExactly(bytes);
        return bytes;
    }
}

internal sealed record VbaApproval(string ProjectPath, string ProjectSha256, string ExportedSourcePath,
    bool OperatorVerifiedLoadedProject, string VerifiedModuleNameArgument, string VerifiedMacroNameArgument,
    bool AllowSourceVerifiedLabBinding = false, bool OperatorVerifiedNoOtherExecutableCode = false)
{
    internal static VbaApproval Read(string path, VbaFixture fixture)
    {
        VbaApproval approval = JsonSerializer.Deserialize<VbaApproval>(VbaFixture.ReadSmallFile(VbaFixture.LocalFile(path, ".json"))) ??
            throw new ProbeException("VBA_LAB_APPROVAL_REQUIRED", "An operator-reviewed lab fixture record is required.");
        approval.RequireBinding();
        string project = VbaFixture.LocalFile(approval.ProjectPath, ".gms");
        if (!string.Equals(Path.GetFileName(project), VbaFixture.Project + ".gms", StringComparison.OrdinalIgnoreCase))
            throw new ProbeException("VBA_PROJECT_IDENTITY_MISMATCH", "Only the dedicated lab GMS filename is allowed.");
        if (approval.ProjectSha256 is not { Length: 64 } || !approval.ProjectSha256.All(char.IsAsciiHexDigit))
            throw new ProbeException("VBA_PROJECT_HASH_REQUIRED", "Supply the audited GMS file's SHA-256.");
        string exportedPath = VbaFixture.LocalFile(approval.ExportedSourcePath, ".bas");
        approval = approval with { ProjectPath = project, ExportedSourcePath = exportedPath };
        byte[] exported = VbaFixture.ReadSmallFile(exportedPath);
        if (approval.AllowSourceVerifiedLabBinding)
        {
            approval.RequireSourceVerifiedLabApproval(Version.Parse(Installation.LabBuild));
            fixture.RequireApprovedLabExport(exported);
        }
        else
            fixture.RequireMatchingExport(exported);
        return approval;
    }

    internal void RequireBinding()
    {
        if (!OperatorVerifiedLoadedProject || VerifiedModuleNameArgument != VbaFixture.Project ||
            VerifiedMacroNameArgument != VbaFixture.QualifiedProcedure)
            throw new ProbeException("VBA_BINDING_UNVERIFIED", "The exact lab binding and loaded project must be confirmed before invocation.");
    }

    internal void RequireSourceVerifiedLabApproval(Version version)
    {
        RequireBinding();
        if (!AllowSourceVerifiedLabBinding || !OperatorVerifiedNoOtherExecutableCode)
            throw new ProbeException("VBA_SOURCE_BINDING_DENIED", "Source-based binding requires specific approval and operator review of the whole project.");
        if (version != new Version(23, 5, 0, 506))
            throw new ProbeException("VBA_SOURCE_BINDING_BUILD_MISMATCH", "The source-based lab binding applies only to build 23.5.0.506.");
        string approvedPath = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), VbaFixture.ApprovedGmsRelativePath);
        if (!string.Equals(ProjectPath, approvedPath, StringComparison.OrdinalIgnoreCase))
            throw new ProbeException("VBA_PROJECT_IDENTITY_MISMATCH", "The source-based lab binding requires the approved saved GMS path.");
        RequireProjectDigest(ProjectSha256);
    }

    internal void RequireProjectDigest(string digest)
    {
        if (!string.Equals(digest, ProjectSha256, StringComparison.OrdinalIgnoreCase) ||
            (AllowSourceVerifiedLabBinding && !string.Equals(digest, VbaFixture.ApprovedGmsHash, StringComparison.OrdinalIgnoreCase)))
            throw new ProbeException("VBA_PROJECT_HASH_MISMATCH", "The GMS digest differs from the approved project.");
    }
}
