using System.Buffers.Binary;
using System.Security.Cryptography;
using System.Text.Json;
using System.Text.RegularExpressions;
using MacroVix.Protocol;

namespace MacroVix.Bridge.Transport;

public static partial class BridgeServer
{
    private static readonly ProtocolVersion Version = new() { Major = 1, Minor = 0 };
    private const int MaximumFrameBytes = 8 * 1024 * 1024;
    private static readonly JsonSerializerOptions Json = new(JsonSerializerDefaults.Web)
    {
        PropertyNameCaseInsensitive = false,
        AllowDuplicateProperties = false,
        UnmappedMemberHandling = System.Text.Json.Serialization.JsonUnmappedMemberHandling.Disallow
    };

    [GeneratedRegex(@"\Amacrovix-[0-9a-f]{32}\z", RegexOptions.CultureInvariant)]
    private static partial Regex PipeName();

    public static async Task<int> RunAsync(string[] args, bool allowMockOnly, Func<string, JsonElement, DispatchResult> dispatch)
    {
        if (args is not [var name, var rawPid] || !PipeName().IsMatch(name) ||
            !uint.TryParse(rawPid, out uint brokerPid) || brokerPid == 0 || !Console.IsInputRedirected)
            return 2;

        byte[] token = new byte[32];
        try
        {
            using var startup = new CancellationTokenSource(TimeSpan.FromSeconds(15));
            using (Stream secret = Console.OpenStandardInput())
                await secret.ReadExactlyAsync(token, startup.Token);
            using var pipe = LocalPipe.Create(name);
            await pipe.WaitForConnectionAsync(startup.Token);
            if (!LocalPipe.GetNamedPipeClientProcessId(pipe.SafePipeHandle, out uint actualPid) || actualPid != brokerPid)
                return 3;
            if (!await AuthenticateAsync(pipe, brokerPid, token, startup.Token))
                return 3;
            CryptographicOperations.ZeroMemory(token);

            while (true)
            {
                using var deadline = new CancellationTokenSource(TimeSpan.FromMinutes(5));
                byte[]? frame = await ReadFrameAsync(pipe, deadline.Token);
                if (frame is null)
                    return 0;
                await RespondAsync(pipe, frame, dispatch, allowMockOnly, deadline.Token);
            }
        }
        catch (Exception error) when (error is IOException or InvalidDataException or JsonException or OperationCanceledException or
            UnauthorizedAccessException or System.ComponentModel.Win32Exception)
        {
            // Only a bounded category/exit code is exposed; never print secrets or payloads.
            return 4;
        }
        finally { CryptographicOperations.ZeroMemory(token); }
    }

    private static async Task<bool> AuthenticateAsync(Stream stream, uint brokerPid, byte[] token, CancellationToken cancellation)
    {
        byte[]? body = await ReadFrameAsync(stream, cancellation);
        Hello? hello = body is null ? null : JsonSerializer.Deserialize<Hello>(body, Json);
        if (hello?.Version is null || !Decode(hello.Nonce, out byte[] clientNonce))
            return false;
        var negotiated = VersionNegotiation.Negotiate(Version, hello.Version);
        if (negotiated is null)
            return false;
        byte[] serverNonce = RandomNumberGenerator.GetBytes(32);
        using var context = new MemoryStream();
        context.Write("MacroVix pipe authentication v1\0"u8);
        WriteUInt32(context, brokerPid);
        WriteUInt32(context, (uint)Environment.ProcessId);
        context.Write(clientNonce);
        context.Write(serverNonce);
        foreach (ProtocolVersion version in new[] { hello.Version, Version, negotiated })
            WriteUInt32(context, (uint)version.Major | ((uint)version.Minor << 16));
        byte[] transcript = context.ToArray();
        await SendAsync(stream, new
        {
            nonce = Encode(serverNonce),
            version = Version,
            proof = Encode(Proof(token, "server"u8, transcript))
        }, cancellation);
        body = await ReadFrameAsync(stream, cancellation);
        if (body is null || !Decode(JsonSerializer.Deserialize<int[]>(body, Json), out byte[] clientProof)
            || !CryptographicOperations.FixedTimeEquals(clientProof, Proof(token, "client"u8, transcript)))
            return false;
        await SendAsync(stream, Encode(Proof(token, "confirmed"u8, transcript)), cancellation);
        return true;
    }

    private static async Task RespondAsync(Stream stream, byte[] frame, Func<string, JsonElement, DispatchResult> dispatch,
        bool allowMockOnly, CancellationToken cancellation)
    {
        Request? request;
        try { request = JsonSerializer.Deserialize<Request>(frame, Json); }
        catch (JsonException) { request = null; }
        bool identified = request?.Id is { Length: > 0 and <= 128 };
        if (!identified || request is null || request.Jsonrpc != "2.0" ||
            request.Method is not { Length: > 0 and <= 128 } || request.Params.ValueKind != JsonValueKind.Object)
        {
            await SendErrorAsync(stream, identified ? request!.Id : null, -32600, "Invalid request.", cancellation);
            return;
        }
        // Contract gate: canonical method knowledge, mock-only separation and per-method
        // parameter validation all happen before any dispatcher is reached.
        if (!BridgeMethods.IsKnown(request.Method) || (BridgeMethods.IsMockOnly(request.Method) && !allowMockOnly))
        {
            await SendErrorAsync(stream, request.Id, -32601, "Method not found.", cancellation);
            return;
        }
        if (!BridgeMethods.CheckParams(request.Method, request.Params, allowMockOnly))
        {
            await SendErrorAsync(stream, request.Id, -32602, "Invalid parameters.", cancellation);
            return;
        }
        DispatchResult reply;
        try
        {
            reply = dispatch(request.Method, request.Params);
        }
        catch (Exception)
        {
            // The dispatcher threw: a terminal outcome cannot be confirmed, so the
            // correlated error reports UNKNOWN and the process never crashes.
            await SendErrorAsync(stream, request.Id, -32603, "Internal dispatch error.", "UNKNOWN", cancellation);
            return;
        }
        if (reply.Code is int code)
        {
            await SendErrorAsync(stream, request.Id, code, reply.Message!, cancellation);
            return;
        }
        JsonElement value;
        try { value = JsonSerializer.SerializeToElement(reply.Value, Json); }
        catch (JsonException) { value = default; }
        if (value.ValueKind is JsonValueKind.Undefined or JsonValueKind.Null ||
            !BridgeMethods.CheckResult(request.Method, value))
        {
            // A dispatcher payload that breaks the shared contract never reaches the client.
            await SendErrorAsync(stream, request.Id, -32603, "Result violates the method contract.", cancellation);
            return;
        }
        await SendAsync(stream, new
        {
            jsonrpc = "2.0",
            id = request.Id,
            result = new { outcome = "SUCCEEDED", value }
        }, cancellation);
    }

    private static Task SendErrorAsync(Stream stream, string? id, int code, string message, CancellationToken cancellation) =>
        SendErrorAsync(stream, id, code, message, "NOT_DISPATCHED", cancellation);

    private static async Task SendErrorAsync(Stream stream, string? id, int code, string message, string outcome,
        CancellationToken cancellation)
    {
        await SendAsync(stream, new { jsonrpc = "2.0", id, error = new
        {
            code, message, data = new { correlationId = Guid.NewGuid(), retryable = false, outcome }
        } }, cancellation);
    }

    private static async Task<byte[]?> ReadFrameAsync(Stream stream, CancellationToken cancellation)
    {
        var header = new byte[4];
        int count = await stream.ReadAsync(header, cancellation);
        if (count == 0)
            return null;
        await stream.ReadExactlyAsync(header.AsMemory(count), cancellation);
        uint length = BinaryPrimitives.ReadUInt32LittleEndian(header);
        if (length is 0 or > MaximumFrameBytes)
            throw new InvalidDataException("Invalid frame length.");
        var payload = new byte[length];
        await stream.ReadExactlyAsync(payload, cancellation);
        return payload;
    }

    private static async Task SendAsync<T>(Stream stream, T value, CancellationToken cancellation)
    {
        byte[] payload = JsonSerializer.SerializeToUtf8Bytes(value, Json);
        if (payload.Length > MaximumFrameBytes)
            throw new InvalidDataException("Response exceeds frame limit.");
        var header = new byte[4];
        BinaryPrimitives.WriteInt32LittleEndian(header, payload.Length);
        await stream.WriteAsync(header, cancellation);
        await stream.WriteAsync(payload, cancellation);
    }

    private static void WriteUInt32(Stream stream, uint value)
    {
        Span<byte> bytes = stackalloc byte[4];
        BinaryPrimitives.WriteUInt32LittleEndian(bytes, value);
        stream.Write(bytes);
    }

    private static byte[] Proof(byte[] token, ReadOnlySpan<byte> role, byte[] transcript)
    {
        byte[] data = [..role, ..transcript];
        return HMACSHA256.HashData(token, data);
    }

    private static int[] Encode(byte[] source) => Array.ConvertAll(source, value => (int)value);

    private static bool Decode(int[]? source, out byte[] bytes)
    {
        if (source?.Length != 32 || Array.Exists(source, value => value is < 0 or > 255))
        {
            bytes = [];
            return false;
        }
        bytes = Array.ConvertAll(source, value => (byte)value);
        return true;
    }

    private sealed record Hello(int[]? Nonce, ProtocolVersion? Version);
    private sealed record Request(string? Jsonrpc, string? Id, string? Method, JsonElement Params);
}

public sealed record DispatchResult(object? Value, int? Code = null, string? Message = null);
