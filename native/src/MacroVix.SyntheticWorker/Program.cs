using System.Diagnostics;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Text;
using System.Text.Json;
using System.Text.Json.Nodes;

const int MaxFrameBytes = 65_536;

static string Sha256Hex(string path)
{
    if (string.IsNullOrEmpty(path) || !File.Exists(path)) return string.Empty;
    using var stream = File.OpenRead(path);
    return Convert.ToHexString(SHA256.HashData(stream));
}

static void Send(object payload)
{
    Console.Out.WriteLine(JsonSerializer.Serialize(payload));
    Console.Out.Flush();
}

while (Console.In.ReadLine() is { } line)
{
    if (Encoding.UTF8.GetByteCount(line) > MaxFrameBytes)
    {
        Send(new { ok = false, errorCode = "OVERSIZED_REQUEST", errorMessage = "Request exceeds 64 KiB limit." });
        continue;
    }

    JsonNode? node;
    try
    {
        node = JsonNode.Parse(line);
    }
    catch
    {
        Send(new { ok = false, errorCode = "INVALID_JSON", errorMessage = "Malformed JSON request." });
        continue;
    }

    var op = node?["op"]?.GetValue<string>();
    var execId = node?["executionId"]?.GetValue<string>();
    var reqId = node?["requestId"]?.GetValue<string>() ?? string.Empty;
    var gen = node?["generation"]?.GetValue<long>() ?? 0;
    var proto = node?["protocolVersion"]?.GetValue<string>();

    if (string.IsNullOrEmpty(op) || string.IsNullOrEmpty(execId))
    {
        Send(new { ok = false, errorCode = "INVALID_REQUEST", errorMessage = "Missing required request fields." });
        continue;
    }

    if (proto != "1.0")
    {
        Send(new
        {
            ok = false,
            requestId = reqId,
            executionId = execId,
            generation = gen,
            errorCode = "UNSUPPORTED_PROTOCOL_VERSION",
            errorMessage = $"Unsupported protocolVersion '{proto}'."
        });
        continue;
    }

    switch (op)
    {
        case "identify":
        {
            var coreLoc = typeof(object).Assembly.Location;
            var entryLoc = Assembly.GetEntryAssembly()?.Location ?? string.Empty;
            Send(new
            {
                ok = true,
                requestId = reqId,
                executionId = execId,
                generation = gen,
                runtime = "dotnet",
                frameworkDescription = RuntimeInformation.FrameworkDescription,
                executablePath = Environment.ProcessPath ?? string.Empty,
                coreAssemblyPath = coreLoc,
                coreAssemblySha256 = Sha256Hex(coreLoc),
                workerAssemblyPath = entryLoc,
                workerAssemblySha256 = Sha256Hex(entryLoc),
                pid = Environment.ProcessId
            });
            break;
        }
        case "execute":
            Send(new
            {
                ok = true,
                requestId = reqId,
                executionId = execId,
                generation = gen,
                result = new { status = "completed", echo = node?["payload"] }
            });
            break;
        case "fail":
            Send(new
            {
                ok = false,
                requestId = reqId,
                executionId = execId,
                generation = gen,
                errorCode = "WORKER_CONTROLLED_FAILURE",
                errorMessage = "Deterministic synthetic .NET failure."
            });
            break;
        case "noisy":
            Console.Out.WriteLine(new string('O', 24_000));
            Console.Error.WriteLine(new string('E', 24_000));
            Console.Error.Flush();
            Send(new { ok = true, requestId = reqId, executionId = execId, generation = gen });
            break;
        case "malformedResponse":
            Console.Out.WriteLine("NOT_VALID_JSON_{{{CORRUPT");
            Console.Out.Flush();
            break;
        case "crash":
            Environment.Exit(42);
            break;
        case "sleep":
        {
            var ms = node?["durationMs"]?.GetValue<int>() ?? 5000;
            Thread.Sleep(ms);
            Send(new { ok = true, requestId = reqId, executionId = execId, generation = gen });
            break;
        }
        case "spawnDescendant":
        {
            var psi = new ProcessStartInfo(@"C:\Windows\System32\PING.EXE", "-n 30 127.0.0.1")
            {
                UseShellExecute = false,
                CreateNoWindow = true,
            };
            var child = Process.Start(psi);
            Send(new
            {
                ok = true,
                requestId = reqId,
                executionId = execId,
                generation = gen,
                descendantPid = child?.Id ?? 0
            });
            var ms = node?["durationMs"]?.GetValue<int>() ?? 15_000;
            Thread.Sleep(ms);
            var target = node?["targetFile"]?.GetValue<string>() ?? string.Empty;
            if (!string.IsNullOrEmpty(target))
            {
                File.WriteAllText(target, "LATE_WRITE_SHOULD_NOT_HAPPEN");
            }
            break;
        }
        case "lateWrite":
        {
            var target = node?["targetFile"]?.GetValue<string>() ?? string.Empty;
            var ms = node?["durationMs"]?.GetValue<int>() ?? 400;
            Thread.Sleep(ms);
            if (!string.IsNullOrEmpty(target))
            {
                File.WriteAllText(target, "LATE_WRITE_SHOULD_NOT_HAPPEN");
            }
            Send(new { ok = true, requestId = reqId, executionId = execId, generation = gen });
            break;
        }
        default:
            Send(new
            {
                ok = false,
                requestId = reqId,
                executionId = execId,
                generation = gen,
                errorCode = "INVALID_REQUEST",
                errorMessage = $"Unknown op '{op}'."
            });
            break;
    }
}
