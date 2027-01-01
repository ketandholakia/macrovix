// Real-window acceptance for Stage F1-C3 (Recovery UI) & F1-C4 (Full Desktop Crash/Restart).
// Exercises the real Tauri desktop executable with disposable state and WebView2 profile.
import { chromium } from "playwright";
import { spawn, execFileSync } from "node:child_process";
import { once } from "node:events";
import { mkdtemp, mkdir, rm, writeFile, readdir } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { DatabaseSync } from "node:sqlite";
import { fileURLToPath } from "node:url";
import {
  assertActiveWitnessForCrash,
  createInFlightBuildTracker,
  jsonStringifyWithBigInt,
  parseExactPid,
  runWithStrictExitCode,
} from "./stage-f1-recovery-harness.mjs";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "..", "..");
const executable = process.env.MACROVIX_STUDIO_EXE || path.join(root, "target", "debug", "macrovix-studio.exe");
const grantHelper = path.join(root, "target", "debug", "examples", "issue_local_grant.exe");
const stateRoot = path.join(process.env.LOCALAPPDATA ?? tmpdir(), "Temp", "macrovix-e2e");
const shotDir = path.join(root, "smoke-artifacts");
await mkdir(stateRoot, { recursive: true });
await mkdir(shotDir, { recursive: true });

let passed = 0;
function assertCheck(cond, message) {
  if (!cond) throw new Error(`FAIL: ${message}`);
  passed += 1;
  console.log(`PASS [${passed}] ${message}`);
}

function isPidAlive(pid) {
  try {
    process.kill(pid, 0);
    return true;
  } catch (err) {
    return err?.code === "EPERM";
  }
}

function buildControlledLongCompilerSource() {
  // Reuses the controlled 60,000-class compiler workload from Rust F1 deadline tests:
  // pure C# source under the 64 MiB limit, zero MSBuild targets, zero assembly execution.
  const lines = ['System.Console.WriteLine("NEVER_EXECUTED");'];
  for (let i = 0; i < 60_000; i += 1) {
    lines.push(`public class C${i} { public int Value { get; set; } }`);
  }
  return `${lines.join("\n")}\n`;
}

function openQueryOnlySqlite(dbPath) {
  // Opening without `{ readOnly: true }` allows SQLite to attach to WAL `-shm`,
  // while `PRAGMA query_only = ON` enforces strict read-only queries.
  const db = new DatabaseSync(dbPath, { timeout: 1000 });
  db.exec("PRAGMA query_only = ON;");
  return db;
}

async function captureWitnessDiagnostics(dbPath, buildId, tracker, startedAt, pollCount, lastDbError) {
  const report = {
    capturedAtUtc: new Date().toISOString(),
    dbPath,
    buildId,
    elapsedMs: Date.now() - startedAt,
    pollCount,
    lastDbError: lastDbError ? String(lastDbError?.message ?? lastDbError) : null,
    trackerState: {
      intentionalTerminationInFlight: tracker.intentionalTerminationInFlight,
      interruptedByIntentionalCrash: tracker.interruptedByIntentionalCrash,
      prematureCompletion: tracker.prematureCompletion,
      unexpectedError: tracker.unexpectedError ? String(tracker.unexpectedError?.message ?? tracker.unexpectedError) : null,
    },
    buildRun: null,
    witnesses: [],
    distinctSteps: [],
  };

  try {
    const db = openQueryOnlySqlite(dbPath);
    try {
      const runStmt = db.prepare(
        "SELECT build_id, assembly_name, target_framework, staging_dir_name, lifecycle, recovery_required, error_message, created_at, updated_at FROM build_runs WHERE build_id = ?",
      );
      runStmt.setReadBigInts(true);
      report.buildRun = runStmt.get(buildId) ?? null;

      const witStmt = db.prepare(
        "SELECT witness_id, step, root_pid, creation_time_100ns, containment_kind, observed_at, exited_at, exit_code, quiescence_proven, remaining_active_processes FROM build_process_witnesses WHERE build_id = ? ORDER BY witness_id ASC",
      );
      witStmt.setReadBigInts(true);
      const rows = witStmt.all(buildId);
      report.witnesses = rows.map((r) => {
        let pidAliveNow = false;
        try {
          pidAliveNow = isPidAlive(parseExactPid(r.root_pid));
        } catch {}
        return { ...r, pidAliveNow };
      });

      const stepStmt = db.prepare("SELECT DISTINCT step FROM build_process_witnesses ORDER BY step ASC");
      stepStmt.setReadBigInts(true);
      report.distinctSteps = stepStmt.all().map((r) => r.step);
    } finally {
      db.close();
    }
  } catch (diagErr) {
    report.diagnosticQueryError = String(diagErr?.message ?? diagErr);
  }

  const diagPath = path.join(shotDir, `f1-recovery-witness-timeout-${Date.now()}.json`);
  const serialized = jsonStringifyWithBigInt(report, 2);
  await writeFile(diagPath, serialized, "utf8").catch(() => {});
  console.error(`WITNESS TIMEOUT DIAGNOSTICS (${diagPath}):`, jsonStringifyWithBigInt(report, 0));
  return report;
}

async function waitForActiveCompileWitness(dbPath, buildId, tracker, timeoutMs = 20_000) {
  const startedAt = Date.now();
  const deadline = startedAt + timeoutMs;
  let pollCount = 0;
  let lastDbError = null;

  while (Date.now() < deadline) {
    pollCount += 1;
    if (tracker.unexpectedError) {
      throw tracker.unexpectedError;
    }
    try {
      const db = openQueryOnlySqlite(dbPath);
      try {
        const stmt = db.prepare(
          "SELECT w.root_pid, w.creation_time_100ns, w.exited_at, r.lifecycle FROM build_process_witnesses w JOIN build_runs r ON r.build_id = w.build_id WHERE w.build_id = ? AND w.step = 'compile' ORDER BY w.witness_id DESC LIMIT 1",
        );
        stmt.setReadBigInts(true);
        const row = stmt.get(buildId);
        if (row && row.root_pid > 0n && row.creation_time_100ns > 0n) {
          return assertActiveWitnessForCrash(
            {
              rootPid: row.root_pid,
              creationTime100ns: row.creation_time_100ns,
              exitedAt: row.exited_at ?? null,
              lifecycle: String(row.lifecycle),
            },
            isPidAlive,
          );
        }
      } finally {
        db.close();
      }
    } catch (err) {
      if (String(err?.message ?? err).includes("already")) {
        throw err;
      }
      lastDbError = err;
    }
    await new Promise((r) => setTimeout(r, 25));
  }

  await captureWitnessDiagnostics(dbPath, buildId, tracker, startedAt, pollCount, lastDbError);
  throw new Error(`Timed out waiting for active compile build_process_witnesses row for ${buildId}`);
}

async function launchStudioWindow(tag, existingStateDir = null) {
  const stateDirectory = existingStateDir ?? (await mkdtemp(path.join(stateRoot, `macrovix-${tag}-state-`)));
  const webviewDirectory = await mkdtemp(path.join(stateRoot, `macrovix-${tag}-webview-`));
  const dbPath = path.join(stateDirectory, "studio.sqlite3");
  const port = 12_300 + Math.floor(Math.random() * 400);

  if (!existingStateDir) {
    execFileSync(grantHelper, [dbPath, "1"], { stdio: "inherit" });
    execFileSync(grantHelper, [dbPath, "1", "build_workspace"], { stdio: "inherit" });
  }

  const child = spawn(executable, [], {
    cwd: root,
    env: {
      ...process.env,
      MACROVIX_DATA_DIR: stateDirectory,
      WEBVIEW2_USER_DATA_FOLDER: webviewDirectory,
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port}`,
    },
    stdio: ["ignore", "pipe", "pipe"],
  });

  const deadline = Date.now() + 25_000;
  let cdpReady = false;
  while (Date.now() < deadline) {
    try {
      const res = await fetch(`http://127.0.0.1:${port}/json/version`);
      if (res.ok) {
        cdpReady = true;
        break;
      }
    } catch {}
    await new Promise((r) => setTimeout(r, 250));
  }
  if (!cdpReady) {
    if (child.exitCode === null && !child.killed) {
      child.kill("SIGKILL");
    }
    await rm(webviewDirectory, { recursive: true, force: true }).catch(() => {});
    throw new Error("Timed out waiting for WebView2 CDP port.");
  }

  const browser = await chromium.connectOverCDP(`http://127.0.0.1:${port}`);
  const page = browser.contexts()[0].pages()[0];
  await page.waitForSelector('[aria-label="Activity"]', { timeout: 15_000 });
  await page.waitForFunction(() => Boolean(window.__TAURI_INTERNALS__?.invoke));
  const invoke = (cmd, args) =>
    page.evaluate(
      async ({ cmd, args }) => {
        try {
          const data = await window.__TAURI_INTERNALS__.invoke(cmd, args);
          return { ok: true, data };
        } catch (err) {
          return { ok: false, error: String(err) };
        }
      },
      { cmd, args },
    );

  return { stateDirectory, webviewDirectory, dbPath, child, browser, page, invoke };
}

async function closeStudioWindow(ctx, removeState = true) {
  if (!ctx) return;
  try {
    await ctx.browser?.close();
  } catch {}
  if (ctx.child && ctx.child.exitCode === null && !ctx.child.killed) {
    ctx.child.kill("SIGKILL");
    await Promise.race([once(ctx.child, "exit"), new Promise((r) => setTimeout(r, 2_000))]);
  }
  if (removeState) {
    await rm(ctx.stateDirectory, { recursive: true, force: true }).catch(() => {});
  }
  await rm(ctx.webviewDirectory, { recursive: true, force: true }).catch(() => {});
}

const EXPECTED_ASSERTIONS = 14;

const { exitCode } = await runWithStrictExitCode(async () => {
  if (process.argv.includes("--self-test-fail")) {
    throw new Error("Deliberate top-level recovery acceptance failure for exit-code verification.");
  }

  const wCrash = await launchStudioWindow("f1c4-crash");
  const sharedStateDir = wCrash.stateDirectory;
  let wRestart = null;
  let projectId = "";
  let projectRoot = "";
  let stalePreviewId = "";

  try {
    await wCrash.page.getByRole("button", { name: "New Project" }).click();
    await wCrash.page.locator("ul[aria-label='Project files']").waitFor({ timeout: 20_000 });
    const listed = await wCrash.invoke("workbench_list_projects", {});
    projectId = listed.data?.recent?.[0]?.projectId ?? "";
    const projectsDir = path.join(sharedStateDir, "projects");
    const projEntries = await readdir(projectsDir);
    projectRoot = path.join(projectsDir, projEntries[0]);
    assertCheck(Boolean(projectId) && Boolean(projectRoot), "Created disposable project for crash/restart test");

    await mkdir(path.join(projectRoot, "src"), { recursive: true });
    await writeFile(path.join(projectRoot, "src", "Program.cs"), "using System;\nConsole.WriteLine(\"F1_RECOVERY_OK\");\n");
    await writeFile(path.join(projectRoot, "src", "CrashWorkload.cs"), buildControlledLongCompilerSource());

    // Navigate to Build tab (Normal state)
    await wCrash.page.locator('[aria-label="Activity"] button[aria-label="Run"]').click();
    await wCrash.page.getByRole("button", { name: "Build" }).click();
    await wCrash.page.locator('[aria-label="C# Workspace Build (Stage F1)"]').waitFor({ timeout: 10_000 });
    await wCrash.page.screenshot({ path: path.join(shotDir, "f1-recovery-normal.png") });

    const stNormal = await wCrash.invoke("build_workspace_status", { request: { projectId } });
    assertCheck(stNormal.ok && stNormal.data.recoveryBlocked === false, "Normal Build status is unblocked");

    // Cross-workspace status rejected
    const stCross = await wCrash.invoke("build_workspace_status", { request: { projectId: "unrelated_proj" } });
    assertCheck(!stCross.ok, "Cross-workspace build_workspace_status rejected");

    // Prepare preview for deterministic long-running controlled C# compiler workload
    const bidCrash = `f1c4_crash_${Date.now()}`;
    const prev = await wCrash.invoke("build_workspace_preview", {
      request: {
        projectId,
        buildId: bidCrash,
        assemblyName: "CrashApp",
        targetFramework: "net10.0",
        sourceRelPaths: ["src/CrashWorkload.cs"],
        timeoutMs: 30000,
      },
    });
    assertCheck(prev.ok && Boolean(prev.data?.previewId), "Issued build preview prior to crash");
    stalePreviewId = prev.data.previewId;

    // Attach fulfillment/rejection handler immediately before any crash window
    const inFlightPromise = wCrash.page.evaluate(
      ({ projectId, bidCrash, previewId }) =>
        window.__TAURI_INTERNALS__.invoke("build_workspace_run", {
          request: { projectId, buildId: bidCrash, previewId, operatorConfirmed: true },
        }),
      { projectId, bidCrash, previewId: stalePreviewId },
    );
    const tracker = createInFlightBuildTracker(inFlightPromise);

    // Synchronize on durable active compile worker witness in SQLite before terminating Studio
    const witness = await waitForActiveCompileWitness(wCrash.dbPath, bidCrash, tracker, 20_000);
    assertCheck(
      witness.rootPid > 0 && witness.creationTime100ns > 0n && isPidAlive(witness.rootPid),
      "Observed active durable compile witness before crash",
    );

    // Enter authorized crash window and abruptly terminate Tauri Studio OS process
    tracker.intentionalTerminationInFlight = true;
    wCrash.child.kill("SIGKILL");
    await Promise.race([
      once(wCrash.child, "exit"),
      new Promise((_, reject) => setTimeout(() => reject(new Error("Timed out waiting for crashed Studio exit")), 5_000)),
    ]);
    const settled = await tracker.settled;
    assertCheck(
      settled.interruptedByIntentionalCrash === true && tracker.unexpectedError === null,
      "In-flight IPC promise interrupted cleanly by intentional crash",
    );

    // Verify Job Object KILL_ON_CLOSE terminated the dispatched dotnet.exe worker
    const killDeadline = Date.now() + 3_000;
    while (isPidAlive(witness.rootPid) && Date.now() < killDeadline) {
      await new Promise((r) => setTimeout(r, 50));
    }
    assertCheck(!isPidAlive(witness.rootPid), "Dispatched worker PID terminated on Studio crash");

    await closeStudioWindow(wCrash, false);

    // Restart Studio against the exact same disposable state
    wRestart = await launchStudioWindow("f1c4-restart", sharedStateDir);
    const listed2 = await wRestart.invoke("workbench_list_projects", {});
    const projId2 = listed2.data?.recent?.[0]?.projectId ?? projectId;
    await wRestart.page.locator(`text=${listed2.data?.recent?.[0]?.name ?? ""}`).first().click().catch(() => {});
    await wRestart.page.locator('[aria-label="Activity"] button[aria-label="Run"]').click();
    await wRestart.page.getByRole("button", { name: "Build" }).click();
    await wRestart.page.locator('[aria-label="Build Recovery Required"]').waitFor({ timeout: 15_000 });
    await wRestart.page.screenshot({ path: path.join(shotDir, "f1-recovery-blocked.png") });
    assertCheck(true, "Restarted Studio reconciled interrupted build and displayed Recovery Required banner");

    let stBlocked = await wRestart.invoke("build_workspace_status", { request: { projectId: projId2 } });
    const qWaitDeadline = Date.now() + 5_000;
    while (
      stBlocked.ok &&
      stBlocked.data?.unresolvedRecovery?.verificationStatus === "process_still_active" &&
      Date.now() < qWaitDeadline
    ) {
      await new Promise((r) => setTimeout(r, 50));
      stBlocked = await wRestart.invoke("build_workspace_status", { request: { projectId: projId2 } });
    }
    assertCheck(
      stBlocked.ok &&
        stBlocked.data.recoveryBlocked === true &&
        stBlocked.data.unresolvedRecovery?.buildId === bidCrash &&
        stBlocked.data.unresolvedRecovery?.historicalLifecycle === "unknown" &&
        stBlocked.data.unresolvedRecovery?.verificationStatus === "ready_for_verification" &&
        String(stBlocked.data.unresolvedRecovery?.availableEvidenceSummary ?? "").includes("ActiveProcesses=0"),
      "build_workspace_status reports recoveryBlocked=true, historical unknown lifecycle, and verified watchdog quiescence",
    );

    const buildBtnDisabled = await wRestart.page.getByRole("button", { name: "Build (Controlled C#)" }).isDisabled();
    assertCheck(buildBtnDisabled, "Build action is disabled while recovery is unresolved");

    // Stale preview / replay / unconfirmed recovery rejected
    const replayRes = await wRestart.invoke("build_workspace_run", {
      request: { projectId: projId2, buildId: bidCrash, previewId: stalePreviewId, operatorConfirmed: true },
    });
    assertCheck(!replayRes.ok, "Stale preview replay refused during/after crash");

    const unconfRec = await wRestart.invoke("build_workspace_resolve_recovery", {
      request: { projectId: projId2, buildId: bidCrash, operatorConfirmed: false },
    });
    assertCheck(!unconfRec.ok, "Unconfirmed recovery resolution refused");

    // Click Verify and Resolve Recovery in UI
    await wRestart.page.getByRole("button", { name: "Verify and Resolve Recovery" }).click();
    await wRestart.page.locator('[aria-label="Build Recovery Resolved"]').waitFor({ timeout: 15_000 });
    await wRestart.page.screenshot({ path: path.join(shotDir, "f1-recovery-resolved.png") });
    assertCheck(true, "Operator verified recovery clearance succeeded via UI");

    // Verify historical outcome remained 'unknown' and recovery is unblocked
    const stAfter = await wRestart.invoke("build_workspace_status", { request: { projectId: projId2 } });
    assertCheck(
      stAfter.ok &&
        stAfter.data.recoveryBlocked === false &&
        stAfter.data.recentBuilds?.some((b) => b.buildId === bidCrash && b.lifecycle === "unknown"),
      "Historical unknown outcome preserved after verified recovery clearance",
    );

    // Fresh preview & fresh build succeed after recovery
    const prevFresh = await wRestart.invoke("build_workspace_preview", {
      request: {
        projectId: projId2,
        buildId: `f1c4_fresh_${Date.now()}`,
        assemblyName: "CrashApp",
        targetFramework: "net10.0",
        sourceRelPaths: ["src/Program.cs"],
        timeoutMs: 25000,
      },
    });
    assertCheck(prevFresh.ok, "Fresh preview succeeds after verified recovery");

    const runFresh = await wRestart.invoke("build_workspace_run", {
      request: {
        projectId: projId2,
        buildId: prevFresh.data.buildId,
        previewId: prevFresh.data.previewId,
        operatorConfirmed: true,
      },
    });
    assertCheck(runFresh.ok && runFresh.data.lifecycle === "completed", "Fresh controlled C# build succeeds after recovery");
  } finally {
    await closeStudioWindow(wRestart, false);
    await closeStudioWindow(wCrash, false);
    await rm(sharedStateDir, { recursive: true, force: true }).catch(() => {});
  }
  return passed;
}, EXPECTED_ASSERTIONS);

if (exitCode !== 0) {
  process.exit(exitCode);
}
console.log(`PASS Stage F1 recovery & crash/restart acceptance (${passed} checks).`);
