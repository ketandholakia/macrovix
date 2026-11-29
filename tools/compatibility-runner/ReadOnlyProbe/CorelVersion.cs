namespace MacroVix.Feasibility;

internal sealed record CorelVersionEvidence(string? Raw, string? Normalized, string Expected);

internal static class CorelVersion
{
    internal static Version? Parse(string? raw)
    {
        const string prefix = "Version ";
        if (raw is null)
            return null;
        string value = raw.Trim();
        if (value.StartsWith(prefix, StringComparison.OrdinalIgnoreCase))
            value = value[prefix.Length..];

        string[] components = value.Split('.');
        if (components.Length != 4 || components.Any(part => part.Length == 0 || !part.All(char.IsAsciiDigit)))
            return null;
        return Version.TryParse(value, out Version? version) ? version : null;
    }

    internal static Version RequireExpected(string? raw, Version expected, Action<CorelVersionEvidence> record)
    {
        Version? parsed = Parse(raw);
        record(new(raw, parsed?.ToString(4), expected.ToString(4)));
        if (parsed is null)
            throw new ProbeException("INVALID_APPLICATION_VERSION", "The application did not report a supported four-component version.");
        if (parsed != expected)
            throw new ProbeException("CONNECTED_VERSION_MISMATCH", "The application-reported build differs from the expected build.");
        return parsed;
    }
}
