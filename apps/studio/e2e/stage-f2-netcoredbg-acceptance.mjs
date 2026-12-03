// Real-window acceptance for Phase 5 Stage F2 (netcoredbg-only external debugging, 44-entry ACL).
import { chromium } from "playwright";
import { spawn, execFileSync } from "node:child_process";
import { mkdtemp, mkdir, rm, copyFile, readFile, readdir } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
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

async function launchStudioWindow(tag) {
  const stateDirectory = await mkdtemp(path.join(stateRoot, `macrovix-${tag}-state-`));
  const webviewDirectory = await mkdtemp(path.join(stateRoot, `macrovix-${tag}-webview-`));
  const dbPath = path.join(stateDirectory, "studio.sqlite3");
  const port = 12_200 + Math.floor(Math.random() * 400);

  execFileSync(grantHelper, [dbPath, "1"], { stdio: "inherit" });
  execFileSync(grantHelper, [dbPath, "1", "execute_runtime"], { stdio: "inherit" });
  execFileSync(grantHelper, [dbPath, "1", "build_workspace"], { stdio: "inherit" });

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
  if (ctx.child && !ctx.child.killed) {
    ctx.child.kill("SIGTERM");
    await new Promise((r) => setTimeout(r, 500));
  }
  await rm(ctx.stateDirectory, { recursive: true, force: true }).catch(() => {});
  await rm(ctx.webviewDirectory, { recursive: true, force: true }).catch(() => {});
}

const w1 = await launchStudioWindow("stagef2");
try {
  await w1.page.getByRole("button", { name: "New Project" }).click();
  await w1.page.locator("ul[aria-label='Project files']").waitFor({ timeout: 20_000 });
  const listed = await w1.invoke("workbench_list_projects", {});
  const projectId = listed.data?.recent?.[0]?.projectId;
  const projectsDir = path.join(w1.stateDirectory, "projects");
  const projEntries = await readdir(projectsDir);
  const projectRoot = path.join(projectsDir, projEntries[0]);
  assertCheck(listed.ok && Boolean(projectId) && Boolean(projectRoot), "Created disposable project");

  await mkdir(path.join(projectRoot, "prebuilt"), { recursive: true });
  await copyFile(
    path.join(fixtureBin, "MacroVix.SyntheticWorker.dll"),
    path.join(projectRoot, "prebuilt", "MacroVix.SyntheticWorker.dll"),
  );

  // 1. Missing debug_external grant refused (even with execute_runtime & build_workspace)
  const noGrant = await w1.invoke("debug_external_start", {
    request: {
      projectId,
      sessionId: "sf2_no_grant",
      adapter: "netcoredbg",
      artifactPath: "prebuilt/MacroVix.SyntheticWorker.dll",
      operatorConfirmed: true,
    },
  });
  assertCheck(!noGrant.ok, "Missing debug_external grant (and execute_runtime/build_workspace misuse) refused");

  // 2. Issue debug_external grant -> debugpy still refused
  execFileSync(grantHelper, [w1.dbPath, "1", "debug_external"], { stdio: "inherit" });
  const pyRefused = await w1.invoke("debug_external_start", {
    request: {
      projectId,
      sessionId: "sf2_py",
      adapter: "debugpy",
      artifactPath: "prebuilt/MacroVix.SyntheticWorker.dll",
      operatorConfirmed: true,
    },
  });
  assertCheck(!pyRefused.ok, "Production debugpy remains blocked");

  // 3. Unconfirmed netcoredbg refused
  const unconf = await w1.invoke("debug_external_start", {
    request: {
      projectId,
      sessionId: "sf2_unconf",
      adapter: "netcoredbg",
      artifactPath: "prebuilt/MacroVix.SyntheticWorker.dll",
      operatorConfirmed: false,
    },
  });
  assertCheck(!unconf.ok, "Unconfirmed netcoredbg launch refused");

  // 4. Valid netcoredbg launch
  const started = await w1.invoke("debug_external_start", {
    request: {
      projectId,
      sessionId: "sf2_ok_1",
      adapter: "netcoredbg",
      artifactPath: "prebuilt/MacroVix.SyntheticWorker.dll",
      operatorConfirmed: true,
    },
  });
  assertCheck(
    started.ok &&
      started.data.adapter === "netcoredbg" &&
      started.data.adapterSigned === false &&
      started.data.adapterSha256 === "23FC802866A03C5AA02484937D61ECBCCF0CA731718D1840B0871F153340A823",
    "netcoredbg launched with verified SHA-256 and unsigned disclosure",
  );

  // 5. Unsupported DAP commands refused
  for (const badAct of ["evaluate", "setVariable", "attach"]) {
    const r = await w1.invoke("debug_external_command", {
      request: { sessionId: "sf2_ok_1", generation: 1, action: badAct },
    });
    assertCheck(!r.ok, `Unsupported DAP command '${badAct}' refused`);
  }

  // 6. Real netcoredbg DAP initialize -> launch -> configurationDone -> next -> disconnect
  const initResp = await w1.invoke("debug_external_command", {
    request: { sessionId: "sf2_ok_1", generation: 1, action: "initialize" },
  });
  assertCheck(initResp.ok && initResp.data.dapBody != null, "netcoredbg DAP initialize returned capabilities");

  const launchResp = await w1.invoke("debug_external_command", {
    request: { sessionId: "sf2_ok_1", generation: 1, action: "launch" },
  });
  assertCheck(launchResp.ok, "netcoredbg DAP launch succeeded");

  const cfgResp = await w1.invoke("debug_external_command", {
    request: { sessionId: "sf2_ok_1", generation: 1, action: "configurationDone" },
  });
  assertCheck(cfgResp.ok, "netcoredbg DAP configurationDone succeeded");

  const step = await w1.invoke("debug_external_command", {
    request: { sessionId: "sf2_ok_1", generation: 1, action: "next", threadId: 1 },
  });
  assertCheck(step.ok && step.data.generation === 2, "Typed DAP 'next' executed on netcoredbg and incremented generation");

  const stale = await w1.invoke("debug_external_command", {
    request: { sessionId: "sf2_ok_1", generation: 1, action: "stackTrace" },
  });
  assertCheck(!stale.ok, "Stale generation refused after step");

  // 7. Disconnect terminates session
  const disc = await w1.invoke("debug_external_command", {
    request: { sessionId: "sf2_ok_1", generation: 2, action: "disconnect" },
  });
  assertCheck(disc.ok && disc.data.lifecycle === "terminated", "netcoredbg session disconnected and terminated");

  // 8. Exact 45-entry ACL
  const acl = JSON.parse(await readFile(path.join(root, "apps", "studio", "src-tauri", "capabilities", "main.json"), "utf8"));
  assertCheck(Array.isArray(acl.permissions) && acl.permissions.length === 45, "capabilities/main.json ACL is exact 45 entries");
} finally {
  await closeStudioWindow(w1);
}

console.log(`PASS Stage F2 netcoredbg acceptance (${passed} checks).`);
