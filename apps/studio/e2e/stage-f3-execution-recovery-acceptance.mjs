// Real-window acceptance for the execution recovery resolution slice (ADR-049).
// Covers both evidence kinds against the live production workspace runtimes:
//   Kind A — job_object_quiescence_witness: in-session UNKNOWN (timeout with
//            descendant termination, live cancellation) where Studio finalized
//            the durable execution process witness with proven quiescence.
//   Kind B — os_kernel_process_exit_verified: Studio OS-crash mid-dispatch;
//            the unfinalized witness identity is OS-verified as exited after
//            restart (Job Object kill-on-close reaps the worker).
// No dispatch feature gates are flipped: nodejs workspace execution is already
// live; EXTERNAL_BATCH_ENABLED and the debugger gates stay false.
// All operations are confined to disposable Studio state folders.
import { chromium } from "playwright";
import { spawn, execFileSync } from "node:child_process";
import { mkdtemp, mkdir, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { DatabaseSync } from "node:sqlite";
import { once } from "node:events";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "..", "..");
const executable = path.join(root, "target", "debug", "macrovix-studio.exe");
const grantHelper = path.join(root, "target", "debug", "examples", "issue_local_grant.exe");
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

async function launchStudioWindow(tag, existingStateDir = null) {
  const stateDirectory = existingStateDir ?? (await mkdtemp(path.join(stateRoot, `macrovix-${tag}-state-`)));
  const webviewDirectory = await mkdtemp(path.join(stateRoot, `macrovix-${tag}-webview-`));
  const dbPath = path.join(stateDirectory, "studio.sqlite3");
  const port = 13_000 + Math.floor(Math.random() * 400);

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
  return projectId;
}

// Backend-authoritative preview, then an approved execution_run request.
async function requestPreview(ctx, baseReq) {
  const st = await ctx.invoke("execution_status", {
    request: { projectId: baseReq.projectId, previewRequest: baseReq },
  });
  if (!st.ok || !st.data?.preview?.previewDigest) {
    throw new Error(`Preview failed: ${st.error ?? "missing preview"}`);
  }
  return st.data.preview;
}

async function runApproved(ctx, baseReq, preview) {
  return ctx.invoke("execution_run", {
    request: {
      ...baseReq,
      operatorConfirmed: true,
      approvedPreviewId: preview.previewId,
      approvedPreviewDigest: preview.previewDigest,
      approvedPreviewExpiresAtEpochMs: preview.consentExpiresAtEpochMs,
    },
  });
}

function nodeRequest(executionId, projectId, entryPoint, timeoutMs) {
  return {
    schemaVersion: 1,
    executionId,
    projectId,
    sessionId: "sf3_rec",
    runtime: "javascript",
    entryPoint,
    timeoutMs,
    permissionProfileId: "prof_sf3rec",
    argumentsSummary: "{}",
  };
}

// ---------------------------------------------------------------------------
// Window A: in-session UNKNOWN paths resolve with proven Job Object
// quiescence evidence (kind A), and the resolution clears the recovery gate.
// ---------------------------------------------------------------------------
const w1 = await launchStudioWindow("sf3rec-a");
try {
  const projectId = await createProject(w1);

  // Timeout with descendant termination -> in-session UNKNOWN + recoveryRequired.
  const timeoutReq = nodeRequest("sf3_rec_kind_a", projectId, "spawnDescendant", 400);
  const timeoutPreview = await requestPreview(w1, timeoutReq);
  const timeoutRes = await runApproved(w1, timeoutReq, timeoutPreview);
  assertCheck(
    timeoutRes.ok &&
      timeoutRes.data.lifecycle === "unknown" &&
      timeoutRes.data.rpcOutcome === "UNKNOWN" &&
      timeoutRes.data.recoveryRequired === true,
    "In-session timeout with descendant termination entered UNKNOWN with recoveryRequired",
  );

  const witnessRows = readExecutionWitnessRows(w1.dbPath, "sf3_rec_kind_a");
  assertCheck(
    witnessRows.length === 1 &&
      witnessRows[0].root_pid > 0 &&
      witnessRows[0].creation_time_100ns > 0 &&
      witnessRows[0].exited_at !== null &&
      Number(witnessRows[0].quiescence_proven) === 1 &&
      Number(witnessRows[0].remaining_active_processes) === 0 &&
      witnessRows[0].exit_code !== null &&
      Number(witnessRows[0].exit_code) !== 259,
    "Durable execution witness persisted pre-resume and finalized with proven quiescence",
  );

  // Unconfirmed resolution refused.
  const unconf = await w1.invoke("execution_resolve_recovery", {
    request: { executionId: "sf3_rec_kind_a", operatorConfirmed: false },
  });
  assertCheck(!unconf.ok, "Unconfirmed execution recovery resolution refused");

  // Missing execute_runtime grant refused (revoke, attempt, re-issue).
  execFileSync(grantHelper, [w1.dbPath, "revoke", "execute_runtime"], { stdio: "inherit" });
  const noGrant = await w1.invoke("execution_resolve_recovery", {
    request: { executionId: "sf3_rec_kind_a", operatorConfirmed: true },
  });
  assertCheck(
    !noGrant.ok && String(noGrant.error).includes("execute_runtime grant is required"),
    "Resolution without a live execute_runtime grant refused",
  );
  execFileSync(grantHelper, [w1.dbPath, "1", "execute_runtime"], { stdio: "inherit" });

  const resolvedA = await w1.invoke("execution_resolve_recovery", {
    request: { executionId: "sf3_rec_kind_a", operatorConfirmed: true },
  });
  assertCheck(
    resolvedA.ok &&
      resolvedA.data.resolved === true &&
      resolvedA.data.evidenceKind === "job_object_quiescence_witness" &&
      resolvedA.data.historicalLifecycle === "unknown" &&
      typeof resolvedA.data.evidenceDigest === "string" &&
      resolvedA.data.evidenceDigest.length === 64,
    "Operator-confirmed resolution accepted with job_object_quiescence_witness evidence",
  );

  const resolutionRowA = readExecutionResolutionRow(w1.dbPath, "sf3_rec_kind_a");
  assertCheck(
    Boolean(resolutionRowA) && resolutionRowA.evidence_kind === "job_object_quiescence_witness",
    "execution_recovery_resolutions row persisted (append-only, single-shot)",
  );

  const replayA = await w1.invoke("execution_resolve_recovery", {
    request: { executionId: "sf3_rec_kind_a", operatorConfirmed: true },
  });
  assertCheck(!replayA.ok, "Replay of execution recovery resolution refused (already resolved)");

  // The historical terminal state is preserved; the run no longer gates dispatch.
  const runRowA = readExecutionRunRow(w1.dbPath, "sf3_rec_kind_a");
  assertCheck(
    runRowA && runRowA.lifecycle === "unknown",
    "Historical unknown lifecycle preserved after verified recovery clearance",
  );

  // Live cancellation also produces UNKNOWN with a proven witness -> resolves.
  const cancelReq = nodeRequest("sf3_rec_cancel", projectId, "sleep", 30_000);
  const cancelPreview = await requestPreview(w1, cancelReq);
  const cancelPromise = runApproved(w1, cancelReq, cancelPreview);
  await new Promise((r) => setTimeout(r, 1_500));
  const cancelRes = await w1.invoke("execution_cancel", {
    request: { executionId: "sf3_rec_cancel", sessionId: "sf3_rec" },
  });
  const cancelDone = await cancelPromise;
  assertCheck(
    cancelRes.ok &&
      cancelDone.ok &&
      cancelDone.data.lifecycle === "unknown" &&
      cancelDone.data.recoveryRequired === true,
    "Live cancellation entered UNKNOWN with recoveryRequired",
  );
  const resolvedCancel = await w1.invoke("execution_resolve_recovery", {
    request: { executionId: "sf3_rec_cancel", operatorConfirmed: true },
  });
  assertCheck(
    resolvedCancel.ok && resolvedCancel.data.evidenceKind === "job_object_quiescence_witness",
    "Live-cancellation recovery resolved with proven quiescence evidence",
  );

  // Recovery gate cleared: a fresh workspace execution dispatches.
  const freshReq = nodeRequest("sf3_rec_fresh_a", projectId, "execute", 10_000);
  const freshPreview = await requestPreview(w1, freshReq);
  const freshRun = await runApproved(w1, freshReq, freshPreview);
  assertCheck(
    freshRun.ok && freshRun.data.lifecycle === "completed" && freshRun.data.rpcOutcome === "SUCCEEDED",
    "Fresh workspace execution dispatches after verified recovery (unblocked)",
  );

  const status = await w1.invoke("execution_status", { request: { projectId } });
  assertCheck(
    status.ok && status.data.recoveryBlocked === false,
    "execution_status reports recoveryBlocked=false after resolutions",
  );
} finally {
  await closeStudioWindow(w1);
}

// ---------------------------------------------------------------------------
// Window B: OS-crash mid-dispatch. The witness row was persisted before the
// worker resumed; Studio dies without finalizing it; after restart the run is
// reconciled to unknown/recovery_required and the resolution OS-verifies the
// persisted (root_pid, creation_time_100ns) identity -> kind B evidence.
// ---------------------------------------------------------------------------
const wCrash = await launchStudioWindow("sf3rec-crash");
const sharedStateDir = wCrash.stateDirectory;
let wRestart = null;
try {
  const projectId = await createProject(wCrash);

  const crashReq = nodeRequest("sf3_rec_crash_win", projectId, "sleep", 30_000);
  const crashPreview = await requestPreview(wCrash, crashReq);
  const crashPromise = runApproved(wCrash, crashReq, crashPreview);
  crashPromise.catch(() => {}); // the invoke dies with the window; intentional.

  // The witness row is persisted by the dispatch hook before the worker's main
  // thread resumes — the durable identity this slice's recovery relies on.
  let witness = null;
  const witnessDeadline = Date.now() + 15_000;
  while (Date.now() < witnessDeadline) {
    const rows = readExecutionWitnessRows(wCrash.dbPath, "sf3_rec_crash_win");
    if (rows.length > 0) {
      witness = rows[rows.length - 1];
      break;
    }
    await new Promise((r) => setTimeout(r, 100));
  }
  assertCheck(
    witness && witness.root_pid > 0 && witness.creation_time_100ns > 0,
    "Execution witness persisted before the crash window (pre-resume hook)",
  );
  assertCheck(
    witness.exited_at === null && Number(witness.quiescence_proven) === 0,
    "Witness is unfinalized while the worker runs (crash-window premise)",
  );

  const preCrashRun = readExecutionRunRow(wCrash.dbPath, "sf3_rec_crash_win");
  assertCheck(
    preCrashRun && preCrashRun.lifecycle === "running" && Number(preCrashRun.dispatch_intent) === 1,
    "Execution run dispatching with persisted dispatch intent before crash",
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
    "Contained node worker terminated on Studio crash (Job Object kill-on-close)",
  );

  // Restart Studio against the exact same disposable state; startup
  // reconciliation marks the interrupted run unknown/recovery_required.
  wRestart = await launchStudioWindow("sf3rec-restart", sharedStateDir);
  let reconciled = null;
  const reconcileDeadline = Date.now() + 20_000;
  while (Date.now() < reconcileDeadline) {
    const row = readExecutionRunRow(wRestart.dbPath, "sf3_rec_crash_win");
    if (row && row.lifecycle === "unknown" && Number(row.recovery_required) === 1) {
      reconciled = row;
      break;
    }
    await new Promise((r) => setTimeout(r, 200));
  }
  assertCheck(
    Boolean(reconciled),
    "Startup reconciliation marked the interrupted execution unknown/recovery_required",
  );

  const statusBlocked = await wRestart.invoke("execution_status", { request: { projectId } });
  assertCheck(
    statusBlocked.ok && statusBlocked.data.recoveryBlocked === true,
    "execution_status reports recoveryBlocked after crash reconciliation",
  );

  // Unconfirmed resolution refused; confirmed resolution OS-verifies the
  // persisted identity (worker definitively exited) and mints kind B evidence.
  const unconf = await wRestart.invoke("execution_resolve_recovery", {
    request: { executionId: "sf3_rec_crash_win", operatorConfirmed: false },
  });
  assertCheck(!unconf.ok, "Unconfirmed crash-window resolution refused");

  const resolvedB = await wRestart.invoke("execution_resolve_recovery", {
    request: { executionId: "sf3_rec_crash_win", operatorConfirmed: true },
  });
  assertCheck(
    resolvedB.ok &&
      resolvedB.data.resolved === true &&
      resolvedB.data.evidenceKind === "os_kernel_process_exit_verified" &&
      resolvedB.data.historicalLifecycle === "unknown",
    "Crash-window resolution OS-verified the persisted identity (os_kernel_process_exit_verified)",
  );

  // The OS path never fabricates an exit code: the witness stays unfinalized
  // with a NULL exit code, and the digest binds wexit=none (audit reproducible
  // from durable rows alone).
  const postWitness = readExecutionWitnessRows(wRestart.dbPath, "sf3_rec_crash_win").at(-1);
  assertCheck(
    postWitness && postWitness.exited_at === null && postWitness.exit_code === null,
    "Crash-window witness stays unfinalized with NULL exit code (no fabricated evidence)",
  );
  const resolutionRowB = readExecutionResolutionRow(wRestart.dbPath, "sf3_rec_crash_win");
  assertCheck(
    Boolean(resolutionRowB) &&
      resolutionRowB.evidence_kind === "os_kernel_process_exit_verified" &&
      typeof resolutionRowB.evidence_digest === "string" &&
      resolutionRowB.evidence_digest.length === 64,
    "execution_recovery_resolutions row persisted with kind B evidence digest",
  );

  const replayB = await wRestart.invoke("execution_resolve_recovery", {
    request: { executionId: "sf3_rec_crash_win", operatorConfirmed: true },
  });
  assertCheck(!replayB.ok, "Replay of crash-window resolution refused (already resolved)");

  const freshReq = nodeRequest("sf3_rec_fresh_b", projectId, "execute", 10_000);
  const freshPreview = await requestPreview(wRestart, freshReq);
  const freshRun = await runApproved(wRestart, freshReq, freshPreview);
  assertCheck(
    freshRun.ok && freshRun.data.lifecycle === "completed" && freshRun.data.rpcOutcome === "SUCCEEDED",
    "Fresh workspace execution dispatches after crash-window recovery (unblocked)",
  );
} finally {
  await closeStudioWindow(wRestart, false);
  await closeStudioWindow(wCrash, false);
  await rm(sharedStateDir, { recursive: true, force: true }).catch(() => {});
}

console.log(`PASS Execution recovery resolution real-window acceptance (${passed}/${passed} checks).`);
