namespace MacroVix.Protocol;

public static class VersionNegotiation
{
    public static ProtocolVersion? Negotiate(ProtocolVersion local, ProtocolVersion peer) =>
        local.Major != peer.Major ? null : new()
        {
            Major = local.Major,
            Minor = Math.Min(local.Minor, peer.Minor)
        };
}
