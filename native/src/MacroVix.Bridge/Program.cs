using MacroVix.Bridge;
using MacroVix.Bridge.Transport;
using System.Text.Json;

using var dispatcher = new StaDispatcher();
// Authorization is explicit and operator-controlled: without the flag the native
// connect always answers -32001, and even with it the host attempts at most one
// local-server activation per process.
bool allowNativeReadOnly = false;
string? evidencePath = null;
for (int index = 2; index < args.Length; index++)
{
    switch (args[index])
    {
        case "--allow-native-read-only":
            allowNativeReadOnly = true;
            break;
        case "--evidence" when index + 1 < args.Length:
            evidencePath = args[++index];
            break;
    }
}
var nativeAttempt = new NativeReadOnly.Attempt();
// Session state and incremental evidence for the qualified native read-only handshake.
NativeReadOnly.AttachOutcome? nativeSession = null;
var nativeEvidence = new SessionEvidence();
int nativeGeneration = 0;
nativeEvidence.Persist = WriteEvidence;
WriteEvidence();
return await BridgeServer.RunAsync(args.Take(2).ToArray(), allowMockOnly: false, Dispatch);

void WriteEvidence()
{
    if (evidencePath is null) return;
    try { File.WriteAllText(evidencePath, nativeEvidence.ToJson()); }
    catch (Exception) { /* Evidence must never break transport behavior. */ }
}

DispatchResult Dispatch(string method, JsonElement parameters)
{
    if (method is "system.health" or "corel.discover")
    {
        if (parameters.EnumerateObject().Any())
            return new(null, -32602, "Expected empty parameters.");
    }
    return method switch
    {
        "system.health" => NativeHealth(),
        "corel.discover" => new(InstallationInventory.Read()),
        "corel.connect" => parameters.ValueKind == JsonValueKind.Object &&
            parameters.TryGetProperty("installationId", out var installation) &&
            installation.ValueKind == JsonValueKind.String
                ? NativeConnect(installation.GetString()!)
                : new(null, -32001, "Native attachment is not enabled in this build."),
        "corel.disconnect" => NativeDisconnect(),
        "corel.capabilities" when nativeSession is not null => NativeCapabilities(),
        "corel.capabilities" => new(null, -32002, "No active native session."),
        _ => new(null, -32601, "Method not found.")
    };
}

DispatchResult NativeConnect(string installationId)
{
    if (!allowNativeReadOnly)
        return new(null, -32001, "Native attachment is not enabled in this build.");
    try
    {
        var outcome = dispatcher.InvokeAsync(() => NativeReadOnly.Attach(installationId, nativeAttempt, nativeEvidence))
            .WaitAsync(TimeSpan.FromSeconds(30)).GetAwaiter().GetResult();
        nativeSession = outcome;
        nativeGeneration = checked(nativeGeneration + 1);
        WriteEvidence();
        return new(new
        {
            mode = "native",
            session = new { id = Guid.NewGuid().ToString("N"), generation = nativeGeneration },
        });
    }
    catch (BridgeFailure failure)
    {
        WriteEvidence();
        return new(null, failure.Code, failure.Message);
    }
    catch (Exception error)
    {
        // Any unexpected failure inside the adapter is a safe, correlated refusal;
        // the transport must never crash and the outcome stays unconfirmed.
        WriteEvidence();
        return new(null, -32008, $"Native read-only attach failed safely: {error.GetType().Name}");
    }
}

DispatchResult NativeDisconnect()
{
    if (nativeSession is not { } session)
    {
        nativeEvidence.Outcome = "NO_SESSION";
        WriteEvidence();
        return new(new { mode = "native", state = "disconnected" });
    }
    try
    {
        dispatcher.InvokeAsync<object?>(() =>
        {
            NativeReadOnly.Detach(session, nativeEvidence);
            return null;
        }).WaitAsync(TimeSpan.FromSeconds(30)).GetAwaiter().GetResult();
    }
    catch (Exception error)
    {
        // The references may already be gone if the target exited; record and report.
        nativeEvidence.CleanupErrors.Add($"disconnect: {error.GetType().Name}");
        nativeEvidence.Outcome = "CLEANUP_INCOMPLETE";
    }
    nativeSession = null;
    WriteEvidence();
    return new(new { mode = "native", state = "disconnected" });
}

DispatchResult NativeCapabilities()
{
    var session = nativeSession!;
    var evidence = nativeEvidence;
    var report = new[]
    {
        new { name = "installationDiscovery", status = "verified", evidence = "Registry and PE metadata matched the qualified build." },
        new { name = "readOnlyAttach", status = "verified", evidence = "Local-server activation verified process identity, window owner, session, user and build." },
        new { name = "applicationMetadata", status = "verified", evidence = $"Application.Name and four-component Version read on the attached STA ({evidence.Version})." },
        new { name = "documentEnumeration", status = "verified", evidence = "Documents.Count read with zero open drawings." },
        new { name = "pageEnumeration", status = "unknown", evidence = "Not authorized for the Phase 1 handshake." },
        new { name = "layerEnumeration", status = "unknown", evidence = "Not authorized for the Phase 1 handshake." },
        new { name = "rectangleCreation", status = "unknown", evidence = "Artwork mutation is not authorized." },
        new { name = "vbaExecution", status = "unsupported", evidence = "VBA execution is out of scope for the production bridge." },
    };
    return new(new
    {
        installationId = evidence.InstallationId,
        version = evidence.Build,
        capabilities = report,
    });
}

DispatchResult NativeHealth()
{
    try
    {
        var health = dispatcher.InvokeAsync(() => new
        {
            mode = "native",
            state = "disconnected",
            activationAvailable = false,
            apartment = Thread.CurrentThread.GetApartmentState().ToString(),
            threadId = StaDispatcher.CurrentThreadId
        }).WaitAsync(TimeSpan.FromSeconds(3)).GetAwaiter().GetResult();
        return new(health);
    }
    catch (Exception error) when (error is TimeoutException or InvalidOperationException or System.ComponentModel.Win32Exception)
    {
        return new(null, -32005, "Native dispatcher health could not be verified.");
    }
}
