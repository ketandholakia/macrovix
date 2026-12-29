// Real-window acceptance for Phase 5 Slice F3-R1 (mixed-runtime external batch
// dispatch + batch recovery resolution, 50-entry ACL, ADR-050).
// Runs under the temporary UNCOMMITTED lab flip `EXTERNAL_BATCH_ENABLED = true`
// (the production gate stays false at HEAD; restoration is proven right after
// the run). Covers the ADR-050 chain against the live workspace runtimes:
//   Window A — mixed batch (python + nodejs) halts on an in-session item
//              UNKNOWN; the linked execution resolves with kind A
//              proven-quiescence evidence, then the batch clearance clears
//              batch_runs/batch_items recovery flags and unblocks fresh
//              mixed-runtime (nodejs + dotnet + python) batch dispatch.
//   Window B — Studio OS-crash mid-batch on a nodejs sleep item; startup
//              reconciliation marks the batch, its item, and the item
//              execution unknown/recovery_required; the execution resolves
//              via OS-verified exit (kind B), then the batch resolves with
//              reconciled-quiescence evidence.
// Dotnet and python items use the project-artifact preview path (the pinned
// synthetic-worker dotnet artifact is verified by execution_status itself).
// All operations are confined to disposable Studio state folders.
import { chromium } from "playwright";
import { spawn, execFileSync } from "node:child_process";
import { mkdtemp, mkdir, rm, copyFile, writeFile, readFile, readdir } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { DatabaseSync } from "node:sqlite";
import { once } from "node:events";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "..", "..");
const executable = path.join(root, "target", "debug", "macrovix-studio.exe");
const grantHelper = path.join(root, "target", "debug", "examples", "issue_local_grant.exe");
const fixtureBin = path.join(root, "native", "src", "MacroVix.SyntheticWorker", "bin", "Debug", "net10.0");
const stateRoot = path.join(process.env.LOCALAPPDATA ?? tmpdir(), "Temp", "macrovix-e2e");
await mkdir(stateRoot, { recursive: true });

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

function openQueryOnlySqlite(dbPath) {
  // Opening without `{ readOnly: true }` allows SQLite to attach to WAL `-shm`,
  // which the studio keeps locked against pure read-only connections. Readers
  // call setReadBigInts(true) on their statements: creation_time_100ns exceeds
  // Number.MAX_SAFE_INTEGER.
  const db = new DatabaseSync(dbPath, { timeout: 1000 });
  return db;
}

function readExecutionRunRow(dbPath, executionId) {
  const db = openQueryOnlySqlite(dbPath);
  try {
    const stmt = db.prepare(
      "SELECT execution_id, lifecycle, rpc_outcome, recovery_required, dispatch_intent FROM execution_runs WHERE execution_id = ?",
    );
    stmt.setReadBigInts(true);
    return stmt.get(executionId);
  } finally {
    db.close();
  }
}

function readExecutionWitnessRows(dbPath, executionId) {
  const db = openQueryOnlySqlite(dbPath);
  try {
    const stmt = db.prepare(
      "SELECT witness_id, root_pid, creation_time_100ns, exited_at, exit_code, quiescence_proven, remaining_active_processes FROM execution_process_witnesses WHERE execution_id = ? ORDER BY witness_id ASC",
    );
    stmt.setReadBigInts(true);
    return stmt.all(executionId);
  } finally {
    db.close();
  }
}

function readExecutionResolutionRow(dbPath, executionId) {
  const db = openQueryOnlySqlite(dbPath);
  try {
    const stmt = db.prepare(
      "SELECT execution_id, evidence_kind, evidence_digest, actor, resolved_at FROM execution_recovery_resolutions WHERE execution_id = ?",
    );
    stmt.setReadBigInts(true);
    return stmt.get(executionId);
  } finally {
    db.close();
  }
}

function readBatchRunRow(dbPath, batchId) {
  const db = openQueryOnlySqlite(dbPath);
  try {
    const stmt = db.prepare(
      "SELECT batch_id, runtime, lifecycle, halted_on_unknown, recovery_required, completed_count, failed_count FROM batch_runs WHERE batch_id = ?",
    );
    stmt.setReadBigInts(true);
    return stmt.get(batchId);
  } finally {
    db.close();
  }
}

function readBatchItemRows(dbPath, batchId) {
  const db = openQueryOnlySqlite(dbPath);
  try {
    const stmt = db.prepare(
      "SELECT item_id, execution_id, lifecycle, rpc_outcome, recovery_required FROM batch_items WHERE batch_id = ? ORDER BY item_order ASC",
    );
    stmt.setReadBigInts(true);
    return stmt.all(batchId);
  } finally {
    db.close();
  }
}

async function launchStudioWindow(tag, existingStateDir = null) {
  const stateDirectory = existingStateDir ?? (await mkdtemp(path.join(stateRoot, `macrovix-${tag}-state-`)));
  const webviewDirectory = await mkdtemp(path.join(stateRoot, `macrovix-${tag}-webview-`));
  const dbPath = path.join(stateDirectory, "studio.sqlite3");
  const port = 14_000 + Math.floor(Math.random() * 400);

  if (!existingStateDir) {
    execFileSync(grantHelper, [dbPath, "1"], { stdio: "inherit" });
    execFileSync(grantHelper, [dbPath, "1", "execute_runtime"], { stdio: "inherit" });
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

  const deadline = Date.now() + 45_000;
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
    if (child.exitCode === null && !child.killed) child.kill("SIGKILL");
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

async function createProject(ctx) {
  await ctx.page.getByRole("button", { name: "New Project" }).click();
  await ctx.page.locator("ul[aria-label='Project files']").waitFor({ timeout: 20_000 });
  const listed = await ctx.invoke("workbench_list_projects", {});
  const projectId = listed.data?.recent?.[0]?.projectId;
  assertCheck(listed.ok && Boolean(projectId), "Created disposable project");
  const projectsDir = path.join(ctx.stateDirectory, "projects");
  const projEntries = await readdir(projectsDir);
  const projectRoot = path.join(projectsDir, projEntries[0]);
  await mkdir(path.join(projectRoot, "src"), { recursive: true });
  await mkdir(path.join(projectRoot, "prebuilt"), { recursive: true });
  await writeFile(path.join(projectRoot, "src", "b.mjs"), "console.log('NODE_BATCH_OK');\n");
  await writeFile(path.join(projectRoot, "src", "b.py"), "print('PY_BATCH_OK')\n");
  await writeFile(path.join(projectRoot, "src", "hang.py"), "import time\ntime.sleep(30)\n");
  for (const f of ["MacroVix.SyntheticWorker.dll", "MacroVix.SyntheticWorker.runtimeconfig.json", "MacroVix.SyntheticWorker.deps.json"]) {
    await copyFile(path.join(fixtureBin, f), path.join(projectRoot, "prebuilt", f));
  }
  return projectId;
}

// Backend-authoritative per-item preview, then the hardened batch dispatch.
async function requestBatchPreview(ctx, previewReq) {
  const st = await ctx.invoke("execution_status", {
    request: { projectId: previewReq.projectId, previewRequest: previewReq },
  });
  if (!st.ok || !st.data?.preview?.previewDigest) {
    throw new Error(`Batch item preview failed: ${st.error ?? "missing preview"}`);
  }
  return st.data.preview;
}

async function runBatch(ctx, projectId, batchId, items, maxConcurrency = 1) {
  const prepared = [];
  for (const item of items) {
    const previewReq = {
      schemaVersion: 1,
      executionId: `batch_${batchId}_${item.itemId}`,
      projectId,
      sessionId: `batch_${batchId}`,
      runtime: item.runtime,
      entryPoint: item.entryPoint,
      timeoutMs: item.timeoutMs,
      permissionProfileId: "prof_batch",
      argumentsSummary: item.argumentsSummary ?? "[]",
    };
    const preview = await requestBatchPreview(ctx, previewReq);
    prepared.push({
      itemId: item.itemId,
      runtime: item.runtime,
      entryPoint: item.entryPoint,
      timeoutMs: item.timeoutMs,
      argumentsSummary: item.argumentsSummary ?? "[]",
      brokerOutputPath: item.brokerOutputPath ?? null,
      approvedPreviewId: preview.previewId,
      approvedPreviewDigest: preview.previewDigest,
      approvedPreviewExpiresAtEpochMs: preview.consentExpiresAtEpochMs,
      consentId: null,
    });
  }
  return ctx.invoke("batch_external_run", {
    request: {
      projectId,
      batchId,
      maxConcurrency,
      operatorConfirmed: true,
      collisionPolicy: "fail",
      existingOutputs: [],
      items: prepared,
    },
  });
}

// ---------------------------------------------------------------------------
// Window A: in-session batch halt on item UNKNOWN -> linked execution resolves
// with kind A evidence -> batch clearance clears the recovery gate -> fresh
// mixed-runtime batch dispatches.
// ---------------------------------------------------------------------------
const acl = JSON.parse(
  await readFile(path.join(root, "apps", "studio", "src-tauri", "capabilities", "main.json"), "utf8"),
);
assertCheck(
  Array.isArray(acl.permissions) && acl.permissions.length === 50,
  "capabilities/main.json ACL is exact 50 entries",
);

const w1 = await launchStudioWindow("sf3br-a");
try {
  const projectId = await createProject(w1);

  // Mixed batch (python + nodejs): the python item hangs past its timeout
  // (in-session UNKNOWN); the nodejs item is skipped by the halt.
  const haltOut = await runBatch(w1, projectId, "sf3br_halt", [
    { itemId: "i1", runtime: "python", entryPoint: "src/hang.py", timeoutMs: 1_500, brokerOutputPath: "out/h1.json" },
    { itemId: "i2", runtime: "javascript", entryPoint: "src/b.mjs", timeoutMs: 10_000, brokerOutputPath: "out/h2.json" },
  ]);
  assertCheck(
    haltOut.ok &&
      haltOut.data.haltedOnUnknown === true &&
      haltOut.data.outcomes[0].rpcOutcome === "UNKNOWN" &&
      haltOut.data.outcomes[0].recoveryRequired === true &&
      haltOut.data.outcomes[1].lifecycle === "skipped" &&
      haltOut.data.outcomes[1].errorCode === "HALTED_ON_UNKNOWN",
    "Mixed batch halted on in-session item UNKNOWN; later item skipped",
  );

  const haltRun = readBatchRunRow(w1.dbPath, "sf3br_halt");
  const haltItems = readBatchItemRows(w1.dbPath, "sf3br_halt");
  assertCheck(
    haltRun &&
      haltRun.lifecycle === "unknown" &&
      Number(haltRun.halted_on_unknown) === 1 &&
      Number(haltRun.recovery_required) === 1 &&
      haltRun.runtime === "mixed" &&
      Number(haltRun.completed_count) === 0 &&
      Number(haltRun.failed_count) === 1 &&
      haltItems.length === 2 &&
      haltItems[0].lifecycle === "unknown" &&
      Number(haltItems[0].recovery_required) === 1 &&
      haltItems[0].execution_id === "batch_sf3br_halt_i1" &&
      haltItems[1].lifecycle === "skipped" &&
      haltItems[1].rpc_outcome === "NOT_DISPATCHED" &&
      Number(haltItems[1].recovery_required) === 0,
    "Batch run/item rows persisted unknown recovery state (mixed runtime, halt recorded)",
  );

  const execRowHalt = readExecutionRunRow(w1.dbPath, "batch_sf3br_halt_i1");
  assertCheck(
    execRowHalt && execRowHalt.lifecycle === "unknown" && Number(execRowHalt.recovery_required) === 1,
    "Linked item execution entered UNKNOWN with recoveryRequired",
  );

  const statusBlockedA = await w1.invoke("execution_status", { request: { projectId } });
  assertCheck(
    statusBlockedA.ok &&
      statusBlockedA.data.recoveryBlocked === true &&
      statusBlockedA.data.unresolvedRecoveryIds.includes("sf3br_halt"),
    "execution_status reports recoveryBlocked with the batch id while unresolved",
  );

  // New batch dispatch is refused while the batch recovery gate is unresolved.
  const blockedBatch = await runBatch(w1, projectId, "sf3br_blocked", [
    { itemId: "i1", runtime: "javascript", entryPoint: "src/b.mjs", timeoutMs: 10_000, brokerOutputPath: "out/b1.json" },
  ]);
  assertCheck(
    !blockedBatch.ok && String(blockedBatch.error).includes("unresolved recovery"),
    "New batch dispatch refused while recovery gates are unresolved",
  );

  // Unconfirmed batch resolution refused.
  const unconf = await w1.invoke("batch_external_resolve_recovery", {
    request: { batchId: "sf3br_halt", operatorConfirmed: false },
  });
  assertCheck(!unconf.ok, "Unconfirmed batch recovery resolution refused");

  // Missing execute_runtime grant refused (revoke, attempt, re-issue).
  execFileSync(grantHelper, [w1.dbPath, "revoke", "execute_runtime"], { stdio: "inherit" });
  const noGrant = await w1.invoke("batch_external_resolve_recovery", {
    request: { batchId: "sf3br_halt", operatorConfirmed: true },
  });
  assertCheck(
    !noGrant.ok && String(noGrant.error).includes("execute_runtime grant is required"),
    "Batch resolution without a live execute_runtime grant refused",
  );
  execFileSync(grantHelper, [w1.dbPath, "1", "execute_runtime"], { stdio: "inherit" });

  // The linked item execution resolves first (kind A: the in-session timeout
  // path finalized the durable python-site witness with proven quiescence).
  const execResolved = await w1.invoke("execution_resolve_recovery", {
    request: { executionId: "batch_sf3br_halt_i1", operatorConfirmed: true },
  });
  assertCheck(
    execResolved.ok &&
      execResolved.data.evidenceKind === "job_object_quiescence_witness" &&
      typeof execResolved.data.evidenceDigest === "string" &&
      execResolved.data.evidenceDigest.length === 64,
    "Linked item execution resolved with job_object_quiescence_witness evidence",
  );

  // Batch clearance: confirmed resolution accepted with reconciled-quiescence
  // evidence; the historical unknown lifecycle is preserved.
  const batchResolved = await w1.invoke("batch_external_resolve_recovery", {
    request: { batchId: "sf3br_halt", operatorConfirmed: true },
  });
  assertCheck(
    batchResolved.ok &&
      batchResolved.data.resolved === true &&
      batchResolved.data.historicalLifecycle === "unknown" &&
      batchResolved.data.haltedOnUnknown === true &&
      typeof batchResolved.data.evidenceDigest === "string" &&
      batchResolved.data.evidenceDigest.length === 64,
    "Operator-confirmed batch resolution accepted with reconciled-quiescence evidence",
  );

  const haltRunAfter = readBatchRunRow(w1.dbPath, "sf3br_halt");
  const haltItemsAfter = readBatchItemRows(w1.dbPath, "sf3br_halt");
  assertCheck(
    haltRunAfter.lifecycle === "unknown" &&
      Number(haltRunAfter.recovery_required) === 0 &&
      Number(haltRunAfter.halted_on_unknown) === 1 &&
      haltItemsAfter.every((it) => Number(it.recovery_required) === 0),
    "Batch clearance cleared recovery flags and preserved the historical unknown lifecycle",
  );

  // Single-shot: a second batch resolution attempt is refused.
  const replay = await w1.invoke("batch_external_resolve_recovery", {
    request: { batchId: "sf3br_halt", operatorConfirmed: true },
  });
  assertCheck(!replay.ok, "Replay of batch recovery resolution refused (already resolved)");

  // Recovery gates cleared: a fresh mixed-runtime batch (nodejs + dotnet +
  // python) dispatches to completion at max concurrency 2.
  const freshOut = await runBatch(w1, projectId, "sf3br_fresh", [
    { itemId: "i1", runtime: "javascript", entryPoint: "src/b.mjs", timeoutMs: 10_000, brokerOutputPath: "out/f1.json" },
    { itemId: "i2", runtime: "dotnet", entryPoint: "prebuilt/MacroVix.SyntheticWorker.dll", timeoutMs: 10_000, brokerOutputPath: "out/f2.json" },
    { itemId: "i3", runtime: "python", entryPoint: "src/b.py", timeoutMs: 10_000, brokerOutputPath: "out/f3.json" },
  ], 2);
  assertCheck(
    freshOut.ok &&
      freshOut.data.haltedOnUnknown === false &&
      freshOut.data.outcomes.length === 3 &&
      freshOut.data.outcomes.every((o) => o.rpcOutcome === "SUCCEEDED"),
    "Fresh mixed-runtime batch dispatched after recovery (nodejs + dotnet + python completed)",
  );

  const freshRun = readBatchRunRow(w1.dbPath, "sf3br_fresh");
  assertCheck(
    freshRun && freshRun.runtime === "mixed" &&
      freshRun.lifecycle === "completed" &&
      Number(freshRun.recovery_required) === 0,
    "Fresh batch run persisted completed with mixed runtime and no recovery flag",
  );

  const statusA = await w1.invoke("execution_status", { request: { projectId } });
  assertCheck(
    statusA.ok && statusA.data.recoveryBlocked === false,
    "execution_status reports recoveryBlocked=false after batch clearance",
  );
} finally {
  await closeStudioWindow(w1);
}

// ---------------------------------------------------------------------------
// Window B: OS-crash mid-batch. The batch/item/execution rows are running with
// a persisted unfinalized witness before the crash; Studio dies without
// finalizing it; after restart the batch, the item, and the execution are
// reconciled to unknown/recovery_required; the execution resolves via
// OS-verified exit (kind B) and the batch resolves with reconciled-quiescence
// evidence derived from that resolution chain.
// ---------------------------------------------------------------------------
const wCrash = await launchStudioWindow("sf3br-crash");
const sharedStateDir = wCrash.stateDirectory;
let wRestart = null;
try {
  const projectId = await createProject(wCrash);

  // Synthetic sleep action: the backend pins durationMs = timeoutMs + 2000, so
  // the worker is guaranteed still running when Studio is killed.
  const crashPromise = runBatch(wCrash, projectId, "sf3br_crash", [
    { itemId: "i1", runtime: "javascript", entryPoint: "sleep", timeoutMs: 30_000, brokerOutputPath: "out/c1.json" },
  ]);
  crashPromise.catch(() => {}); // the invoke dies with the window; intentional.

  // Pre-crash premise: batch running, item running with dispatch intent, and
  // the durable witness row persisted before the worker resumed.
  let witness = null;
  const witnessDeadline = Date.now() + 15_000;
  while (Date.now() < witnessDeadline) {
    const rows = readExecutionWitnessRows(wCrash.dbPath, "batch_sf3br_crash_i1");
    if (rows.length > 0) {
      witness = rows[rows.length - 1];
      break;
    }
    await new Promise((r) => setTimeout(r, 150));
  }
  assertCheck(
    witness && witness.root_pid > 0 && witness.creation_time_100ns > 0,
    "Execution witness persisted before the crash window (pre-resume hook)",
  );
  assertCheck(
    witness.exited_at === null && Number(witness.quiescence_proven) === 0,
    "Witness is unfinalized while the batch item worker runs (crash-window premise)",
  );

  const preCrashBatch = readBatchRunRow(wCrash.dbPath, "sf3br_crash");
  const preCrashItems = readBatchItemRows(wCrash.dbPath, "sf3br_crash");
  const preCrashRun = readExecutionRunRow(wCrash.dbPath, "batch_sf3br_crash_i1");
  assertCheck(
    preCrashBatch && preCrashBatch.lifecycle === "running" &&
      preCrashItems.length === 1 && preCrashItems[0].lifecycle === "running" &&
      preCrashRun && preCrashRun.lifecycle === "running" && Number(preCrashRun.dispatch_intent) === 1,
    "Batch, batch item, and execution run dispatching with persisted intent before crash",
  );

  // Intentional crash: abruptly terminate Studio; Job Object kill-on-close
  // must reap the contained node worker.
  wCrash.child.kill("SIGKILL");
  await Promise.race([
    once(wCrash.child, "exit"),
    new Promise((_, reject) =>
      setTimeout(() => reject(new Error("Timed out waiting for crashed Studio exit")), 5_000),
    ),
  ]);
  const killDeadline = Date.now() + 5_000;
  while (isPidAlive(Number(witness.root_pid)) && Date.now() < killDeadline) {
    await new Promise((r) => setTimeout(r, 50));
  }
  assertCheck(
    !isPidAlive(Number(witness.root_pid)),
    "Contained batch item worker terminated on Studio crash (Job Object kill-on-close)",
  );

  // Restart Studio against the exact same disposable state; startup
  // reconciliation marks the batch, its item, and the execution
  // unknown/recovery_required.
  wRestart = await launchStudioWindow("sf3br-restart", sharedStateDir);
  let reconciledBatch = null;
  const reconcileDeadline = Date.now() + 20_000;
  while (Date.now() < reconcileDeadline) {
    const row = readBatchRunRow(wRestart.dbPath, "sf3br_crash");
    if (row && row.lifecycle === "unknown" && Number(row.recovery_required) === 1) {
      reconciledBatch = row;
      break;
    }
    await new Promise((r) => setTimeout(r, 200));
  }
  const reconciledItems = readBatchItemRows(wRestart.dbPath, "sf3br_crash");
  const reconciledExec = readExecutionRunRow(wRestart.dbPath, "batch_sf3br_crash_i1");
  assertCheck(
    Boolean(reconciledBatch) &&
      reconciledItems.length === 1 &&
      reconciledItems[0].lifecycle === "unknown" &&
      Number(reconciledItems[0].recovery_required) === 1 &&
      reconciledExec &&
      reconciledExec.lifecycle === "unknown" &&
      Number(reconciledExec.recovery_required) === 1,
    "Startup reconciliation marked the batch, item, and execution unknown/recovery_required",
  );

  const statusBlocked = await wRestart.invoke("execution_status", { request: { projectId } });
  assertCheck(
    statusBlocked.ok && statusBlocked.data.recoveryBlocked === true,
    "execution_status reports recoveryBlocked after crash reconciliation",
  );

  // Unconfirmed batch resolution refused.
  const unconfB = await wRestart.invoke("batch_external_resolve_recovery", {
    request: { batchId: "sf3br_crash", operatorConfirmed: false },
  });
  assertCheck(!unconfB.ok, "Unconfirmed crash-window batch resolution refused");

  // The linked execution resolves first via OS-verified exit (kind B; the
  // witness stays unfinalized with a NULL exit code — no fabricated evidence),
  // then the batch clearance succeeds.
  const resolvedExecB = await wRestart.invoke("execution_resolve_recovery", {
    request: { executionId: "batch_sf3br_crash_i1", operatorConfirmed: true },
  });
  assertCheck(
    resolvedExecB.ok && resolvedExecB.data.evidenceKind === "os_kernel_process_exit_verified",
    "Crash-window item execution OS-verified (os_kernel_process_exit_verified)",
  );
  const postWitness = readExecutionWitnessRows(wRestart.dbPath, "batch_sf3br_crash_i1").at(-1);
  assertCheck(
    postWitness && postWitness.exited_at === null && postWitness.exit_code === null,
    "Crash-window witness stays unfinalized with NULL exit code (no fabricated evidence)",
  );

  const batchResolvedB = await wRestart.invoke("batch_external_resolve_recovery", {
    request: { batchId: "sf3br_crash", operatorConfirmed: true },
  });
  assertCheck(
    batchResolvedB.ok &&
      batchResolvedB.data.resolved === true &&
      batchResolvedB.data.historicalLifecycle === "unknown" &&
      typeof batchResolvedB.data.evidenceDigest === "string" &&
      batchResolvedB.data.evidenceDigest.length === 64,
    "Crash-window batch resolution accepted with reconciled-quiescence evidence",
  );

  const crashRunAfter = readBatchRunRow(wRestart.dbPath, "sf3br_crash");
  const crashItemsAfter = readBatchItemRows(wRestart.dbPath, "sf3br_crash");
  assertCheck(
    crashRunAfter.lifecycle === "unknown" && Number(crashRunAfter.recovery_required) === 0 &&
      crashItemsAfter.every((it) => Number(it.recovery_required) === 0),
    "Crash-window batch clearance cleared recovery flags (historical lifecycle preserved)",
  );

  const replayB = await wRestart.invoke("batch_external_resolve_recovery", {
    request: { batchId: "sf3br_crash", operatorConfirmed: true },
  });
  assertCheck(!replayB.ok, "Replay of crash-window batch resolution refused (already resolved)");

  const freshOutB = await runBatch(wRestart, projectId, "sf3br_fresh2", [
    { itemId: "i1", runtime: "javascript", entryPoint: "src/b.mjs", timeoutMs: 10_000, brokerOutputPath: "out/f21.json" },
  ]);
  assertCheck(
    freshOutB.ok &&
      freshOutB.data.haltedOnUnknown === false &&
      freshOutB.data.outcomes[0].rpcOutcome === "SUCCEEDED",
    "Fresh batch dispatches after crash-window batch recovery (unblocked)",
  );

  const statusB = await wRestart.invoke("execution_status", { request: { projectId } });
  assertCheck(
    statusB.ok && statusB.data.recoveryBlocked === false,
    "execution_status reports recoveryBlocked=false after crash-window clearance",
  );
} finally {
  await closeStudioWindow(wRestart, false);
  await closeStudioWindow(wCrash, false);
  await rm(sharedStateDir, { recursive: true, force: true }).catch(() => {});
}

console.log(`PASS F3-R1 batch recovery real-window acceptance (${passed}/${passed} checks).`);
