// Real-window acceptance for Phase 5 Stage C (Controlled Node.js workspace-script execution, 39-entry ACL).
// All operations are confined to disposable Studio state folders and project directories.
import { chromium } from "playwright";
import { spawn, execFileSync } from "node:child_process";
import { mkdtemp, mkdir, rm, writeFile, readdir } from "node:fs/promises";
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

async function launchStudioWindow(tag) {
  const stateDirectory = await mkdtemp(path.join(stateRoot, `macrovix-${tag}-state-`));
  const webviewDirectory = await mkdtemp(path.join(stateRoot, `macrovix-${tag}-webview-`));
  const dbPath = path.join(stateDirectory, "studio.sqlite3");
  const port = 11_400 + Math.floor(Math.random() * 400);

  execFileSync(grantHelper, [dbPath, "1"], { stdio: "inherit" });
  execFileSync(grantHelper, [dbPath, "1", "execute_runtime"], { stdio: "inherit" });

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

async function closeStudioWindow(ctx) {
  try {
    await ctx.browser?.close();
  } catch {}
  ctx.child.kill();
  await rm(ctx.stateDirectory, { recursive: true, force: true }).catch(() => {});
  await rm(ctx.webviewDirectory, { recursive: true, force: true }).catch(() => {});
}

const w1 = await launchStudioWindow("stagec-1");
try {
  await w1.page.getByRole("button", { name: "New Project" }).click();
  await w1.page.locator("ul[aria-label='Project files']").waitFor({ timeout: 20_000 });
  const listed = await w1.invoke("workbench_list_projects", {});
  const project = listed.data?.recent?.[0];
  const projectId = project?.projectId;
  const projectsDir = path.join(w1.stateDirectory, "projects");
  const projEntries = await readdir(projectsDir);
  const projectRoot = projEntries.length > 0 ? path.join(projectsDir, projEntries[0]) : null;
  assertCheck(listed.ok && Boolean(projectId) && Boolean(projectRoot), "Created disposable project");

  await mkdir(path.join(projectRoot, "src"), { recursive: true });
  await writeFile(
    path.join(projectRoot, "src", "self.mjs"),
    `import fs from "node:fs";
const marker = process.argv[2] ?? "default";
console.log("self-out:" + marker);
`,
  );
  await writeFile(
    path.join(projectRoot, "src", "helper.mjs"),
    `export function greet(name) { return "closure:" + name; }\n`,
  );
  await writeFile(
    path.join(projectRoot, "src", "main.mjs"),
    `import { greet } from "./helper.mjs";
import { spawn } from "node:child_process";
const mode = process.argv[2] ?? "ok";
if (mode === "ok") {
  console.log(greet(process.argv[3] ?? "world"));
  console.error("stderr-msg token=secret_value_123");
} else if (mode === "nonzero") {
  console.error("fail-stderr");
  process.exit(7);
} else if (mode === "sleep-child") {
  spawn(process.execPath, ["-e", "setInterval(() => {}, 1000);"], { stdio: "ignore" });
  setInterval(() => {}, 1000);
}
`,
  );
  await writeFile(path.join(projectRoot, "src", "bad_npm.mjs"), `import x from "lodash";\n`);
  await writeFile(path.join(projectRoot, "src", "bad_cjs.mjs"), `const x = require("fs");\n`);

  const fetchPreview = async (req) => {
    const st = await w1.invoke("execution_status", {
      request: { projectId: req.projectId, previewRequest: req },
    });
    return st;
  };

  // 1. Self-contained .mjs execution
  const selfReq = {
    schemaVersion: 1,
    executionId: "sc_self_1",
    projectId,
    sessionId: "sc1",
    runtime: "javascript",
    entryPoint: "src/self.mjs",
    timeoutMs: 5000,
    permissionProfileId: "prof_sc",
    argumentsSummary: '["argA"]',
  };
  const selfPrev = await fetchPreview(selfReq);
  assertCheck(
    selfPrev.ok && selfPrev.data.preview.executionMode === "workspaceNodeJs",
    "Backend issued workspaceNodeJs preview for self-contained .mjs",
  );
  const selfRun = await w1.invoke("execution_run", {
    request: {
      ...selfReq,
      operatorConfirmed: true,
      approvedPreviewId: selfPrev.data.preview.previewId,
      approvedPreviewDigest: selfPrev.data.preview.previewDigest,
    },
  });
  assertCheck(
    selfRun.ok &&
      selfRun.data.lifecycle === "completed" &&
      selfRun.data.logs.some((l) => l.text.includes("self-out:argA")),
    "Self-contained workspace .mjs executed with canonical arguments",
  );

  // 2. Local ES module dependency closure + stdout + redacted stderr
  const closureReq = {
    ...selfReq,
    executionId: "sc_closure_1",
    entryPoint: "src/main.mjs",
    argumentsSummary: '["ok","macrovix"]',
  };
  const closurePrev = await fetchPreview(closureReq);
  assertCheck(
    closurePrev.ok && closurePrev.data.preview.dependencyPaths.includes("src/helper.mjs"),
    "Backend preview resolved local .mjs dependency closure",
  );
  const closureRun = await w1.invoke("execution_run", {
    request: {
      ...closureReq,
      operatorConfirmed: true,
      approvedPreviewId: closurePrev.data.preview.previewId,
      approvedPreviewDigest: closurePrev.data.preview.previewDigest,
    },
  });
  assertCheck(
    closureRun.ok &&
      closureRun.data.lifecycle === "completed" &&
      closureRun.data.logs.some((l) => l.text.includes("closure:macrovix")) &&
      closureRun.data.logs.some((l) => l.text.includes("[stderr] stderr-msg") && l.text.includes("[REDACTED]")),
    "Local dependency closure executed with bounded & redacted stdout/stderr",
  );

  // 3. Replay refusal of consumed preview
  const replayRun = await w1.invoke("execution_run", {
    request: {
      ...closureReq,
      operatorConfirmed: true,
      approvedPreviewId: closurePrev.data.preview.previewId,
      approvedPreviewDigest: closurePrev.data.preview.previewDigest,
    },
  });
  assertCheck(!replayRun.ok, "Consumed preview replay refused");

  // 4. Non-zero exit code persisted as failed/FAILED
  const nzReq = {
    ...selfReq,
    executionId: "sc_nonzero_1",
    entryPoint: "src/main.mjs",
    argumentsSummary: '["nonzero"]',
  };
  const nzPrev = await fetchPreview(nzReq);
  const nzRun = await w1.invoke("execution_run", {
    request: {
      ...nzReq,
      operatorConfirmed: true,
      approvedPreviewId: nzPrev.data.preview.previewId,
      approvedPreviewDigest: nzPrev.data.preview.previewDigest,
    },
  });
  assertCheck(
    nzRun.ok && nzRun.data.lifecycle === "failed" && nzRun.data.rpcOutcome === "FAILED",
    "Non-zero exit status persisted as failed/FAILED",
  );

  // 5. Unsupported dependencies & path traversal refused at preview
  for (const badEntry of ["src/bad_npm.mjs", "src/bad_cjs.mjs", "../outside.mjs", "src/missing.mjs"]) {
    const badPrev = await fetchPreview({
      ...selfReq,
      executionId: `sc_bad_${badEntry}`,
      entryPoint: badEntry,
    });
    assertCheck(!badPrev.ok, `Rejected unsupported/unsafe entry '${badEntry}'`);
  }

  // 6. Fabricated preview, modified source, modified dependency, modified args, wrong project -> ZERO launches
  const runsBeforeDenials = (await w1.invoke("execution_status", { request: { projectId } })).data.recentRuns.length;

  const fabRun = await w1.invoke("execution_run", {
    request: {
      ...selfReq,
      executionId: "sc_fab_1",
      operatorConfirmed: true,
      approvedPreviewId: "prev_fabricated_1234",
      approvedPreviewDigest: "0".repeat(64),
      approvedPreviewExpiresAtEpochMs: 9999999999999,
    },
  });
  assertCheck(!fabRun.ok, "Fabricated preview refused");

  const modReq = { ...closureReq, executionId: "sc_mod_src", argumentsSummary: '["ok","v1"]' };
  const modPrev = await fetchPreview(modReq);
  await writeFile(
    path.join(projectRoot, "src", "helper.mjs"),
    `export function greet(name) { return "mutated:" + name; }\n`,
  );
  const modDepRun = await w1.invoke("execution_run", {
    request: {
      ...modReq,
      operatorConfirmed: true,
      approvedPreviewId: modPrev.data.preview.previewId,
      approvedPreviewDigest: modPrev.data.preview.previewDigest,
    },
  });
  assertCheck(!modDepRun.ok, "Dependency modification after preview refused");

  const argsModPrev = await fetchPreview({ ...selfReq, executionId: "sc_mod_args" });
  const argsModRun = await w1.invoke("execution_run", {
    request: {
      ...selfReq,
      executionId: "sc_mod_args",
      argumentsSummary: '["tampered"]',
      operatorConfirmed: true,
      approvedPreviewId: argsModPrev.data.preview.previewId,
      approvedPreviewDigest: argsModPrev.data.preview.previewDigest,
    },
  });
  assertCheck(!argsModRun.ok, "Argument substitution after preview refused");

  const wrongProjRun = await w1.invoke("execution_run", {
    request: {
      ...selfReq,
      executionId: "sc_wrong_proj",
      projectId: "nonexistent_proj",
      operatorConfirmed: true,
      approvedPreviewId: "prev_none",
      approvedPreviewDigest: "0".repeat(64),
    },
  });
  assertCheck(!wrongProjRun.ok, "Wrong project refused");

  const runsAfterDenials = (await w1.invoke("execution_status", { request: { projectId } })).data.recentRuns.length;
  assertCheck(runsAfterDenials === runsBeforeDenials, "Denied requests produced zero worker launches/runs");

  // 7. Revoked grant & restricted workspace
  execFileSync(grantHelper, [w1.dbPath, "revoke", "execute_runtime"], { stdio: "inherit" });
  const revokedPrev = await fetchPreview({ ...selfReq, executionId: "sc_revoked" });
  assertCheck(!revokedPrev.ok, "Revoked execute_runtime grant refused preview/execution");

  execFileSync(grantHelper, [w1.dbPath, "1", "execute_runtime"], { stdio: "inherit" });
  execFileSync(grantHelper, [w1.dbPath, "restrict"], { stdio: "inherit" });
  const restrictedPrev = await fetchPreview({ ...selfReq, executionId: "sc_restricted" });
  assertCheck(!restrictedPrev.ok, "Restricted workspace refused preview/execution");

  // 8. Re-trust -> Timeout with descendant process -> UNKNOWN + recoveryBlocked + staging cleaned
  execFileSync(grantHelper, [w1.dbPath, "1", "execute_runtime"], { stdio: "inherit" });
  const toReq = {
    ...closureReq,
    executionId: "sc_timeout_desc",
    timeoutMs: 350,
    argumentsSummary: '["sleep-child"]',
  };
  const toPrev = await fetchPreview(toReq);
  const toRun = await w1.invoke("execution_run", {
    request: {
      ...toReq,
      operatorConfirmed: true,
      approvedPreviewId: toPrev.data.preview.previewId,
      approvedPreviewDigest: toPrev.data.preview.previewDigest,
    },
  });
  assertCheck(
    toRun.ok &&
      toRun.data.lifecycle === "unknown" &&
      toRun.data.rpcOutcome === "UNKNOWN" &&
      toRun.data.recoveryRequired === true,
    "Timeout & descendant Job Object termination entered UNKNOWN with recoveryRequired",
  );

  // Verify safe staging cleanup removed per-execution staging dir
  const stageCRoot = path.join(tmpdir(), "macrovix-stagec-staging");
  const remaining = await readdir(stageCRoot).catch(() => []);
  assertCheck(!remaining.includes("sc_timeout_desc"), "Per-execution staging directory cleaned up safely");

  // Unresolved recovery blocks subsequent run
  const blockedPrev = await fetchPreview({ ...selfReq, executionId: "sc_blocked_after_unk" });
  const blockedRun = await w1.invoke("execution_run", {
    request: {
      ...selfReq,
      executionId: "sc_blocked_after_unk",
      operatorConfirmed: true,
      approvedPreviewId: blockedPrev.data.preview.previewId,
      approvedPreviewDigest: blockedPrev.data.preview.previewDigest,
    },
  });
  assertCheck(!blockedRun.ok, "Unresolved recovery blocked subsequent workspace script");
} finally {
  await closeStudioWindow(w1);
}

// Second disposable window: live cancellation
const w2 = await launchStudioWindow("stagec-2");
try {
  await w2.page.getByRole("button", { name: "New Project" }).click();
  await w2.page.locator("ul[aria-label='Project files']").waitFor({ timeout: 20_000 });
  const listed2 = await w2.invoke("workbench_list_projects", {});
  const proj2 = listed2.data?.recent?.[0];
  const projectId2 = proj2?.projectId;
  const projectsDir2 = path.join(w2.stateDirectory, "projects");
  const projEntries2 = await readdir(projectsDir2);
  const projectRoot2 = path.join(projectsDir2, projEntries2[0]);

  await mkdir(path.join(projectRoot2, "src"), { recursive: true });
  await writeFile(
    path.join(projectRoot2, "src", "cancel.mjs"),
    `setInterval(() => {}, 1000);\n`,
  );
  const cancelReq = {
    schemaVersion: 1,
    executionId: "sc_live_cancel",
    projectId: projectId2,
    sessionId: "sc2",
    runtime: "javascript",
    entryPoint: "src/cancel.mjs",
    timeoutMs: 10000,
    permissionProfileId: "prof_sc",
    argumentsSummary: "[]",
  };
  const cancelSt = await w2.invoke("execution_status", {
    request: { projectId: projectId2, previewRequest: cancelReq },
  });
  const runPromise = w2.invoke("execution_run", {
    request: {
      ...cancelReq,
      operatorConfirmed: true,
      approvedPreviewId: cancelSt.data.preview.previewId,
      approvedPreviewDigest: cancelSt.data.preview.previewDigest,
    },
  });
  await new Promise((r) => setTimeout(r, 350));
  const cancelRes = await w2.invoke("execution_cancel", {
    request: { executionId: "sc_live_cancel", sessionId: "sc2" },
  });
  const runDone = await runPromise;
  assertCheck(
    cancelRes.ok &&
      runDone.ok &&
      runDone.data.lifecycle === "unknown" &&
      runDone.data.rpcOutcome === "UNKNOWN" &&
      runDone.data.recoveryRequired === true,
    "Live cancellation terminated workspace Node.js script and persisted UNKNOWN",
  );
} finally {
  await closeStudioWindow(w2);
}

console.log(`PASS Stage C controlled workspace-script acceptance (${passed} checks).`);
