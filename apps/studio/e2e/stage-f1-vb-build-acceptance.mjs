// Real-window acceptance for Phase 5 Stage F1-R8 (controlled VB.NET workspace build extension; ACL unchanged at 50).
import { chromium } from "playwright";
import { spawn, execFileSync } from "node:child_process";
import { mkdtemp, mkdir, rm, writeFile, readFile, readdir } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { createHash } from "node:crypto";
import { DatabaseSync } from "node:sqlite";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "..", "..");
const executable = process.env.MACROVIX_STUDIO_EXE || path.join(root, "target", "debug", "macrovix-studio.exe");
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
  const port = 12_100 + Math.floor(Math.random() * 400);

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
  let launchDiagnostics = "";
  child.on("error", (error) => { launchDiagnostics = String(error); });
  for (const stream of [child.stdout, child.stderr]) {
    stream.on("data", (chunk) => { launchDiagnostics = (launchDiagnostics + chunk.toString()).slice(-16_384); });
  }

  const deadline = Date.now() + 25_000;
  let cdpReady = false;
  let connectionDiagnostic = "No CDP response";
  while (Date.now() < deadline) {
    if (child.exitCode !== null) break;
    try {
      const res = await fetch(`http://127.0.0.1:${port}/json/version`);
      if (res.ok) {
        cdpReady = true;
        break;
      }
      connectionDiagnostic = `HTTP ${res.status}`;
    } catch (error) {
      connectionDiagnostic = `${error.message}; ${error.cause?.code ?? ""} ${error.cause?.message ?? ""}`;
    }
    await new Promise((r) => setTimeout(r, 250));
  }
  if (!cdpReady) {
    if (child.pid && child.exitCode === null) child.kill("SIGTERM");
    throw new Error(`WebView2 CDP unavailable (Studio exit ${child.exitCode}; ${connectionDiagnostic}): ${launchDiagnostics}`);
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

const w1 = await launchStudioWindow("stagef1vb");
try {
  await w1.page.getByRole("button", { name: "New Project" }).click();
  await w1.page.locator("ul[aria-label='Project files']").waitFor({ timeout: 20_000 });
  const listed = await w1.invoke("workbench_list_projects", {});
  const projectId = listed.data?.recent?.[0]?.projectId;
  const projectsDir = path.join(w1.stateDirectory, "projects");
  const projEntries = await readdir(projectsDir);
  const projectRoot = path.join(projectsDir, projEntries[0]);
  assertCheck(listed.ok && Boolean(projectId) && Boolean(projectRoot), "Created disposable project");

  const executionSentinel = path.join(w1.stateDirectory, "vb-build-must-not-execute.txt");
  const programSource = `Option Strict On\nImports System.IO\nModule Program\n    Sub Main()\n        System.IO.File.WriteAllText(${JSON.stringify(executionSentinel)}, "EXECUTED")\n        Console.WriteLine(Util.Add(2, 3))\n    End Sub\nEnd Module\n`;
  await writeFile(path.join(projectRoot, "src", "Program.vb"), programSource);
  await writeFile(
    path.join(projectRoot, "src", "Util.vb"),
    "Option Strict On\nModule Util\n    Public Function Add(a As Integer, b As Integer) As Integer\n        Return a + b\n    End Function\nEnd Module\n",
  );
  await writeFile(
    path.join(projectRoot, "src", "Bad.vb"),
    "Option Strict On\nModule Broken\n    Sub Main()\n        Console.WriteLine(UndefinedName)\n    End Sub\nEnd Module\n",
  );

  const baseReq = {
    projectId,
    buildId: "sf1vb_b1",
    assemblyName: "StageF1VbApp",
    targetFramework: "net10.0",
    sourceRelPaths: ["src/Program.vb", "src/Util.vb"],
    timeoutMs: 30000,
  };

  // 1. Missing build_workspace grant refused (execute_runtime cannot authorize build)
  const noGrant = await w1.invoke("build_workspace_preview", { request: baseReq });
  assertCheck(!noGrant.ok, "Missing build_workspace grant (and execute_runtime misuse) refused");

  // 2. Issue build_workspace grant -> preview & actual multi-file VB.NET compilation succeeds
  execFileSync(grantHelper, [w1.dbPath, "1", "build_workspace"], { stdio: "inherit" });
  const prevOk = await w1.invoke("build_workspace_preview", { request: baseReq });
  assertCheck(
    prevOk.ok &&
      prevOk.data.generatedCsproj.includes("src/Program.vb") &&
      prevOk.data.generatedCsproj.includes("src/Util.vb"),
    "Backend issued controlled VB.NET build preview for multiple .vb files",
  );
  const runOk = await w1.invoke("build_workspace_run", {
    request: { projectId, buildId: "sf1vb_b1", previewId: prevOk.data.previewId, operatorConfirmed: true },
  });
  assertCheck(
    runOk.ok &&
      runOk.data.lifecycle === "completed" &&
      runOk.data.outputManifest?.dllSha256?.length === 64 &&
      runOk.data.outputManifest?.runtimeconfigSha256?.length === 64 &&
      runOk.data.outputManifest?.depsSha256?.length === 64,
    "Actual multi-file VB.NET compilation succeeded and returned verified output manifest",
  );
  for (const [fileKey, hashKey] of [["dllPath", "dllSha256"], ["runtimeconfigPath", "runtimeconfigSha256"], ["depsPath", "depsSha256"]]) {
    const actualHash = createHash("sha256").update(await readFile(runOk.data.outputManifest[fileKey])).digest("hex");
    assertCheck(actualHash.toLowerCase() === runOk.data.outputManifest[hashKey].toLowerCase(), `${fileKey} matches its manifest hash`);
  }
  let sentinelMissing = false;
  try { await readFile(executionSentinel); } catch (error) {
    if (error.code !== "ENOENT") throw error;
    sentinelMissing = true;
  }
  assertCheck(sentinelMissing, "Build did not execute the compiled assembly");
  const database = new DatabaseSync(w1.dbPath, { readOnly: true });
  let stagingDirName = "";
  try {
    const persisted = database.prepare("SELECT lifecycle, recovery_required, staging_dir_name FROM build_runs WHERE build_id = ?").get("sf1vb_b1");
    assertCheck(persisted?.lifecycle === "completed" && persisted.recovery_required === 0, "Successful VB.NET build outcome persisted");
    stagingDirName = persisted?.staging_dir_name ?? "";
    const consent = database.prepare("SELECT COUNT(*) AS count FROM build_consents WHERE consumed_build_id = ? AND consumed_at IS NOT NULL").get("sf1vb_b1");
    assertCheck(consent.count === 1, "Exactly one consumed build consent persisted");
  } finally { database.close(); }
  assertCheck(
    Boolean(stagingDirName) &&
      stagingDirName.startsWith("csb_stg_") &&
      !stagingDirName.includes("sf1vb_b1"),
    "Build ran under an unpredictable backend staging directory",
  );
  const stagedVbproj = path.join(process.env.TEMP ?? tmpdir(), "macrovix-stagef1-build", stagingDirName, "StageF1VbApp.vbproj");
  const stagedProjectText = await readFile(stagedVbproj, "utf8");
  assertCheck(
    stagedProjectText.includes('<Compile Include="src/Program.vb" />') &&
      stagedProjectText.includes('<Compile Include="src/Util.vb" />'),
    "Staged project file is a backend-generated .vbproj binding the .vb sources",
  );

  // 3. Mixed C#/VB sets and traversal refused at preview
  const mixed = await w1.invoke("build_workspace_preview", {
    request: { ...baseReq, buildId: "sf1vb_mix", sourceRelPaths: ["src/Program.vb", "src/Util.cs"] },
  });
  assertCheck(!mixed.ok, "Mixed C#/VB source set refused");

  const trav = await w1.invoke("build_workspace_preview", {
    request: { ...baseReq, buildId: "sf1vb_trav", sourceRelPaths: ["../escape.vb"] },
  });
  assertCheck(!trav.ok, "Parent path traversal refused for VB.NET sources");

  // 4. Source substitution after preview refused
  const mutationPreview = await w1.invoke("build_workspace_preview", { request: { ...baseReq, buildId: "sf1vb_mut" } });
  assertCheck(mutationPreview.ok, "Source-substitution preview issued");
  await writeFile(path.join(projectRoot, "src", "Program.vb"), "' changed after preview\n");
  const mutation = await w1.invoke("build_workspace_run", {
    request: { projectId, buildId: "sf1vb_mut", previewId: mutationPreview.data.previewId, operatorConfirmed: true },
  });
  assertCheck(!mutation.ok, "Source substitution after preview refused");
  await writeFile(path.join(projectRoot, "src", "Program.vb"), programSource);

  // 5. VB compiler diagnostics on Bad.vb
  const prevBad = await w1.invoke("build_workspace_preview", {
    request: { ...baseReq, buildId: "sf1vb_bad", sourceRelPaths: ["src/Bad.vb"] },
  });
  const runBad = await w1.invoke("build_workspace_run", {
    request: { projectId, buildId: "sf1vb_bad", previewId: prevBad.data.previewId, operatorConfirmed: true },
  });
  const badDiag = runBad.ok ? runBad.data.diagnostics?.[0] : undefined;
  assertCheck(
    runBad.ok && runBad.data.lifecycle === "failed" &&
      runBad.data.diagnostics.length > 0 &&
      badDiag?.severity === "error" && String(badDiag?.code ?? "").startsWith("BC"),
    "VB compiler error diagnostics returned cleanly",
  );

  // 6. Replay refused
  const replay = await w1.invoke("build_workspace_run", {
    request: { projectId, buildId: "sf1vb_bad", previewId: prevBad.data.previewId, operatorConfirmed: true },
  });
  assertCheck(!replay.ok, "Consumed build preview replay refused");

  // 7. UI Build tab renders
  await w1.page.locator('[aria-label="Activity"] button[aria-label="Run"]').click();
  await w1.page.getByRole("button", { name: "Build" }).click();
  await w1.page.locator('[aria-label="C# Workspace Build (Stage F1)"]').waitFor({ timeout: 10_000 });
  assertCheck(true, "Studio Build tab renders Stage F1 controls");

  // 8. Exact 50-entry ACL (unchanged by the VB.NET extension)
  const acl = JSON.parse(await readFile(path.join(root, "apps", "studio", "src-tauri", "capabilities", "main.json"), "utf8"));
  assertCheck(Array.isArray(acl.permissions) && acl.permissions.length === 50, "capabilities/main.json ACL is exact 50 entries");
} finally {
  await closeStudioWindow(w1);
}

console.log(`PASS Stage F1-R8 VB.NET build acceptance (${passed} checks).`);
