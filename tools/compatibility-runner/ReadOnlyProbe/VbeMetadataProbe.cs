using System.Reflection;
using System.Runtime.InteropServices;
using Corel.Interop.VGCore;

namespace MacroVix.Feasibility;

internal static class VbeMetadataProbe
{
    internal static void Read(IVGApplication app, string labPath, ComCleanupEvidence cleanup, Action<string, object> evidence)
    {
        var result = new VbeMetadataEvidence();
        evidence("VbeMetadata", result);
        using var vbe = cleanup.Own(RequireDispatch(ComJournal.Invoke("Application.VBE", ComOperation.Unclassified,
            () => app.VBE)), "vbe");
        result.Version = Get<string>(vbe.Value, "VBE", "Version");
        using var projects = cleanup.Own(GetDispatch(vbe.Value, "VBE", "VBProjects"), "vb-projects");
        using var project = cleanup.Own(GetItem(projects.Value, "VBProjects", VbaFixture.Project), "vb-lab-project");
        string name = Get<string>(project.Value, "VBProject", "Name");
        string path = Get<string>(project.Value, "VBProject", "FileName");
        int protection = Get<int>(project.Value, "VBProject", "Protection");
        bool saved = Get<bool>(project.Value, "VBProject", "Saved");
        result.ProjectChecks = new(name == VbaFixture.Project, !string.IsNullOrEmpty(path),
            string.Equals(path, labPath, StringComparison.OrdinalIgnoreCase), protection, saved);
        RequireProject(name, path, protection, saved, labPath);
        result.LabProjectVerified = true;
        using var components = cleanup.Own(GetDispatch(project.Value, "VBProject", "VBComponents"), "vb-components");
        int count = Get<int>(components.Value, "VBComponents", "Count");
        if (count is < 0 or > 32)
            throw new ProbeException("VBE_COMPONENT_LIMIT", "Unexpected number of lab project components.");
        for (int i = 1; i <= count; i++)
        {
            using var component = cleanup.Own(GetItem(components.Value, "VBComponents", i), "vb-component");
            string componentName = Get<string>(component.Value, "VBComponent", "Name");
            int type = Get<int>(component.Value, "VBComponent", "Type");
            result.Components.Add(new(componentName, type));
            if (componentName != VbaFixture.Module || type != 1) // vbext_ct_StdModule
                continue;
            using var module = cleanup.Own(GetDispatch(component.Value, "VBComponent", "CodeModule"), "vb-code-module");
            result.FixtureLineCount = Get<int>(module.Value, "CodeModule", "CountOfLines");
            result.FixtureProcedureBodyLine = Get<int>(module.Value, "CodeModule", "ProcBodyLine", VbaFixture.Procedure, 0); // vbext_pk_Proc
        }
        if (Get<int>(components.Value, "VBComponents", "Count") != count)
            throw new ProbeException("VBE_COMPONENTS_CHANGED", "The lab component inventory changed while reading metadata.");
    }

    internal static void RequireProject(string name, string path, int protection, bool saved, string labPath)
    {
        if (name != VbaFixture.Project || !string.Equals(path, labPath, StringComparison.OrdinalIgnoreCase) ||
            protection != 0 || !saved) // vbext_pp_none
            throw new ProbeException("VBE_PROJECT_UNVERIFIED", "VBIDE did not identify the saved, unprotected lab project.");
    }

    private static object GetDispatch(object target, string owner, string member) =>
        RequireDispatch(Get<object>(target, owner, member));

    // The installed VBIDE type library declares collection Item as INVOKE_FUNC.
    private static object GetItem(object target, string owner, object index) =>
        RequireDispatch(ReadMember<object>(target, owner, "Item", BindingFlags.InvokeMethod, [index]));

    private static object RequireDispatch(object? value) => value is not null && Marshal.IsComObject(value)
        ? value
        : throw new ProbeException("VBE_DISPATCH_UNAVAILABLE", "The expected VBIDE object was unavailable.");

    private static T Get<T>(object target, string owner, string member, params object[] arguments) =>
        ReadMember<T>(target, owner, member, BindingFlags.GetProperty, arguments);

    private static T ReadMember<T>(object target, string owner, string member, BindingFlags invocation, object[] arguments) =>
        ComJournal.Read($"{owner}.{member}", () =>
            (T)target.GetType().InvokeMember(member, invocation | BindingFlags.DoNotWrapExceptions,
                null, target, arguments)!);
}

internal sealed record VbeComponentEvidence(string Name, int Type);
internal sealed record VbeProjectChecks(bool NameMatches, bool FileNamePresent, bool PathMatches, int Protection, bool Saved);

internal sealed class VbeMetadataEvidence
{
    public string? Version { get; set; }
    public bool LabProjectVerified { get; set; }
    public VbeProjectChecks? ProjectChecks { get; set; }
    public List<VbeComponentEvidence> Components { get; } = [];
    public int? FixtureLineCount { get; set; }
    public int? FixtureProcedureBodyLine { get; set; }
}
