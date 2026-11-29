using MacroVix.Bridge;
using MacroVix.Bridge.Transport;
using System.Text.Json;

using var dispatcher = new StaDispatcher();
return await BridgeServer.RunAsync(args, allowMockOnly: false, Dispatch);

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
        "corel.connect" => new(null, -32001, "Native attachment is not enabled in this build."),
        _ => new(null, -32601, "Method not found.")
    };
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
