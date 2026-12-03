// Real-window acceptance for Phase 5 Stage D (Controlled prebuilt .NET workspace execution, 39-entry ACL).
// All operations are confined to disposable Studio state folders and project directories.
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
  const port = 11_800 + Math.floor(Math.random() * 400);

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

async function copyPrebuiltFixture(destDir) {
  await mkdir(destDir, { recursive: true });
  for (const fname of [
    "MacroVix.SyntheticWorker.dll",
    "MacroVix.SyntheticWorker.runtimeconfig.json",
    "MacroVix.SyntheticWorker.deps.json",
  ]) {
    await copyFile(path.join(fixtureBin, fname), path.join(destDir, fname));
  }
}

const w1 = await launchStudioWindow("staged-1");
try {
  await w1.page.getByRole("button", { name: "New Project" }).click();
  await w1.page.locator("ul[aria-label='Project files']").waitFor({ timeout: 20_000 });
  const listed = await w1.invoke("workbench_list_projects", {});
  const projectId = listed.data?.recent?.[0]?.projectId;
  const projectsDir = path.join(w1.stateDirectory, "projects");
  const projEntries = await readdir(projectsDir);
  const projectRoot = path.join(projectsDir, projEntries[0]);
  assertCheck(listed.ok && Boolean(projectId) && Boolean(projectRoot), "Created disposable project");

  const prebuiltDir = path.join(projectRoot, "prebuilt");
  await copyPrebuiltFixture(prebuiltDir);

  const fetchPreview = async (req) =>
    w1.invoke("execution_status", { request: { projectId: req.projectId, previewRequest: req } });

  // 1. Valid prebuilt .NET preview + execution (SyntheticWorker exits 0 on EOF stdin)
  const okReq = {
    schemaVersion: 1,
    executionId: "sd_ok_1",
    projectId,
    sessionId: "sd1",
    runtime: "dotnet",
    entryPoint: "prebuilt/MacroVix.SyntheticWorker.dll",
    timeoutMs: 10000,
    permissionProfileId: "prof_sd",
    argumentsSummary: '["arg1"]',
  };
  const okPrev = await fetchPreview(okReq);
  assertCheck(
    okPrev.ok &&
      okPrev.data.preview.executionMode === "workspacePrebuiltDotNet" &&
      okPrev.data.preview.dependencyPaths.includes("MacroVix.SyntheticWorker.runtimeconfig.json") &&
      okPrev.data.preview.dependencyPaths.includes("MacroVix.SyntheticWorker.deps.json"),
    "Backend issued workspacePrebuiltDotNet preview with .runtimeconfig.json & .deps.json",
  );
  const okRun = await w1.invoke("execution_run", {
    request: {
      ...okReq,
      operatorConfirmed: true,
      approvedPreviewId: okPrev.data.preview.previewId,
      approvedPreviewDigest: okPrev.data.preview.previewDigest,
    },
  });
  assertCheck(
    okRun.ok && okRun.data.lifecycle === "completed" && okRun.data.rpcOutcome === "SUCCEEDED",
    "Prebuilt .NET workspace assembly executed and persisted completed/SUCCEEDED",
  );

  // 2. Consumed preview replay refused
  const replay = await w1.invoke("execution_run", {
    request: {
      ...okReq,
      operatorConfirmed: true,
      approvedPreviewId: okPrev.data.preview.previewId,
      approvedPreviewDigest: okPrev.data.preview.previewDigest,
    },
  });
  assertCheck(!replay.ok, "Consumed prebuilt .NET preview replay refused");

  // 3. Unsupported RID, probing path, and missing dependency rejected at preview
  const badRidDir = path.join(projectRoot, "bad_rid");
  await copyPrebuiltFixture(badRidDir);
  const depsJson = JSON.parse(await readFile(path.join(badRidDir, "MacroVix.SyntheticWorker.deps.json"), "utf8"));
  depsJson.runtimeTarget.name = ".NETCoreApp,Version=v10.0/linux-x64";
  await writeFile(path.join(badRidDir, "MacroVix.SyntheticWorker.deps.json"), JSON.stringify(depsJson));
  assertCheck(
    !(await fetchPreview({ ...okReq, executionId: "sd_bad_rid", entryPoint: "bad_rid/MacroVix.SyntheticWorker.dll" })).ok,
    "Unsupported RID (.NETCoreApp,Version=v10.0/linux-x64) rejected",
  );

  const badProbeDir = path.join(projectRoot, "bad_probe");
  await copyPrebuiltFixture(badProbeDir);
  const rcJson = JSON.parse(await readFile(path.join(badProbeDir, "MacroVix.SyntheticWorker.runtimeconfig.json"), "utf8"));
  rcJson.runtimeOptions.additionalProbingPaths = ["C:\\evil\\probe"];
  await writeFile(path.join(badProbeDir, "MacroVix.SyntheticWorker.runtimeconfig.json"), JSON.stringify(rcJson));
  assertCheck(
    !(await fetchPreview({ ...okReq, executionId: "sd_bad_probe", entryPoint: "bad_probe/MacroVix.SyntheticWorker.dll" })).ok,
    "Unsupported additionalProbingPaths rejected",
  );

  const missingDepDir = path.join(projectRoot, "missing_dep");
  await copyPrebuiltFixture(missingDepDir);
  await rm(path.join(missingDepDir, "MacroVix.SyntheticWorker.deps.json"));
  assertCheck(
    !(await fetchPreview({ ...okReq, executionId: "sd_missing_dep", entryPoint: "missing_dep/MacroVix.SyntheticWorker.dll" })).ok,
    "Missing .deps.json dependency rejected",
  );

  // 4. Dependency modification & assembly modification after preview -> zero launches
  const runsBeforeDenials = (await w1.invoke("execution_status", { request: { projectId } })).data.recentRuns.length;

  const modDepDir = path.join(projectRoot, "mod_dep");
  await copyPrebuiltFixture(modDepDir);
  const modDepReq = { ...okReq, executionId: "sd_mod_dep", entryPoint: "mod_dep/MacroVix.SyntheticWorker.dll" };
  const modDepPrev = await fetchPreview(modDepReq);
  await writeFile(path.join(modDepDir, "MacroVix.SyntheticWorker.runtimeconfig.json"), await readFile(path.join(modDepDir, "MacroVix.SyntheticWorker.runtimeconfig.json"), "utf8") + "\n");
  const modDepRun = await w1.invoke("execution_run", {
    request: {
      ...modDepReq,
      operatorConfirmed: true,
      approvedPreviewId: modDepPrev.data.preview.previewId,
      approvedPreviewDigest: modDepPrev.data.preview.previewDigest,
    },
  });
  assertCheck(!modDepRun.ok, "Dependency modification after preview refused");

  const modDllReq = { ...okReq, executionId: "sd_mod_dll", entryPoint: "mod_dep/MacroVix.SyntheticWorker.dll" };
  const modDllPrev = await fetchPreview(modDllReq);
  await writeFile(path.join(modDepDir, "MacroVix.SyntheticWorker.dll"), Buffer.from("corrupted-dll"));
  const modDllRun = await w1.invoke("execution_run", {
    request: {
      ...modDllReq,
      operatorConfirmed: true,
      approvedPreviewId: modDllPrev.data.preview.previewId,
      approvedPreviewDigest: modDllPrev.data.preview.previewDigest,
    },
  });
  assertCheck(!modDllRun.ok, "Assembly modification after preview refused");

  const runsAfterDenials = (await w1.invoke("execution_status", { request: { projectId } })).data.recentRuns.length;
  assertCheck(runsAfterDenials === runsBeforeDenials, "Denied requests produced zero worker launches");

  // 5. Revoked grant & restricted workspace
  execFileSync(grantHelper, [w1.dbPath, "revoke", "execute_runtime"], { stdio: "inherit" });
  assertCheck(!(await fetchPreview({ ...okReq, executionId: "sd_revoked" })).ok, "Revoked execute_runtime grant refused");
  execFileSync(grantHelper, [w1.dbPath, "1", "execute_runtime"], { stdio: "inherit" });

  // 6. Verify per-execution staging directory cleaned up safely
  const stageDRoot = path.join(tmpdir(), "macrovix-staged-dotnet");
  const remaining = await readdir(stageDRoot).catch(() => []);
  assertCheck(!remaining.includes("sd_ok_1"), "Per-execution .NET staging directory cleaned up safely");
} finally {
  await closeStudioWindow(w1);
}

console.log(`PASS Stage D prebuilt .NET workspace acceptance (${passed} checks).`);
