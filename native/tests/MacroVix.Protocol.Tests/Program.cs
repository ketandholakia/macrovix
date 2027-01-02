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

// Workbench contract fixtures: identical accept/deny verdicts to TypeScript and Rust.
using var workbenchFixtures = JsonDocument.Parse(File.ReadAllText(Path.Combine(baseDirectory, "workbench.json")));
foreach (var group in new[] { "types", "objects", "unknown" })
{
    foreach (JsonElement fixture in workbenchFixtures.RootElement.GetProperty(group).EnumerateArray())
    {
        var type = fixture.GetProperty("type").GetString()
            ?? throw new InvalidOperationException("Fixture type is not a string.");
        var accepted = WorkbenchTypes.Check(type, fixture.GetProperty("value").Clone());
        if (accepted != fixture.GetProperty("accept").GetBoolean())
            throw new InvalidOperationException($"Unexpected C# workbench result: {fixture}");
    }
}

if (!WorkbenchTypes.IsKnown("RelativePath") || WorkbenchTypes.IsKnown("UnknownType") ||
    WorkbenchProtocol.Major != 1 || WorkbenchProtocol.Minor != 0)
    throw new InvalidOperationException("Unexpected workbench type registry state.");

using var visualFixtures = JsonDocument.Parse(File.ReadAllText(Path.Combine(baseDirectory, "visual.json")));
foreach (var group in new[] { "types", "objects", "unknown" })
{
    foreach (JsonElement fixture in visualFixtures.RootElement.GetProperty(group).EnumerateArray())
    {
        var type = fixture.GetProperty("type").GetString()
            ?? throw new InvalidOperationException("Fixture type is not a string.");
        var accepted = VisualTypes.Check(type, fixture.GetProperty("value").Clone());
        if (accepted != fixture.GetProperty("accept").GetBoolean())
            throw new InvalidOperationException($"Unexpected C# visual result: {fixture}");
    }
}

if (!VisualTypes.IsKnown("FormValidateRequest") || VisualTypes.IsKnown("UnknownVisualType") ||
    VisualProtocol.Major != 1 || VisualProtocol.Minor != 0)
    throw new InvalidOperationException("Unexpected visual type registry state.");

using var execFixtures = JsonDocument.Parse(File.ReadAllText(Path.Combine(baseDirectory, "execution.json")));
foreach (var group in new[] { "types", "objects", "unknown" })
{
    foreach (JsonElement fixture in execFixtures.RootElement.GetProperty(group).EnumerateArray())
    {
        var type = fixture.GetProperty("type").GetString()
            ?? throw new InvalidOperationException("Fixture type is not a string.");
        var accepted = ExecutionTypes.Check(type, fixture.GetProperty("value").Clone());
        if (accepted != fixture.GetProperty("accept").GetBoolean())
            throw new InvalidOperationException($"Unexpected C# execution result: {fixture}");
    }
}

if (!ExecutionTypes.IsKnown("ExecutionRequest") || ExecutionTypes.IsKnown("UnknownExecutionType") ||
    ExecutionProtocol.Major != 1 || ExecutionProtocol.Minor != 0)
    throw new InvalidOperationException("Unexpected execution type registry state.");

// AI contract fixtures: identical accept/deny verdicts to TypeScript and Rust.
using var aiFixtures = JsonDocument.Parse(File.ReadAllText(Path.Combine(baseDirectory, "ai.json")));
foreach (var group in new[] { "types", "objects", "unknown" })
{
    foreach (JsonElement fixture in aiFixtures.RootElement.GetProperty(group).EnumerateArray())
    {
        var type = fixture.GetProperty("type").GetString()
            ?? throw new InvalidOperationException("Fixture type is not a string.");
        var accepted = AiTypes.Check(type, fixture.GetProperty("value").Clone());
        if (accepted != fixture.GetProperty("accept").GetBoolean())
            throw new InvalidOperationException($"Unexpected C# ai result: {fixture}");
    }
}

if (!AiTypes.IsKnown("AiDiffProposal") || AiTypes.IsKnown("UnknownAiType") ||
    AiProtocol.Major != 1 || AiProtocol.Minor != 0)
    throw new InvalidOperationException("Unexpected ai type registry state.");

// Package, lockfile and extension fixtures: identical accept/deny verdicts.
using var packageFixtures = JsonDocument.Parse(File.ReadAllText(Path.Combine(baseDirectory, "package.json")));
foreach (var group in new[] { "types", "objects", "unknown" })
{
    foreach (JsonElement fixture in packageFixtures.RootElement.GetProperty(group).EnumerateArray())
    {
        var type = fixture.GetProperty("type").GetString()
            ?? throw new InvalidOperationException("Fixture type is not a string.");
        var accepted = PackageTypes.Check(type, fixture.GetProperty("value").Clone());
        if (accepted != fixture.GetProperty("accept").GetBoolean())
            throw new InvalidOperationException($"Unexpected C# package result: {fixture}");
    }
}

Console.WriteLine("PASS C# shared protocol, bridge-method, workbench, visual, execution, ai and package fixtures.");
