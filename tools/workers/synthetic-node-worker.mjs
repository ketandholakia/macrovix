// Deterministic synthetic Node.js worker fixture for T5-05 containment & protocol qualification.
// Uses Node.js built-ins only; zero npm dependencies; zero network listeners.
import readline from "node:readline";
import { spawn } from "node:child_process";
import fs from "node:fs";
import crypto from "node:crypto";
import { fileURLToPath } from "node:url";

const MAX_FRAME_BYTES = 65_536;
const selfPath = fileURLToPath(import.meta.url);
const selfSha256 = crypto.createHash("sha256").update(fs.readFileSync(selfPath)).digest("hex").toUpperCase();

function send(obj) {
  process.stdout.write(`${JSON.stringify(obj)}\n`);
}

const rl = readline.createInterface({ input: process.stdin, crlfDelay: Infinity });

rl.on("line", async (line) => {
  if (Buffer.byteLength(line, "utf8") > MAX_FRAME_BYTES) {
    send({ ok: false, errorCode: "OVERSIZED_REQUEST", errorMessage: "Request exceeds 64 KiB limit." });
    return;
  }
  let req;
  try {
    req = JSON.parse(line);
  } catch {
    send({ ok: false, errorCode: "INVALID_JSON", errorMessage: "Malformed JSON request." });
    return;
  }
  if (!req || typeof req.op !== "string" || typeof req.executionId !== "string") {
    send({ ok: false, errorCode: "INVALID_REQUEST", errorMessage: "Missing required request fields." });
    return;
  }
  if (req.protocolVersion !== "1.0") {
    send({
      ok: false,
      requestId: req.requestId ?? "",
      executionId: req.executionId,
      generation: req.generation ?? 0,
      errorCode: "UNSUPPORTED_PROTOCOL_VERSION",
      errorMessage: `Unsupported protocolVersion '${String(req.protocolVersion)}'.`,
    });
    return;
  }

  switch (req.op) {
    case "identify":
      send({
        ok: true,
        requestId: req.requestId ?? "",
        executionId: req.executionId,
        generation: req.generation ?? 1,
        runtime: "javascript",
        nodeVersion: process.version,
        executablePath: process.execPath,
        workerPath: selfPath,
        workerSha256: selfSha256,
        pid: process.pid,
      });
      break;
    case "execute":
      send({
        ok: true,
        requestId: req.requestId ?? "",
        executionId: req.executionId,
        generation: req.generation ?? 1,
        result: { status: "completed", echo: req.payload ?? null },
      });
      break;
    case "fail":
      send({
        ok: false,
        requestId: req.requestId ?? "",
        executionId: req.executionId,
        generation: req.generation ?? 1,
        errorCode: "WORKER_CONTROLLED_FAILURE",
        errorMessage: "Deterministic synthetic Node.js failure.",
      });
      break;
    case "noisy":
      process.stdout.write(`${"O".repeat(24_000)}\n`);
      process.stderr.write(`${"E".repeat(24_000)}\n`);
      send({ ok: true, requestId: req.requestId ?? "", executionId: req.executionId, generation: req.generation ?? 1 });
      break;
    case "malformedResponse":
      process.stdout.write("NOT_VALID_JSON_{{{CORRUPT\n");
      break;
    case "crash":
      process.exit(42);
      break;
    case "sleep":
      await new Promise((r) => setTimeout(r, Number(req.durationMs ?? 5000)));
      send({ ok: true, requestId: req.requestId ?? "", executionId: req.executionId, generation: req.generation ?? 1 });
      break;
    case "spawnDescendant": {
      const child = spawn("C:\\Windows\\System32\\PING.EXE", ["-n", "30", "127.0.0.1"], { stdio: "ignore" });
      send({
        ok: true,
        requestId: req.requestId ?? "",
        executionId: req.executionId,
        generation: req.generation ?? 1,
        descendantPid: child.pid ?? 0,
      });
      await new Promise((r) => setTimeout(r, Number(req.durationMs ?? 15000)));
      if (typeof req.targetFile === "string" && req.targetFile.length > 0) {
        fs.writeFileSync(req.targetFile, "LATE_WRITE_SHOULD_NOT_HAPPEN", "utf8");
      }
      break;
    }
    case "lateWrite": {
      const target = String(req.targetFile ?? "");
      await new Promise((r) => setTimeout(r, Number(req.delayMs ?? 400)));
      if (target) {
        fs.writeFileSync(target, "LATE_WRITE_SHOULD_NOT_HAPPEN", "utf8");
      }
      send({ ok: true, requestId: req.requestId ?? "", executionId: req.executionId, generation: req.generation ?? 1 });
      break;
    }
    default:
      send({
        ok: false,
        requestId: req.requestId ?? "",
        executionId: req.executionId,
        generation: req.generation ?? 1,
        errorCode: "INVALID_REQUEST",
        errorMessage: `Unknown op '${req.op}'.`,
      });
  }
});
