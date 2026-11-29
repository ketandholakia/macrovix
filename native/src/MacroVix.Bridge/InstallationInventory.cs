using System.Diagnostics;
using System.Reflection.PortableExecutable;
using System.Text.RegularExpressions;
using Microsoft.Win32;

namespace MacroVix.Bridge;

internal static partial class InstallationInventory
{
    [GeneratedRegex(@"\ACorelDRAW\.Application\.[1-9][0-9]{0,2}\z", RegexOptions.CultureInvariant | RegexOptions.IgnoreCase)]
    private static partial Regex VersionedProgId();

    internal static InstallationReport[] Read()
    {
        using var classes = RegistryKey.OpenBaseKey(RegistryHive.ClassesRoot, RegistryView.Registry64);
        var installations = new List<InstallationReport>();
        foreach (string progId in classes.GetSubKeyNames().Where(name => VersionedProgId().IsMatch(name)).Order(StringComparer.Ordinal))
        {
            try
            {
                using var registration = classes.OpenSubKey($@"{progId}\CLSID");
                if (!Guid.TryParse(registration?.GetValue(null) as string, out Guid clsid))
                    continue;
                using var server = classes.OpenSubKey($@"CLSID\{clsid:B}\LocalServer32");
                if (server?.GetValue(null) is not string command || ExecutablePath(command) is not string executable)
                    continue;
                using var file = File.OpenRead(executable);
                using var image = new PEReader(file);
                if (image.PEHeaders.CoffHeader.Machine != Machine.Amd64)
                    continue;
                var info = FileVersionInfo.GetVersionInfo(executable);
                string build = new Version(info.ProductMajorPart, info.ProductMinorPart, info.ProductBuildPart, info.ProductPrivatePart).ToString(4);
                installations.Add(new(progId, build, "x64", "extracted", "Registry and PE metadata only."));
            }
            catch (Exception error) when (error is IOException or UnauthorizedAccessException or BadImageFormatException)
            {
                // A stale or unverifiable registration does not become a native target.
            }
        }
        return installations.ToArray();
    }

    private static string? ExecutablePath(string command)
    {
        // Inspect a registered local path only. Do not shell-parse or execute any arguments.
        command = command.TrimStart();
        if (!command.StartsWith('"'))
            return null;
        int end = command.IndexOf('"', 1);
        if (end <= 1)
            return null;
        string path = command[1..end];
        if (path.Length < 4 || !char.IsAsciiLetter(path[0]) || path[1] != ':' || path[2] != '\\' ||
            !Path.IsPathFullyQualified(path) || !string.Equals(Path.GetFileName(path), "CorelDRW.exe", StringComparison.OrdinalIgnoreCase))
            return null;
        return path;
    }
}

internal sealed record InstallationReport(string Id, string Build, string Architecture, string Status, string Evidence);
