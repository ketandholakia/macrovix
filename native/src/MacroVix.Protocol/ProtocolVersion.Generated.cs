// Generated from contracts/protocol-version.schema.json; run pnpm generate:protocol.

using System.Text.Json.Serialization;

namespace MacroVix.Protocol;

[JsonUnmappedMemberHandling(JsonUnmappedMemberHandling.Disallow)]
public sealed record ProtocolVersion
{
    [JsonPropertyName("major")]
    public required ushort Major { get; init; }

    [JsonPropertyName("minor")]
    public required ushort Minor { get; init; }
}
