// Real-window acceptance for Phase 5 Stage F3 (Mixed-runtime external batch, 45-entry ACL).
import { chromium } from "playwright";
import { spawn, execFileSync } from "node:child_process";
import { mkdtemp, mkdir, rm, copyFile, writeFile, readFile, readdir } from "node:fs/promises";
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
  const port = 12_300 + Math.floor(Math.random() * 400);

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

const w1 = await launchStudioWindow("stagef3");
try {
  await w1.page.getByRole("button", { name: "New Project" }).click();
  await w1.page.locator("ul[aria-label='Project files']").waitFor({ timeout: 20_000 });
  const listed = await w1.invoke("workbench_list_projects", {});
  const projectId = listed.data?.recent?.[0]?.projectId;
  const projectsDir = path.join(w1.stateDirectory, "projects");
  const projEntries = await readdir(projectsDir);
  const projectRoot = path.join(projectsDir, projEntries[0]);
  assertCheck(listed.ok && Boolean(projectId) && Boolean(projectRoot), "Created disposable project");

  await mkdir(path.join(projectRoot, "src"), { recursive: true });
  await mkdir(path.join(projectRoot, "prebuilt"), { recursive: true });
  await writeFile(path.join(projectRoot, "src", "b.mjs"), "console.log('NODE_BATCH_OK');\n");
  await writeFile(path.join(projectRoot, "src", "b.py"), "print('PY_BATCH_OK')\n");
  await writeFile(path.join(projectRoot, "src", "hang.py"), "import time\ntime.sleep(30)\n");
  for (const f of ["MacroVix.SyntheticWorker.dll", "MacroVix.SyntheticWorker.runtimeconfig.json", "MacroVix.SyntheticWorker.deps.json"]) {
    await copyFile(path.join(fixtureBin, f), path.join(projectRoot, "prebuilt", f));
  }

  // 1. Mixed-runtime batch (Node.js + Prebuilt .NET + Python)
  const mixed = await w1.invoke("batch_external_run", {
    request: {
      projectId,
      batchId: "sf3_mix_1",
      maxConcurrency: 2,
      operatorConfirmed: true,
      collisionPolicy: "skip",
      existingOutputs: [],
      items: [
        { itemId: "node_1", runtime: "javascript", entryPoint: "src/b.mjs", timeoutMs: 5000, argumentsSummary: "[]" },
        { itemId: "dotnet_1", runtime: "dotnet", entryPoint: "prebuilt/MacroVix.SyntheticWorker.dll", timeoutMs: 5000, argumentsSummary: "[]" },
        { itemId: "py_1", runtime: "python", entryPoint: "src/b.py", timeoutMs: 5000, argumentsSummary: "[]" },
      ],
    },
  });
  assertCheck(
    mixed.ok &&
      mixed.data.outcomes.length === 3 &&
      mixed.data.outcomes.every((o) => o.lifecycle === "completed" && o.rpcOutcome === "SUCCEEDED"),
    "Actual mixed-runtime batch (Node.js + Prebuilt .NET + Python) succeeded",
  );

  // 2. Unconfirmed, excessive concurrency, duplicate item refused
  const unconf = await w1.invoke("batch_external_run", {
    request: { projectId, batchId: "sf3_unconf", maxConcurrency: 2, operatorConfirmed: false, collisionPolicy: "fail", existingOutputs: [], items: [] },
  });
  assertCheck(!unconf.ok, "Unconfirmed external batch refused");

  const badConc = await w1.invoke("batch_external_run", {
    request: { projectId, batchId: "sf3_conc", maxConcurrency: 3, operatorConfirmed: true, collisionPolicy: "fail", existingOutputs: [], items: [] },
  });
  assertCheck(!badConc.ok, "Excessive concurrency (>2) refused");

  // 3. UNKNOWN halts remaining items
  const unk = await w1.invoke("batch_external_run", {
    request: {
      projectId,
      batchId: "sf3_unk",
      maxConcurrency: 2,
      operatorConfirmed: true,
      collisionPolicy: "fail",
      existingOutputs: [],
      items: [
        { itemId: "hang_1", runtime: "python", entryPoint: "src/hang.py", timeoutMs: 400, argumentsSummary: "[]" },
        { itemId: "after_1", runtime: "javascript", entryPoint: "src/b.mjs", timeoutMs: 5000, argumentsSummary: "[]" },
      ],
    },
  });
  assertCheck(
    unk.ok && unk.data.haltedOnUnknown === true && unk.data.outcomes[1].rpcOutcome === "NOT_DISPATCHED",
    "UNKNOWN item halts remaining batch items",
  );

  // 4. Exact 45-entry ACL
  const acl = JSON.parse(await readFile(path.join(root, "apps", "studio", "src-tauri", "capabilities", "main.json"), "utf8"));
  assertCheck(Array.isArray(acl.permissions) && acl.permissions.length === 45, "capabilities/main.json ACL is exact 45 entries");
} finally {
  await closeStudioWindow(w1);
}

console.log(`PASS Stage F3 external batch acceptance (${passed} checks).`);
