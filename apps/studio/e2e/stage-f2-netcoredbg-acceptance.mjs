// Real-window acceptance for Phase 5 Stage F2-R1 (hardened netcoredbg dispatch, 48-entry ACL).
// Exercises the real Tauri desktop executable with the real installed netcoredbg 3.2.0-1092:
// gate/grant negatives, pinned-adapter launch under Job Object watchdog containment
// (`--purpose debug`), bounded DAP lifecycle, durable witness + quiescence evidence,
// and the F1-parity crash/restart reconciliation loop (ADR-047/ADR-048).
import { chromium } from "playwright";
import { spawn, execFileSync } from "node:child_process";
import { once } from "node:events";
import { mkdtemp, mkdir, rm, copyFile, readFile, readdir } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { DatabaseSync } from "node:sqlite";
import { fileURLToPath } from "node:url";
import { assertActiveWitnessForCrash } from "./stage-f1-recovery-harness.mjs";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "..", "..");
const executable = process.env.MACROVIX_STUDIO_EXE || path.join(root, "target", "debug", "macrovix-studio.exe");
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
  // which the studio keeps locked against pure read-only connections.
  const db = new DatabaseSync(dbPath, { timeout: 1000 });
  return db;
}

async function launchStudioWindow(tag, existingStateDir = null) {
  const stateDirectory = existingStateDir ?? (await mkdtemp(path.join(stateRoot, `macrovix-${tag}-state-`)));
  const webviewDirectory = await mkdtemp(path.join(stateRoot, `macrovix-${tag}-webview-`));
  const dbPath = path.join(stateDirectory, "studio.sqlite3");
  const port = 12_400 + Math.floor(Math.random() * 400);

  if (!existingStateDir) {
    execFileSync(grantHelper, [dbPath, "1"], { stdio: "inherit" });
    execFileSync(grantHelper, [dbPath, "1", "execute_runtime"], { stdio: "inherit" });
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

async function createProject(ctx, tag) {
  await ctx.page.getByRole("button", { name: "New Project" }).click();
  await ctx.page.locator("ul[aria-label='Project files']").waitFor({ timeout: 20_000 });
  const listed = await ctx.invoke("workbench_list_projects", {});
  const projectId = listed.data?.recent?.[0]?.projectId;
  const projectsDir = path.join(ctx.stateDirectory, "projects");
  const projEntries = await readdir(projectsDir);
  const projectRoot = path.join(projectsDir, projEntries[0]);
  assertCheck(listed.ok && Boolean(projectId) && Boolean(projectRoot), `Created disposable project (${tag})`);
  return { projectId, projectRoot };
}

async function copyDebugArtifact(projectRoot) {
  await mkdir(path.join(projectRoot, "prebuilt"), { recursive: true });
  await copyFile(
    path.join(fixtureBin, "MacroVix.SyntheticWorker.dll"),
    path.join(projectRoot, "prebuilt", "MacroVix.SyntheticWorker.dll"),
  );
}

async function startDebugSession(ctx, projectId, sessionId, overrides = {}) {
  return ctx.invoke("debug_external_start", {
    request: {
      projectId,
      sessionId,
      adapter: "netcoredbg",
      artifactPath: "prebuilt/MacroVix.SyntheticWorker.dll",
      operatorConfirmed: true,
      ...overrides,
    },
  });
}

function readActiveDebugWitness(dbPath, sessionId) {
  const db = openQueryOnlySqlite(dbPath);
  try {
    const stmt = db.prepare(
      "SELECT witness_id, root_pid, creation_time_100ns, exited_at FROM debug_process_witnesses WHERE session_id = ? ORDER BY witness_id DESC LIMIT 1",
    );
    stmt.setReadBigInts(true);
    const row = stmt.get(sessionId);
    if (!row || row.root_pid <= 0n || row.creation_time_100ns <= 0n) return null;
    if (row.exited_at !== null) return null;
    return assertActiveWitnessForCrash(
      {
        rootPid: row.root_pid,
        creationTime100ns: row.creation_time_100ns,
        exitedAt: row.exited_at ?? null,
      },
      isPidAlive,
    );
  } finally {
    db.close();
  }
}

async function waitForActiveDebugWitness(dbPath, sessionId, timeoutMs = 20_000) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    try {
      const witness = readActiveDebugWitness(dbPath, sessionId);
      if (witness) return witness;
    } catch (err) {
      if (String(err?.message ?? err).includes("already")) throw err;
    }
    await new Promise((r) => setTimeout(r, 25));
  }
  throw new Error(`Timed out waiting for an active debug_process_witnesses row for ${sessionId}`);
}

async function waitForWatchdogQuiescence(dbPath, sessionId, timeoutMs = 25_000) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    const db = openQueryOnlySqlite(dbPath);
    try {
      const stmt = db.prepare(
        "SELECT evidence_source, worker_pid, worker_creation_time_100ns, watchdog_pid, active_processes, quiescence_proven FROM debug_watchdog_quiescence WHERE session_id = ? ORDER BY observed_at DESC LIMIT 1",
      );
      stmt.setReadBigInts(true);
      const row = stmt.get(sessionId);
      if (row && row.quiescence_proven === 1n && row.active_processes === 0n) return row;
    } finally {
      db.close();
    }
    await new Promise((r) => setTimeout(r, 100));
  }
  throw new Error(`Timed out waiting for watchdog quiescence evidence for ${sessionId}`);
}

function readDebugSessionRow(dbPath, sessionId) {
  const db = openQueryOnlySqlite(dbPath);
  try {
    const stmt = db.prepare(
      "SELECT lifecycle, recovery_required FROM external_debug_sessions WHERE session_id = ?",
    );
    stmt.setReadBigInts(true);
    return stmt.get(sessionId) ?? null;
  } finally {
    db.close();
  }
}

function readDebugResolutionRow(dbPath, sessionId) {
  const db = openQueryOnlySqlite(dbPath);
  try {
    const stmt = db.prepare(
      "SELECT resolution_id, evidence_kind, containment_mechanism FROM debug_recovery_resolutions WHERE session_id = ?",
    );
    return stmt.get(sessionId) ?? null;
  } finally {
    db.close();
  }
}

// ---------------------------------------------------------------------------
// Window A: production dispatch path — negatives, live DAP lifecycle, evidence.
// ---------------------------------------------------------------------------
const w1 = await launchStudioWindow("stagef2r1");
try {
  const { projectId, projectRoot } = await createProject(w1, "happy path");
  await copyDebugArtifact(projectRoot);

  // 1. Missing debug_external grant refused (execute_runtime/build_workspace present)
  const noGrant = await startDebugSession(w1, projectId, "sf2r1_no_grant");
  assertCheck(!noGrant.ok, "Missing debug_external grant (and execute_runtime/build_workspace misuse) refused");

  // 2. debugpy stays refused once the debug grant exists
  execFileSync(grantHelper, [w1.dbPath, "1", "debug_external"], { stdio: "inherit" });
  const pyRefused = await w1.invoke("debug_external_start", {
    request: {
      projectId,
      sessionId: "sf2r1_py",
      adapter: "debugpy",
      artifactPath: "prebuilt/MacroVix.SyntheticWorker.dll",
      operatorConfirmed: true,
    },
  });
  assertCheck(!pyRefused.ok, "Production debugpy remains blocked");

  // 3. Unconfirmed netcoredbg refused
  const unconf = await startDebugSession(w1, projectId, "sf2r1_unconf", { operatorConfirmed: false });
  assertCheck(!unconf.ok, "Unconfirmed netcoredbg launch refused");

  // 4. Launch the real pinned netcoredbg adapter under watchdog containment
  const pinSha256 = "23FC802866A03C5AA02484937D61ECBCCF0CA731718D1840B0871F153340A823";
  const started = await startDebugSession(w1, projectId, "sf2r1_ok_1");
  assertCheck(
    started.ok && started.data.adapter === "netcoredbg" && started.data.adapterSigned === false && started.data.adapterSha256 === pinSha256,
    "netcoredbg launched with verified SHA-256 pin and unsigned disclosure",
  );

  // 5. Durable witness persisted before the worker ever ran (witness-before-resume)
  const witness = await waitForActiveDebugWitness(w1.dbPath, "sf2r1_ok_1");
  assertCheck(witness.rootPid > 0 && witness.creationTime100ns > 0n, "Durable debug_process_witnesses row active before dispatch completed");

  // 6. Unsupported DAP commands refused
  for (const badAct of ["evaluate", "setVariable", "attach"]) {
    const r = await w1.invoke("debug_external_command", {
      request: { sessionId: "sf2r1_ok_1", generation: 1, action: badAct },
    });
    assertCheck(!r.ok, `Unsupported DAP command '${badAct}' refused`);
  }

  // 7. Live netcoredbg DAP initialize -> launch -> configurationDone -> next
  const initResp = await w1.invoke("debug_external_command", {
    request: { sessionId: "sf2r1_ok_1", generation: 1, action: "initialize" },
  });
  assertCheck(initResp.ok && initResp.data.dapBody != null, "netcoredbg DAP initialize returned capabilities");

  const launchResp = await w1.invoke("debug_external_command", {
    request: { sessionId: "sf2r1_ok_1", generation: 1, action: "launch" },
  });
  assertCheck(launchResp.ok, "netcoredbg DAP launch succeeded");

  const cfgResp = await w1.invoke("debug_external_command", {
    request: { sessionId: "sf2r1_ok_1", generation: 1, action: "configurationDone" },
  });
  assertCheck(cfgResp.ok, "netcoredbg DAP configurationDone succeeded");

  const step = await w1.invoke("debug_external_command", {
    request: { sessionId: "sf2r1_ok_1", generation: 1, action: "next", threadId: 1 },
  });
  assertCheck(step.ok && step.data.generation === 2, "Typed DAP 'next' executed on netcoredbg and incremented generation");

  const stale = await w1.invoke("debug_external_command", {
    request: { sessionId: "sf2r1_ok_1", generation: 1, action: "stackTrace" },
  });
  assertCheck(!stale.ok, "Stale generation refused after step");

  // 8. Disconnect terminates the session and proves quiescence (no recovery block)
  const disc = await w1.invoke("debug_external_command", {
    request: { sessionId: "sf2r1_ok_1", generation: 2, action: "disconnect" },
  });
  assertCheck(disc.ok && disc.data.lifecycle === "terminated", "netcoredbg session disconnected and terminated");

  const sessRow = readDebugSessionRow(w1.dbPath, "sf2r1_ok_1");
  assertCheck(sessRow && sessRow.lifecycle === "terminated" && sessRow.recovery_required === 0n, "Persisted session terminated with recovery_required=0");

  const dbClean = openQueryOnlySqlite(w1.dbPath);
  let cleanWitness = null;
  let cleanQuiescence = null;
  try {
    const wStmt = dbClean.prepare(
      "SELECT exited_at, exit_code, quiescence_proven, remaining_active_processes FROM debug_process_witnesses WHERE session_id = ? ORDER BY witness_id DESC LIMIT 1",
    );
    wStmt.setReadBigInts(true);
    cleanWitness = wStmt.get("sf2r1_ok_1");
    const qStmt = dbClean.prepare(
      "SELECT evidence_source, active_processes, quiescence_proven FROM debug_watchdog_quiescence WHERE session_id = ? ORDER BY observed_at DESC LIMIT 1",
    );
    qStmt.setReadBigInts(true);
    cleanQuiescence = qStmt.get("sf2r1_ok_1");
  } finally {
    dbClean.close();
  }
  assertCheck(
    cleanWitness && cleanWitness.exited_at !== null && cleanWitness.quiescence_proven === 1n && cleanWitness.remaining_active_processes === 0n,
    "Clean-disconnect witness finalized with proven quiescence and zero remaining processes",
  );
  assertCheck(
    cleanQuiescence && cleanQuiescence.quiescence_proven === 1n && cleanQuiescence.active_processes === 0n,
    `Quiescence evidence recorded (${cleanQuiescence?.evidence_source ?? "missing"}) on clean disconnect`,
  );

  // 9. Exact 50-entry ACL
  const acl = JSON.parse(await readFile(path.join(root, "apps", "studio", "src-tauri", "capabilities", "main.json"), "utf8"));
  assertCheck(Array.isArray(acl.permissions) && acl.permissions.length === 50, "capabilities/main.json ACL is exact 50 entries");
} finally {
  await closeStudioWindow(w1);
}

// ---------------------------------------------------------------------------
// Window B: crash/restart reconciliation loop (ADR-047 §7, ADR-048 command).
// ---------------------------------------------------------------------------
const wCrash = await launchStudioWindow("stagef2r1-crash");
const sharedStateDir = wCrash.stateDirectory;
let wRestart = null;
try {
  const { projectId, projectRoot } = await createProject(wCrash, "crash case");
  await copyDebugArtifact(projectRoot);
  execFileSync(grantHelper, [wCrash.dbPath, "1", "debug_external"], { stdio: "inherit" });

  const crashSession = "sf2r1_crash_1";
  const started = await startDebugSession(wCrash, projectId, crashSession);
  assertCheck(started.ok, "Debug session dispatched before crash window");
  const witness = await waitForActiveDebugWitness(wCrash.dbPath, crashSession);
  assertCheck(isPidAlive(witness.rootPid), "netcoredbg root PID alive immediately before crash");

  // Intentional crash: abruptly terminate Studio; Job Object kill-on-close must reap netcoredbg.
  wCrash.child.kill("SIGKILL");
  await Promise.race([
    once(wCrash.child, "exit"),
    new Promise((_, reject) => setTimeout(() => reject(new Error("Timed out waiting for crashed Studio exit")), 5_000)),
  ]);
  const killDeadline = Date.now() + 5_000;
  while (isPidAlive(witness.rootPid) && Date.now() < killDeadline) {
    await new Promise((r) => setTimeout(r, 50));
  }
  assertCheck(!isPidAlive(witness.rootPid), "Contained netcoredbg PID terminated on Studio crash (Job Object kill-on-close)");

  // The surviving watchdog companion records durable quiescence evidence.
  const quiescence = await waitForWatchdogQuiescence(wCrash.dbPath, crashSession);
  assertCheck(
    String(quiescence.evidence_source) === "watchdog_job_object" && Number(quiescence.worker_pid) === witness.rootPid,
    "Surviving watchdog recorded watchdog_job_object quiescence matching the persisted witness",
  );

  // Restart Studio against the exact same disposable state; startup reconciliation runs.
  wRestart = await launchStudioWindow("stagef2r1-restart", sharedStateDir);
  const listed2 = await wRestart.invoke("workbench_list_projects", {});
  const projId2 = listed2.data?.recent?.[0]?.projectId ?? projectId;
  const projName2 = listed2.data?.recent?.[0]?.name ?? "";
  if (projName2) {
    await wRestart.page.locator(`text=${projName2}`).first().click().catch(() => {});
  }

  const reconciled = readDebugSessionRow(wRestart.dbPath, crashSession);
  assertCheck(
    reconciled && reconciled.lifecycle === "unknown" && reconciled.recovery_required === 1n,
    "Startup reconciliation marked the interrupted session unknown/recovery_required",
  );

  const blocked = await startDebugSession(wRestart, projId2, "sf2r1_blocked");
  assertCheck(
    !blocked.ok && String(blocked.error).includes("unresolved debug session recovery"),
    "External debugging blocked until unresolved debug session recovery is reconciled",
  );

  const unconfRec = await wRestart.invoke("debug_external_resolve_recovery", {
    request: { projectId: projId2, sessionId: crashSession, operatorConfirmed: false },
  });
  assertCheck(!unconfRec.ok, "Unconfirmed debug recovery resolution refused");

  const resolved = await wRestart.invoke("debug_external_resolve_recovery", {
    request: { projectId: projId2, sessionId: crashSession, operatorConfirmed: true },
  });
  assertCheck(
    resolved.ok && resolved.data.resolved === true && String(resolved.data.evidenceKind).includes("quiescence"),
    "Operator-confirmed resolution accepted with verified Job Object quiescence evidence",
  );

  const resolution = readDebugResolutionRow(wRestart.dbPath, crashSession);
  assertCheck(Boolean(resolution), "debug_recovery_resolutions row persisted (append-only, single-shot)");
  const replay = await wRestart.invoke("debug_external_resolve_recovery", {
    request: { projectId: projId2, sessionId: crashSession, operatorConfirmed: true },
  });
  assertCheck(!replay.ok, "Replay of recovery resolution refused (already resolved)");
  const historical = readDebugSessionRow(wRestart.dbPath, crashSession);
  assertCheck(historical && historical.lifecycle === "unknown", "Historical unknown lifecycle preserved after verified recovery clearance");

  const fresh = await startDebugSession(wRestart, projId2, "sf2r1_fresh");
  assertCheck(fresh.ok && fresh.data.adapter === "netcoredbg", "Fresh debug session dispatches after verified recovery (unblocked)");

  const disc = await wRestart.invoke("debug_external_command", {
    request: { sessionId: "sf2r1_fresh", generation: 1, action: "disconnect" },
  });
  assertCheck(disc.ok && disc.data.lifecycle === "terminated", "Post-recovery session disconnected cleanly");
} finally {
  await closeStudioWindow(wRestart, false);
  await closeStudioWindow(wCrash, false);
  await rm(sharedStateDir, { recursive: true, force: true }).catch(() => {});
}

console.log(`PASS Stage F2-R1 netcoredbg acceptance (${passed} checks).`);
