// Read-only recorder of which Studio / watchdog images run and of the durable
// build rows. Usage: node monitor.mjs <studio.sqlite3> <outputDir> <stopFile>
// Writes <outputDir>/monitor_summary.json when <stopFile> appears.
import { spawn } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, readFileSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import path from "node:path";
import { createInterface } from "node:readline";
import { DatabaseSync } from "node:sqlite";

const [dbPath, outputDirectory, stopFile] = process.argv.slice(2);
if (!dbPath || !outputDirectory || !stopFile) {
  console.error("Usage: node monitor.mjs <studio.sqlite3> <outputDir> <stopFile>");
  process.exit(2);
}
await mkdir(outputDirectory, { recursive: true });

// One long-lived shell: starting one per poll would miss short-lived watchdogs.
const poll = `
$filter = "Name='macrovix-studio.exe' OR Name='macrovix-job-watchdog.exe'"
while ($true) {
  foreach ($p in Get-CimInstance Win32_Process -Filter $filter) {
    [pscustomobject]@{ name = $p.Name; pid = $p.ProcessId; parentPid = $p.ParentProcessId
      executablePath = $p.ExecutablePath; created = $p.CreationDate.ToUniversalTime().ToString('o') } |
      ConvertTo-Json -Compress
  }
  Start-Sleep -Milliseconds 200
}`;
const shell = spawn("pwsh", ["-NoProfile", "-NonInteractive", "-Command", poll], { stdio: ["ignore", "pipe", "inherit"] });

const processes = new Map();
createInterface({ input: shell.stdout }).on("line", (line) => {
  let entry;
  try {
    entry = JSON.parse(line);
  } catch {
    return;
  }
  const key = `${entry.pid}:${entry.created}`;
  if (processes.has(key)) return;
  let sha256 = null;
  try {
    sha256 = createHash("sha256").update(readFileSync(entry.executablePath)).digest("hex").toUpperCase();
  } catch {
    // The image was already removed (a disposable negative-test copy).
  }
  processes.set(key, { ...entry, sha256 });
  console.log(`${entry.name} pid ${entry.pid} ${entry.executablePath}`);
});

let durable = null;
function readRows() {
  if (!existsSync(dbPath)) return;
  try {
    const db = new DatabaseSync(dbPath, { timeout: 500 });
    try {
      db.exec("PRAGMA query_only = ON;");
      const all = (sql) => db.prepare(sql).all();
      durable = {
        buildRuns: all("SELECT build_id, lifecycle, recovery_required, error_message FROM build_runs"),
        quiescence: all("SELECT build_id, step, evidence_source, active_processes FROM build_watchdog_quiescence"),
        resolutions: all("SELECT build_id, evidence_kind, containment_mechanism FROM build_recovery_resolutions"),
      };
    } finally {
      db.close();
    }
  } catch {
    // Locked or not yet migrated: keep the last good snapshot.
  }
}

const timer = setInterval(async () => {
  readRows();
  const shellExited = shell.exitCode !== null;
  if (!existsSync(stopFile) && !shellExited) return;
  clearInterval(timer);
  shell.kill();
  await writeFile(
    path.join(outputDirectory, "monitor_summary.json"),
    JSON.stringify({ processes: [...processes.values()], durable }, null, 2),
  );
  if (shellExited) {
    console.error("The process poller exited early; the record is incomplete.");
    process.exitCode = 1;
  }
}, 500);
