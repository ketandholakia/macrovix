using System.Text.Json;
using MacroVix.Protocol;

var baseDirectory = AppContext.BaseDirectory;

using var fixtures = JsonDocument.Parse(File.ReadAllText(Path.Combine(baseDirectory, "protocol-version.json")));
foreach (var (key, expected) in new[] { ("valid", true), ("invalid", false) })
{
    foreach (JsonElement fixture in fixtures.RootElement.GetProperty(key).EnumerateArray())
    {
        bool valid;
        try
        {
            valid = fixture.Deserialize<ProtocolVersion>() is not null;
        }
        catch (JsonException)
        {
            valid = false;
        }
        if (valid != expected)
            throw new InvalidOperationException($"Unexpected C# validation result: {fixture}");
    }
}

var local = new ProtocolVersion { Major = 1, Minor = 3 };
var peer = new ProtocolVersion { Major = 1, Minor = 2 };
if (VersionNegotiation.Negotiate(local, peer) != peer ||
    VersionNegotiation.Negotiate(peer, local) != peer ||
    VersionNegotiation.Negotiate(local, peer with { Major = 2 }) is not null)
    throw new InvalidOperationException("Unexpected version negotiation result.");

using var bridgeFixtures = JsonDocument.Parse(File.ReadAllText(Path.Combine(baseDirectory, "bridge-methods.json")));
foreach (JsonElement fixture in bridgeFixtures.RootElement.GetProperty("params").EnumerateArray())
{
    var method = fixture.GetProperty("method").GetString()
        ?? throw new InvalidOperationException("Fixture method is not a string.");
    var allowMockOnly = fixture.TryGetProperty("allowMockOnly", out var mockFlag) && mockFlag.GetBoolean();
    var accepted = BridgeMethods.CheckParams(method, fixture.GetProperty("value"), allowMockOnly);
    if (accepted != fixture.GetProperty("accept").GetBoolean())
        throw new InvalidOperationException($"Unexpected C# params result: {fixture}");
}
foreach (JsonElement fixture in bridgeFixtures.RootElement.GetProperty("results").EnumerateArray())
{
    var method = fixture.GetProperty("method").GetString()
        ?? throw new InvalidOperationException("Fixture method is not a string.");
    var accepted = BridgeMethods.CheckResult(method, fixture.GetProperty("value"));
    if (accepted != fixture.GetProperty("accept").GetBoolean())
        throw new InvalidOperationException($"Unexpected C# result result: {fixture}");
}

if (!BridgeMethods.IsKnown("corel.connect") ||
    BridgeMethods.IsMockOnly("corel.connect") ||
    !BridgeMethods.IsMockOnly("mock.fault.crash") ||
    BridgeMethods.IsKnown("mock.fault.unknown") ||
    BridgeMethods.CheckParams("mock.fault.crash", JsonDocument.Parse("{}").RootElement, false) ||
    !BridgeMethods.CheckParams("mock.fault.crash", JsonDocument.Parse("{}").RootElement, true))
    throw new InvalidOperationException("Unexpected mock-only method separation.");

if (BridgeProtocol.Major != 1 || BridgeProtocol.Minor != 0)
    throw new InvalidOperationException("Unexpected generated bridge protocol version.");

Console.WriteLine("PASS C# shared protocol and bridge-method fixtures.");
