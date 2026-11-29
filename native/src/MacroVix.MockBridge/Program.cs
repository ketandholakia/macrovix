using MacroVix.Bridge.Transport;
using System.Text.Json;

const string Installation = "mock-coreldraw";
var generation = 0;
string? sessionId = null;
return await BridgeServer.RunAsync(args, allowMockOnly: true, Dispatch);

DispatchResult Dispatch(string method, JsonElement parameters)
{
    if (method is "system.health" or "corel.discover" or "corel.disconnect" or "corel.capabilities" or
        "mock.fault.crash" or "mock.fault.timeout" or "mock.fault.denied" or "mock.fault.badResult" or
        "mock.fault.dispatchThrow")
    {
        if (parameters.EnumerateObject().Any())
            return new(null, -32602, "Expected empty parameters.");
    }

    return method switch
    {
        "system.health" => new(new
        {
            mode = "mock",
            state = sessionId is null ? "disconnected" : "connected",
            activationAvailable = false
        }),
        "corel.discover" => new(new[] { new { id = Installation, name = "Simulated CorelDRAW", mode = "mock" } }),
        "corel.connect" => Connect(parameters),
        "corel.capabilities" when sessionId is not null => new(new
        {
            installationId = Installation,
            version = "mock",
            capabilities = new[] { new { name = "document.list", status = "unsupported", evidence = "Mock transport only." } }
        }),
        "corel.capabilities" => new(null, -32002, "No active mock session."),
        "corel.disconnect" => Disconnect(),
        // Fault injection exists only in the mock so lifecycle tests can exercise real transport failure.
        "mock.fault.crash" => Crash(),
        "mock.fault.timeout" => Hang(),
        "mock.fault.denied" => new(null, -32006, "Simulated policy denial."),
        // Deliberately returns a payload that breaks the shared result contract; the
        // transport gate must convert it into -32603 instead of forwarding it.
        "mock.fault.badResult" => new(new { mode = "bogus" }),
        // Deliberately throws inside the dispatcher; the transport must answer a
        // correlated UNKNOWN internal error and keep the process alive.
        "mock.fault.dispatchThrow" => throw new InvalidOperationException("Simulated dispatcher fault."),
        _ => new(null, -32601, "Method not found.")
    };
}

static DispatchResult Crash()
{
    Environment.Exit(9);
    return new(null);
}

static DispatchResult Hang()
{
    Thread.Sleep(TimeSpan.FromSeconds(7));
    return new(null, -32007, "Simulated timeout finished after the client deadline.");
}

DispatchResult Connect(JsonElement parameters)
{
    if (parameters.EnumerateObject().Count() != 1 ||
        !parameters.TryGetProperty("installationId", out JsonElement installation) ||
        installation.ValueKind != JsonValueKind.String)
        return new(null, -32602, "Expected installationId.");
    if (installation.GetString() != Installation)
        return new(null, -32003, "Installation is unavailable.");
    if (sessionId is not null)
        return new(null, -32004, "Disconnect the active mock session first.");
    generation = checked(generation + 1);
    sessionId = Guid.NewGuid().ToString("N");
    return new(new { mode = "mock", session = new { id = sessionId, generation } });
}

DispatchResult Disconnect()
{
    sessionId = null;
    return new(new { mode = "mock", state = "disconnected" });
}
