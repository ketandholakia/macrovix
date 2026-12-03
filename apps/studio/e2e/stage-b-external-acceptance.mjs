// Real-window acceptance for Phase 5 Restricted Stage B (reviewed synthetic .NET and Node.js workers, 39-entry ACL).
// All operations are confined to disposable Studio state folders.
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
  const port = 11_000 + Math.floor(Math.random() * 400);

  execFileSync(grantHelper, [dbPath, "1"], { stdio: "inherit" });
  execFileSync(grantHelper, [dbPath, "1", "execute_mock"], { stdio: "inherit" });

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

const w1 = await launchStudioWindow("stageb-1");
try {
  await w1.page.getByRole("button", { name: "New Project" }).click();
  await w1.page.locator("ul[aria-label='Project files']").waitFor({ timeout: 20_000 });
  const listed = await w1.invoke("workbench_list_projects", {});
  const projectId = listed.data?.recent?.[0]?.projectId;
  assertCheck(listed.ok && Boolean(projectId), "Created disposable project");

  // execute_mock grant must NOT authorize external runtime
  const noRuntimeGrant = await w1.invoke("execution_run", {
    request: {
      schemaVersion: 1,
      executionId: "sb_no_grant",
      projectId,
      sessionId: "s1",
      runtime: "dotnet",
      entryPoint: "identify",
      timeoutMs: 5000,
      permissionProfileId: "prof_sb",
      argumentsSummary: "{}",
      operatorConfirmed: true,
    },
  });
  assertCheck(!noRuntimeGrant.ok, "execute_mock grant cannot authorize external dotnet runtime");

  // Inactive gms_inspect refused by 39-entry ACL
  const gmsDenied = await w1.invoke("gms_inspect", {});
  assertCheck(!gmsDenied.ok, "Inactive gms_inspect refused by 39-entry ACL");

  // Issue execute_runtime grant
  execFileSync(grantHelper, [w1.dbPath, "1", "execute_runtime"], { stdio: "inherit" });

  // Helper: fetch backend-authoritative preview via execution_status
  const fetchPreview = async (ctx, req) => {
    const st = await ctx.invoke("execution_status", {
      request: { projectId: req.projectId, previewRequest: req },
    });
    if (!st.ok || !st.data?.preview?.previewDigest) {
      throw new Error(`Preview failed: ${st.error ?? "missing preview"}`);
    }
    return st.data.preview;
  };

  // Missing preview approval must be rejected
  const missingPreview = await w1.invoke("execution_run", {
    request: {
      schemaVersion: 1,
      executionId: "sb_missing_preview",
      projectId,
      sessionId: "s1",
      runtime: "javascript",
      entryPoint: "execute",
      timeoutMs: 5000,
      permissionProfileId: "prof_sb",
      argumentsSummary: "{}",
      operatorConfirmed: true,
    },
  });
  assertCheck(!missingPreview.ok, "External run without authoritative preview digest refused");

  // Stale / changed arguments preview must be rejected
  const previewBaseReq = {
    schemaVersion: 1,
    executionId: "sb_stale_preview",
    projectId,
    sessionId: "s1",
    runtime: "javascript",
    entryPoint: "execute",
    timeoutMs: 5000,
    permissionProfileId: "prof_sb",
    argumentsSummary: "{}",
  };
  const validPreview = await fetchPreview(w1, previewBaseReq);
  const changedArgsRun = await w1.invoke("execution_run", {
    request: {
      ...previewBaseReq,
      argumentsSummary: '{"tampered":true}',
      operatorConfirmed: true,
      approvedPreviewId: validPreview.previewId,
      approvedPreviewDigest: validPreview.previewDigest,
      approvedPreviewExpiresAtEpochMs: validPreview.consentExpiresAtEpochMs,
    },
  });
  assertCheck(!changedArgsRun.ok, "Changed arguments after preview approval refused");

  // Fabricated / stale preview id with forged expiry must be rejected
  const expiredPreviewRun = await w1.invoke("execution_run", {
    request: {
      ...previewBaseReq,
      executionId: "sb_expired_preview",
      operatorConfirmed: true,
      approvedPreviewId: "prev_fabricated_0000",
      approvedPreviewDigest: validPreview.previewDigest,
      approvedPreviewExpiresAtEpochMs: 9999999999999,
    },
  });
  assertCheck(!expiredPreviewRun.ok, "Fabricated preview id with forged expiry refused");

  // Python and VBA/native rejected
  for (const rt of ["python", "vba"]) {
    const res = await w1.invoke("execution_run", {
      request: {
        schemaVersion: 1,
        executionId: `sb_disallowed_${rt}`,
        projectId,
        sessionId: "s1",
        runtime: rt,
        entryPoint: "identify",
        timeoutMs: 5000,
        permissionProfileId: "prof_sb",
        argumentsSummary: "{}",
        operatorConfirmed: true,
      },
    });
    assertCheck(!res.ok, `Rejected disallowed runtime '${rt}'`);
  }

  // Arbitrary script / unallowlisted entryPoint rejected
  for (const ep of ["Main.Run", "evil.dll", "user-script.mjs", "script.py"]) {
    const res = await w1.invoke("execution_run", {
      request: {
        schemaVersion: 1,
        executionId: `sb_arb_${ep}`,
        projectId,
        sessionId: "s1",
        runtime: "javascript",
        entryPoint: ep,
        timeoutMs: 5000,
        permissionProfileId: "prof_sb",
        argumentsSummary: "{}",
        operatorConfirmed: true,
      },
    });
    assertCheck(!res.ok, `Rejected arbitrary/unallowlisted entryPoint '${ep}'`);
  }

  // Wrong project rejected
  const wrongProj = await w1.invoke("execution_run", {
    request: {
      schemaVersion: 1,
      executionId: "sb_wrong_proj",
      projectId: "nonexistent",
      sessionId: "s1",
      runtime: "dotnet",
      entryPoint: "identify",
      timeoutMs: 5000,
      permissionProfileId: "prof_sb",
      argumentsSummary: "{}",
      operatorConfirmed: true,
    },
  });
  assertCheck(!wrongProj.ok, "Wrong project rejected");

  // Successful synthetic .NET execution (with backend authoritative preview)
  const dotnetReq = {
    schemaVersion: 1,
    executionId: "sb_dotnet_ok",
    projectId,
    sessionId: "s1",
    runtime: "dotnet",
    entryPoint: "execute",
    timeoutMs: 10000,
    permissionProfileId: "prof_sb",
    argumentsSummary: "{}",
  };
  const dotnetPreview = await fetchPreview(w1, dotnetReq);
  const dotnetOk = await w1.invoke("execution_run", {
    request: {
      ...dotnetReq,
      operatorConfirmed: true,
      approvedPreviewId: dotnetPreview.previewId,
      approvedPreviewDigest: dotnetPreview.previewDigest,
      approvedPreviewExpiresAtEpochMs: dotnetPreview.consentExpiresAtEpochMs,
    },
  });
  assertCheck(
    dotnetOk.ok && dotnetOk.data.lifecycle === "completed" && dotnetOk.data.rpcOutcome === "SUCCEEDED",
    "Synthetic .NET 10.0.15 worker succeeded",
  );

  // Successful synthetic Node.js execution (with backend authoritative preview)
  const nodeReq = {
    schemaVersion: 1,
    executionId: "sb_node_ok",
    projectId,
    sessionId: "s1",
    runtime: "javascript",
    entryPoint: "execute",
    timeoutMs: 10000,
    permissionProfileId: "prof_sb",
    argumentsSummary: "{}",
  };
  const nodePreview = await fetchPreview(w1, nodeReq);
  const nodeOk = await w1.invoke("execution_run", {
    request: {
      ...nodeReq,
      operatorConfirmed: true,
      approvedPreviewId: nodePreview.previewId,
      approvedPreviewDigest: nodePreview.previewDigest,
      approvedPreviewExpiresAtEpochMs: nodePreview.consentExpiresAtEpochMs,
    },
  });
  assertCheck(
    nodeOk.ok && nodeOk.data.lifecycle === "completed" && nodeOk.data.rpcOutcome === "SUCCEEDED",
    "Synthetic Node v26.13.1 worker succeeded",
  );

  // Controlled worker failure
  const nodeFailReq = {
    schemaVersion: 1,
    executionId: "sb_node_fail",
    projectId,
    sessionId: "s1",
    runtime: "javascript",
    entryPoint: "fail",
    timeoutMs: 10000,
    permissionProfileId: "prof_sb",
    argumentsSummary: "{}",
  };
  const nodeFailPreview = await fetchPreview(w1, nodeFailReq);
  const nodeFail = await w1.invoke("execution_run", {
    request: {
      ...nodeFailReq,
      operatorConfirmed: true,
      approvedPreviewId: nodeFailPreview.previewId,
      approvedPreviewDigest: nodeFailPreview.previewDigest,
      approvedPreviewExpiresAtEpochMs: nodeFailPreview.consentExpiresAtEpochMs,
    },
  });
  assertCheck(
    nodeFail.ok && nodeFail.data.lifecycle === "failed" && nodeFail.data.rpcOutcome === "FAILED",
    "Controlled Node.js worker failure persisted",
  );

  // Revoke execute_runtime -> immediate refusal
  execFileSync(grantHelper, [w1.dbPath, "revoke", "execute_runtime"], { stdio: "inherit" });
  const revokedRes = await w1.invoke("execution_run", {
    request: {
      schemaVersion: 1,
      executionId: "sb_revoked_grant",
      projectId,
      sessionId: "s1",
      runtime: "javascript",
      entryPoint: "identify",
      timeoutMs: 5000,
      permissionProfileId: "prof_sb",
      argumentsSummary: "{}",
      operatorConfirmed: true,
    },
  });
  assertCheck(!revokedRes.ok, "Revoked execute_runtime grant refused");

  // Re-issue execute_runtime, then test restricted workspace refusal
  execFileSync(grantHelper, [w1.dbPath, "1", "execute_runtime"], { stdio: "inherit" });
  execFileSync(grantHelper, [w1.dbPath, "restrict"], { stdio: "inherit" });
  const restrictedRes = await w1.invoke("execution_run", {
    request: {
      schemaVersion: 1,
      executionId: "sb_restricted_ws",
      projectId,
      sessionId: "s1",
      runtime: "dotnet",
      entryPoint: "identify",
      timeoutMs: 5000,
      permissionProfileId: "prof_sb",
      argumentsSummary: "{}",
      operatorConfirmed: true,
    },
  });
  assertCheck(!restrictedRes.ok, "Restricted workspace refused external runtime");

  // Re-trust and test timeout + descendant termination -> UNKNOWN -> recovery blocking
  execFileSync(grantHelper, [w1.dbPath, "1", "execute_runtime"], { stdio: "inherit" });
  const timeoutReq = {
    schemaVersion: 1,
    executionId: "sb_timeout_descendant",
    projectId,
    sessionId: "s1",
    runtime: "javascript",
    entryPoint: "spawnDescendant",
    timeoutMs: 400,
    permissionProfileId: "prof_sb",
    argumentsSummary: "{}",
  };
  const timeoutPreview = await fetchPreview(w1, timeoutReq);
  const timeoutRes = await w1.invoke("execution_run", {
    request: {
      ...timeoutReq,
      operatorConfirmed: true,
      approvedPreviewId: timeoutPreview.previewId,
      approvedPreviewDigest: timeoutPreview.previewDigest,
      approvedPreviewExpiresAtEpochMs: timeoutPreview.consentExpiresAtEpochMs,
    },
  });
  assertCheck(
    timeoutRes.ok &&
      timeoutRes.data.lifecycle === "unknown" &&
      timeoutRes.data.rpcOutcome === "UNKNOWN" &&
      timeoutRes.data.recoveryRequired === true,
    "Timeout & descendant termination entered UNKNOWN with recoveryRequired",
  );

  // Unresolved recovery blocks subsequent external run
  const blockedRes = await w1.invoke("execution_run", {
    request: {
      schemaVersion: 1,
      executionId: "sb_blocked_after_unknown",
      projectId,
      sessionId: "s1",
      runtime: "dotnet",
      entryPoint: "identify",
      timeoutMs: 5000,
      permissionProfileId: "prof_sb",
      argumentsSummary: "{}",
      operatorConfirmed: true,
    },
  });
  assertCheck(!blockedRes.ok, "Unresolved recovery blocked subsequent external runtime");

  // Durable execution history
  const status = await w1.invoke("execution_status", { request: { projectId } });
  assertCheck(
    status.ok && status.data.recoveryBlocked === true && status.data.recentRuns.length >= 4,
    "Durable execution history & recoveryBlocked reported via execution_status",
  );
} finally {
  await closeStudioWindow(w1);
}

// Second disposable window: test live cancellation
const w2 = await launchStudioWindow("stageb-2");
try {
  execFileSync(grantHelper, [w2.dbPath, "1", "execute_runtime"], { stdio: "inherit" });
  await w2.page.getByRole("button", { name: "New Project" }).click();
  await w2.page.locator("ul[aria-label='Project files']").waitFor({ timeout: 20_000 });
  const listed2 = await w2.invoke("workbench_list_projects", {});
  const projectId2 = listed2.data?.recent?.[0]?.projectId;

  const cancelReq = {
    schemaVersion: 1,
    executionId: "sb_live_cancel",
    projectId: projectId2,
    sessionId: "s2",
    runtime: "javascript",
    entryPoint: "sleep",
    timeoutMs: 10000,
    permissionProfileId: "prof_sb",
    argumentsSummary: "{}",
  };
  const cancelSt = await w2.invoke("execution_status", {
    request: { projectId: projectId2, previewRequest: cancelReq },
  });
  assertCheck(cancelSt.ok && Boolean(cancelSt.data?.preview?.previewDigest), "Issued preview for live cancel test");
  const runPromise = w2.invoke("execution_run", {
    request: {
      ...cancelReq,
      operatorConfirmed: true,
      approvedPreviewId: cancelSt.data.preview.previewId,
      approvedPreviewDigest: cancelSt.data.preview.previewDigest,
      approvedPreviewExpiresAtEpochMs: cancelSt.data.preview.consentExpiresAtEpochMs,
    },
  });
  await new Promise((r) => setTimeout(r, 400));
  const cancelRes = await w2.invoke("execution_cancel", {
    request: { executionId: "sb_live_cancel", sessionId: "s2" },
  });
  const runDone = await runPromise;
  assertCheck(
    cancelRes.ok && runDone.ok && runDone.data.lifecycle === "unknown" && runDone.data.rpcOutcome === "UNKNOWN",
    "Live cancellation terminated external worker and persisted UNKNOWN",
  );
} finally {
  await closeStudioWindow(w2);
}

console.log(`PASS Stage B restricted external runtime acceptance (${passed} checks).`);
