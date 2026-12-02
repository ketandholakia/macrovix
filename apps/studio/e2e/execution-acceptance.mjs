// Real-window acceptance for Phase 5 Stage A (T5-09 Stage A, 39-entry ACL).
// All operations are confined to a disposable Studio state folder.
import { chromium } from "playwright";
import { spawn, execFileSync } from "node:child_process";
import { mkdtemp, mkdir, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "..", "..");
const executable = path.join(root, "target", "debug", "macrovix-studio.exe");
const grantHelper = path.join(root, "target", "debug", "examples", "issue_local_grant.exe");
const stateRoot = path.join(process.env.LOCALAPPDATA ?? tmpdir(), "Temp", "macrovix-e2e");
await mkdir(stateRoot, { recursive: true });

const stateDirectory = await mkdtemp(path.join(stateRoot, "macrovix-stagea-state-"));
const webviewDirectory = await mkdtemp(path.join(stateRoot, "macrovix-stagea-webview-"));
const dbPath = path.join(stateDirectory, "studio.sqlite3");
const port = 10_600 + Math.floor(Math.random() * 400);

// Start with Trusted + workbench_write ONLY (no execute_mock yet)
execFileSync(grantHelper, [dbPath, "1"], { stdio: "inherit" });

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

let browser;
let passed = 0;
function assertCheck(cond, message) {
  if (!cond) throw new Error(`FAIL: ${message}`);
  passed += 1;
  console.log(`PASS [${passed}] ${message}`);
}

try {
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
  if (!cdpReady) throw new Error("Timed out waiting for WebView2 CDP port.");

  browser = await chromium.connectOverCDP(`http://127.0.0.1:${port}`);
  const page = browser.contexts()[0].pages()[0];
  await page.waitForSelector('[aria-label="Activity"]', { timeout: 15_000 });
  await page.waitForFunction(() => Boolean(window.__TAURI_INTERNALS__?.invoke));

  const invoke = (cmd, args) =>
    page.evaluate(
      async ({ cmd, args }) => {
        try {
          return { ok: true, value: await window.__TAURI_INTERNALS__.invoke(cmd, args) };
        } catch (err) {
          return { ok: false, error: String(err) };
        }
      },
      { cmd, args },
    );

  // 1. Create disposable project via UI
  await page.getByRole("button", { name: "New Project" }).click();
  await page.locator("ul[aria-label='Project files']").waitFor({ timeout: 20_000 });
  const listed = await invoke("workbench_list_projects", {});
  const projectId = listed.value?.recent?.[0]?.projectId;
  assertCheck(listed.ok && Boolean(projectId), "Created disposable project");

  // 2. Missing execute_mock grant (even with workbench_write) -> refused
  const noGrant = await invoke("execution_run", {
    request: {
      schemaVersion: 1,
      executionId: "e2e_no_grant",
      projectId,
      sessionId: "s1",
      runtime: "mock",
      entryPoint: "Main.Run",
      timeoutMs: 5000,
      permissionProfileId: "prof_mock",
      argumentsSummary: "{}",
      operatorConfirmed: true,
    },
  });
  assertCheck(!noGrant.ok, "Missing execute_mock grant refused");

  // 3. Issue execute_mock grant -> run succeeds & persists
  execFileSync(grantHelper, [dbPath, "1", "execute_mock"], { stdio: "inherit" });
  const okRun = await invoke("execution_run", {
    request: {
      schemaVersion: 1,
      executionId: "e2e_ok_1",
      projectId,
      sessionId: "s1",
      runtime: "mock",
      entryPoint: "Main.Run",
      timeoutMs: 5000,
      permissionProfileId: "prof_mock",
      argumentsSummary: "{}",
      operatorConfirmed: true,
    },
  });
  assertCheck(okRun.ok && okRun.value.rpcOutcome === "SUCCEEDED", "Mock execution succeeded");

  // 4. Reject external/native runtimes, unknown project, and inactive gms_inspect
  for (const badRt of ["dotnet", "python", "javascript", "native"]) {
    const r = await invoke("execution_run", {
      request: {
        schemaVersion: 1,
        executionId: `e2e_bad_${badRt}`,
        projectId,
        sessionId: "s1",
        runtime: badRt,
        entryPoint: "Main.Run",
        timeoutMs: 5000,
        permissionProfileId: "prof_mock",
        argumentsSummary: "{}",
        operatorConfirmed: true,
      },
    });
    assertCheck(!r.ok, `Rejected disallowed runtime '${badRt}'`);
  }
  const unknownProj = await invoke("execution_run", {
    request: {
      schemaVersion: 1,
      executionId: "e2e_bad_proj",
      projectId: "nonexistent_proj",
      sessionId: "s1",
      runtime: "mock",
      entryPoint: "Main.Run",
      timeoutMs: 5000,
      permissionProfileId: "prof_mock",
      argumentsSummary: "{}",
      operatorConfirmed: true,
    },
  });
  assertCheck(!unknownProj.ok, "Unknown project rejected");
  const gmsInspect = await invoke("gms_inspect", { request: { projectId, gmsPath: "lab.gms" } });
  assertCheck(!gmsInspect.ok, "Inactive gms_inspect refused by 39-entry ACL");

  // 5. Structured failure & history persistence
  const failRun = await invoke("execution_run", {
    request: {
      schemaVersion: 1,
      executionId: "e2e_fail_1",
      projectId,
      sessionId: "s1",
      runtime: "mock",
      entryPoint: "mock.fail",
      timeoutMs: 5000,
      permissionProfileId: "prof_mock",
      argumentsSummary: "{}",
      operatorConfirmed: true,
    },
  });
  assertCheck(failRun.ok && failRun.value.rpcOutcome === "FAILED", "Structured mock failure recorded");

  const status = await invoke("execution_status", { request: { projectId } });
  assertCheck(status.ok && status.value.recentRuns.length >= 2, "Execution history persisted in SQLite");

  // 6. Mock debugger lifecycle & VBA unsupported
  const vbaDbg = await invoke("debug_session_start", {
    request: { sessionId: "dbg_vba", projectId, runtime: "vba", entryPoint: "Main.Run", breakpoints: [] },
  });
  assertCheck(vbaDbg.ok && vbaDbg.value.state === "unsupported", "VBA debugger returns unsupported");

  const dbgStart = await invoke("debug_session_start", {
    request: {
      sessionId: "dbg_e2e",
      projectId,
      runtime: "mock",
      entryPoint: "Main.Run",
      breakpoints: [{ id: "bp1", sourcePath: "src/Main.bas", line: 10, verified: true }],
    },
  });
  assertCheck(dbgStart.ok && dbgStart.value.state === "paused", "Mock debugger started paused");

  const dbgInto = await invoke("debug_session_step", {
    request: { sessionId: "dbg_e2e", projectId, action: "stepInto", frameId: 1 },
  });
  assertCheck(dbgInto.ok && dbgInto.value.frames.length === 2, "Mock debugger stepInto added frame");

  const dbgStale = await invoke("debug_session_step", {
    request: { sessionId: "dbg_e2e", projectId, action: "stepOver", frameId: 999 },
  });
  assertCheck(!dbgStale.ok, "Stale debugger frameId refused");

  const dbgTerm = await invoke("debug_session_step", {
    request: { sessionId: "dbg_e2e", projectId, action: "terminate", frameId: 0 },
  });
  assertCheck(dbgTerm.ok && dbgTerm.value.state === "terminated", "Mock debugger terminated");

  // 7. Batch execution & collision policies
  const batch = await invoke("batch_run", {
    request: {
      batchId: "e2e_batch_1",
      projectId,
      runtime: "mock",
      collisionPolicy: "fail",
      items: [
        { itemId: "i1", sourcePath: "src/a.bas", outputPath: "dist/a.out" },
        { itemId: "i2", sourcePath: "src/b.bas", outputPath: "dist/b.out" },
      ],
      existingOutputs: ["dist/a.out"],
      operatorConfirmed: true,
    },
  });
  assertCheck(
    batch.ok && batch.value.completedCount === 1 && batch.value.failedCount === 1,
    "Batch collision policy 'fail' reported partial outcomes",
  );

  // 8. Timeout -> UNKNOWN + recoveryBlocked + unsafe retry prevented
  const timeoutRun = await invoke("execution_run", {
    request: {
      schemaVersion: 1,
      executionId: "e2e_timeout_1",
      projectId,
      sessionId: "s1",
      runtime: "mock",
      entryPoint: "mock.timeout",
      timeoutMs: 5000,
      permissionProfileId: "prof_mock",
      argumentsSummary: "{}",
      operatorConfirmed: true,
    },
  });
  assertCheck(
    timeoutRun.ok && timeoutRun.value.rpcOutcome === "UNKNOWN" && timeoutRun.value.recoveryRequired,
    "Timeout entered UNKNOWN with recoveryRequired",
  );
  const blockedRetry = await invoke("execution_run", {
    request: {
      schemaVersion: 1,
      executionId: "e2e_blocked_after_unknown",
      projectId,
      sessionId: "s1",
      runtime: "mock",
      entryPoint: "Main.Run",
      timeoutMs: 5000,
      permissionProfileId: "prof_mock",
      argumentsSummary: "{}",
      operatorConfirmed: true,
    },
  });
  assertCheck(!blockedRetry.ok, "Unsafe retry blocked while UNKNOWN recovery unresolved");

  // 9. Revoked grant & restricted workspace refusal
  execFileSync(grantHelper, [dbPath, "revoke", "execute_mock"], { stdio: "inherit" });
  const revoked = await invoke("execution_status", { request: { projectId } });
  assertCheck(revoked.ok && revoked.value.recoveryBlocked === true, "Recovery blocked persisted across status");

  execFileSync(grantHelper, [dbPath, "restrict"], { stdio: "inherit" });
  const restrictedBatch = await invoke("batch_run", {
    request: {
      batchId: "e2e_batch_restricted",
      projectId,
      runtime: "mock",
      collisionPolicy: "skip",
      items: [{ itemId: "i1", sourcePath: "src/a.bas", outputPath: "dist/a.out" }],
      existingOutputs: [],
      operatorConfirmed: true,
    },
  });
  assertCheck(!restrictedBatch.ok, "Restricted workspace refused batch execution");

  console.log(`PASS Stage A real-window acceptance (${passed}/${passed} checks).`);
} finally {
  if (browser) await browser.close().catch(() => {});
  child.kill();
  await rm(stateDirectory, { recursive: true, force: true }).catch(() => {});
  await rm(webviewDirectory, { recursive: true, force: true }).catch(() => {});
}
