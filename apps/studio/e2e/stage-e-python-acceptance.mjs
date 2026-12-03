// Real-window acceptance for Phase 5 Stage E (Controlled Python 3.13.16 workspace execution, 39-entry ACL).
// All operations are confined to disposable Studio state folders and project directories.
import { chromium } from "playwright";
import { spawn, execFileSync } from "node:child_process";
import { mkdtemp, mkdir, rm, writeFile, readFile, readdir } from "node:fs/promises";
import { existsSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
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

async function launchStudioWindow(tag, reuseDirs = null) {
  const stateDirectory = reuseDirs?.stateDirectory ?? await mkdtemp(path.join(stateRoot, `macrovix-${tag}-state-`));
  const webviewDirectory = reuseDirs?.webviewDirectory ?? await mkdtemp(path.join(stateRoot, `macrovix-${tag}-webview-`));
  const dbPath = path.join(stateDirectory, "studio.sqlite3");
  const port = 11_900 + Math.floor(Math.random() * 400);

  if (!reuseDirs) {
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

async function closeStudioWindow(ctx, cleanup = true) {
  try {
    await ctx.browser?.close();
  } catch {}
  if (ctx.child && !ctx.child.killed) {
    ctx.child.kill("SIGTERM");
    await new Promise((r) => setTimeout(r, 500));
  }
  if (cleanup) {
    await rm(ctx.stateDirectory, { recursive: true, force: true }).catch(() => {});
    await rm(ctx.webviewDirectory, { recursive: true, force: true }).catch(() => {});
  }
}

let w1 = await launchStudioWindow("stagee-py");
let projectId;
let projectRoot;
try {
  // 1. Create disposable project & open Execution view
  await w1.page.getByRole("button", { name: "New Project" }).click();
  await w1.page.locator("ul[aria-label='Project files']").waitFor({ timeout: 20_000 });
  const listed = await w1.invoke("workbench_list_projects", {});
  projectId = listed.data?.recent?.[0]?.projectId;
  const projectsDir = path.join(w1.stateDirectory, "projects");
  const projEntries = await readdir(projectsDir);
  projectRoot = path.join(projectsDir, projEntries[0]);
  assertCheck(listed.ok && Boolean(projectId) && Boolean(projectRoot), "Created disposable project for Stage E Python acceptance");

  await mkdir(path.join(projectRoot, "src"), { recursive: true });
  await writeFile(
    path.join(projectRoot, "src", "helper.py"),
    "import math\ndef compute(n):\n    return math.factorial(n)\n",
  );
  await writeFile(
    path.join(projectRoot, "src", "main.py"),
    "import json, sys, helper\nprint(json.dumps({'flags': [sys.flags.ignore_environment, sys.flags.no_user_site, sys.flags.no_site, sys.flags.dont_write_bytecode], 'site': any('site-packages' in p for p in sys.path), 'val': helper.compute(5), 'args': sys.argv[1:]}))\n",
  );
  await writeFile(path.join(projectRoot, "src", "bad_pkg.py"), "import requests\nprint('x')\n");
  await writeFile(path.join(projectRoot, "src", "bad_dyn.py"), "__import__('os')\n");
  await writeFile(path.join(projectRoot, "src", "fail.py"), "import sys\nprint('fail-stderr', file=sys.stderr)\nsys.exit(9)\n");
  await writeFile(path.join(projectRoot, "src", "hang.py"), "import time\ntime.sleep(30)\n");

  await w1.page.locator('[aria-label="Activity"] button[aria-label="Run"]').click();

  // 2. Select Python runtime in UI and verify authoritative preview loads
  await w1.page.getByLabel("Runtime").selectOption("python");
  await w1.page.getByLabel("Entry Point / Workspace .mjs Path").fill("src/main.py");
  await w1.page.getByLabel("Canonical Arguments (JSON array)").fill('["alpha","beta"]');
  await w1.page.locator(".external-runtime-disclosure", { hasText: "Workspace Python (.py closure)" }).waitFor({ timeout: 10_000 });
  const disclosureText = await w1.page.textContent(".external-runtime-disclosure");
  assertCheck(
    disclosureText?.includes("Workspace Python (.py closure)") &&
      disclosureText?.toLowerCase().includes("31fe10b4ed82a2f960af0ef9931f46a4b84ff286f8b6ffd9dee098cf4f10f17f"),
    "Studio UI loads authoritative Python preview with Mode and verified SHA-256",
  );

  // 3. Preview invalidation on entry/arg/timeout change
  const previewBefore = await w1.page.textContent(".external-runtime-disclosure code");
  await w1.page.getByLabel("Canonical Arguments (JSON array)").fill('["gamma"]');
  await w1.page.waitForFunction(
    (prev) => {
      const el = document.querySelector(".external-runtime-disclosure code");
      return el && el.textContent !== prev;
    },
    previewBefore,
    { timeout: 10_000 },
  );
  const previewAfter = await w1.page.textContent(".external-runtime-disclosure code");
  assertCheck(previewBefore !== previewAfter, "Changing arguments invalidates and refreshes previewId");
  await w1.page.getByLabel("Canonical Arguments (JSON array)").fill('["alpha","beta"]');
  await w1.page.waitForFunction(
    (prev) => {
      const el = document.querySelector(".external-runtime-disclosure code");
      return el && el.textContent !== prev;
    },
    previewAfter,
    { timeout: 10_000 },
  );

  // 4. Execute through real UI confirmation checkbox & button
  const runBtn = w1.page.getByRole("button", { name: "Execute (Restricted External)" });
  assertCheck(await runBtn.isDisabled(), "Execute button disabled before explicit confirmation");
  await w1.page.locator('.external-runtime-disclosure input[type="checkbox"]').check();
  await runBtn.click();
  await w1.page.waitForSelector('[data-testid="execution-logs"], .execution-logs, pre', { timeout: 15_000 }).catch(() => {});
  await w1.page.waitForTimeout(1000);

  const fetchStatus = () => w1.invoke("execution_status", { request: { projectId } });
  const statusAfterUi = await fetchStatus();
  const uiRun = statusAfterUi.data?.recentRuns?.[0];
  assertCheck(
    uiRun && uiRun.runtime === "python" && uiRun.lifecycle === "completed" && uiRun.rpcOutcome === "SUCCEEDED",
    "UI-confirmed Python workspace execution succeeded and persisted",
  );
  assertCheck(!existsSync(path.join(projectRoot, "src", "__pycache__")), "No __pycache__ written to workspace (-B flag)");

  const fetchPreview = (req) => w1.invoke("execution_status", { request: { projectId, previewRequest: req } });
  const baseReq = {
    schemaVersion: 1,
    executionId: "se_e2e_ok",
    projectId,
    sessionId: "sess_e2e",
    runtime: "python",
    entryPoint: "src/main.py",
    timeoutMs: 5000,
    permissionProfileId: "prof_e2e",
    argumentsSummary: '["alpha","beta"]',
  };

  // 5. Verify isolated stdout payload directly via IPC run
  const pOk = await fetchPreview(baseReq);
  assertCheck(pOk.ok && pOk.data.preview.executionMode === "workspacePython", "Backend issued workspacePython preview");
  const rOk = await w1.invoke("execution_run", {
    request: {
      ...baseReq,
      operatorConfirmed: true,
      approvedPreviewId: pOk.data.preview.previewId,
      approvedPreviewDigest: pOk.data.preview.previewDigest,
    },
  });
  const logJoined = (rOk.data?.logs ?? []).map((l) => l.text).join("\n");
  assertCheck(
    rOk.ok &&
      logJoined.includes('"flags": [1, 1, 1, 1]') &&
      logJoined.includes('"site": false') &&
      logJoined.includes('"val": 120') &&
      logJoined.includes('"args": ["alpha", "beta"]'),
    "Python -E -s -S -B isolation, local closure helper, and CLI arguments verified",
  );

  // 6. Replay refused
  const replay = await w1.invoke("execution_run", {
    request: {
      ...baseReq,
      operatorConfirmed: true,
      approvedPreviewId: pOk.data.preview.previewId,
      approvedPreviewDigest: pOk.data.preview.previewDigest,
    },
  });
  assertCheck(!replay.ok, "Consumed Python preview replay refused");

  // 7. Disallowed imports, traversal, dynamic import rejected
  assertCheck(!(await fetchPreview({ ...baseReq, executionId: "se_pkg", entryPoint: "src/bad_pkg.py" })).ok, "External package import (requests) rejected");
  assertCheck(!(await fetchPreview({ ...baseReq, executionId: "se_dyn", entryPoint: "src/bad_dyn.py" })).ok, "Dynamic __import__ rejected");
  assertCheck(!(await fetchPreview({ ...baseReq, executionId: "se_trav", entryPoint: "../escape.py" })).ok, "Parent path traversal rejected");

  // 8. Unconfirmed, source tamper, dep tamper -> zero launches
  const runsBefore = (await fetchStatus()).data.recentRuns.length;
  const pTamper = await fetchPreview({ ...baseReq, executionId: "se_t1" });
  const unconfirmed = await w1.invoke("execution_run", {
    request: {
      ...baseReq,
      executionId: "se_t1",
      operatorConfirmed: false,
      approvedPreviewId: pTamper.data.preview.previewId,
      approvedPreviewDigest: pTamper.data.preview.previewDigest,
    },
  });
  assertCheck(!unconfirmed.ok, "Unconfirmed Python execution refused");

  const origHelper = await readFile(path.join(projectRoot, "src", "helper.py"), "utf8");
  await writeFile(path.join(projectRoot, "src", "helper.py"), `${origHelper}# mod\n`);
  const modDep = await w1.invoke("execution_run", {
    request: {
      ...baseReq,
      executionId: "se_t1",
      operatorConfirmed: true,
      approvedPreviewId: pTamper.data.preview.previewId,
      approvedPreviewDigest: pTamper.data.preview.previewDigest,
    },
  });
  assertCheck(!modDep.ok, "Python dependency modification after preview refused");
  await writeFile(path.join(projectRoot, "src", "helper.py"), origHelper);

  const runsAfterDenials = (await fetchStatus()).data.recentRuns.length;
  assertCheck(runsAfterDenials === runsBefore, "Denied Python requests produced zero worker launches");

  // 9. Revoked grant & restricted workspace
  execFileSync(grantHelper, [w1.dbPath, "revoke", "execute_runtime"], { stdio: "inherit" });
  const pRevoked = await fetchPreview({ ...baseReq, executionId: "se_rev" });
  assertCheck(!pRevoked.ok, "Revoked execute_runtime grant refused for Python preview");
  execFileSync(grantHelper, [w1.dbPath, "1", "execute_runtime"], { stdio: "inherit" });

  // 10. Non-zero exit
  const pFail = await fetchPreview({ ...baseReq, executionId: "se_fail", entryPoint: "src/fail.py" });
  const rFail = await w1.invoke("execution_run", {
    request: {
      ...baseReq,
      executionId: "se_fail",
      entryPoint: "src/fail.py",
      operatorConfirmed: true,
      approvedPreviewId: pFail.data.preview.previewId,
      approvedPreviewDigest: pFail.data.preview.previewDigest,
    },
  });
  assertCheck(rFail.ok && rFail.data.lifecycle === "failed" && rFail.data.errorCode === "WORKER_NONZERO_EXIT", "Python non-zero exit recorded as FAILED");

  // 11. Timeout -> UNKNOWN + recoveryRequired
  const pHang = await fetchPreview({ ...baseReq, executionId: "se_hang", entryPoint: "src/hang.py", timeoutMs: 400 });
  const rHang = await w1.invoke("execution_run", {
    request: {
      ...baseReq,
      executionId: "se_hang",
      entryPoint: "src/hang.py",
      timeoutMs: 400,
      operatorConfirmed: true,
      approvedPreviewId: pHang.data.preview.previewId,
      approvedPreviewDigest: pHang.data.preview.previewDigest,
    },
  });
  assertCheck(
    rHang.ok && rHang.data.lifecycle === "unknown" && rHang.data.rpcOutcome === "UNKNOWN" && rHang.data.recoveryRequired === true,
    "Python timeout terminates Job Object and records UNKNOWN recoveryRequired=true",
  );

  // 12. Native/COM remains blocked
  const nativeBlocked = await w1.invoke("execution_run", {
    request: { ...baseReq, executionId: "se_nat", runtime: "com" },
  });
  assertCheck(!nativeBlocked.ok, "Native COM execution remains blocked");

  // 13. Staging directory cleaned up
  const stageRootDir = path.join(tmpdir(), "macrovix-staged-python");
  const remaining = await readdir(stageRootDir).catch(() => []);
  assertCheck(!remaining.includes("se_e2e_ok"), "Per-execution Python staging directory cleaned up safely");

  // 14. Restart persistence
  const savedDirs = { stateDirectory: w1.stateDirectory, webviewDirectory: w1.webviewDirectory };
  await closeStudioWindow(w1, false);
  w1 = await launchStudioWindow("stagee-py-restart", savedDirs);
  const afterRestart = await w1.invoke("execution_status", { request: { projectId } });
  const hasHang = afterRestart.data?.recentRuns?.some((r) => r.executionId === "se_hang" && r.recoveryRequired === true);
  assertCheck(Boolean(hasHang), "Python execution history and UNKNOWN recovery state persist across restart");

  // 15. Verify exact 42-entry ACL in capabilities/main.json (Stage F1)
  const acl = JSON.parse(await readFile(path.join(root, "apps", "studio", "src-tauri", "capabilities", "main.json"), "utf8"));
  assertCheck(Array.isArray(acl.permissions) && acl.permissions.length === 42, "capabilities/main.json ACL remains exact 42 entries");
} finally {
  await closeStudioWindow(w1, true);
}

console.log(`PASS Stage E Python workspace acceptance (${passed} checks).`);
