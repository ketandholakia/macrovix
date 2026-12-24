// Shared helpers for F1 packaged release qualification (see README.md).
// A release build always uses the real application data directory, so these
// scripts write projects, build history and grants there. Back it up first.
import { execFileSync, spawn } from "node:child_process";
import { once } from "node:events";
import { createHash } from "node:crypto";
import { existsSync } from "node:fs";
import { mkdir, mkdtemp, readFile, rm } from "node:fs/promises";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import path from "node:path";
import { DatabaseSync } from "node:sqlite";
import { fileURLToPath } from "node:url";

export const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "..");
const { chromium } = createRequire(path.join(root, "apps", "studio", "package.json"))("playwright");

export const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
export const sha256File = async (file) => createHash("sha256").update(await readFile(file)).digest("hex");

export function createChecks() {
  const checks = {
    passed: 0,
    check(condition, message) {
      if (!condition) throw new Error(`FAIL: ${message}`);
      checks.passed += 1;
      console.log(`PASS [${checks.passed}] ${message}`);
    },
  };
  return checks;
}

/** Validate the environment before anything is launched or written. */
export function preflight() {
  const executable = process.env.MACROVIX_STUDIO_EXE;
  const dataDirectory = process.env.MACROVIX_APP_DATA_DIR;
  if (!executable || !dataDirectory) {
    throw new Error("Set MACROVIX_STUDIO_EXE (extracted macrovix-studio.exe) and MACROVIX_APP_DATA_DIR (its data directory).");
  }
  if (!existsSync(executable)) throw new Error(`Studio executable not found: ${executable}`);

  // Only a debug build honors MACROVIX_DATA_DIR. Anything else opens the real
  // directory whatever we pass, so the two must agree.
  const isDebugBuild = path.resolve(executable).toLowerCase().startsWith(path.join(root, "target", "debug").toLowerCase());
  const realDirectory = path.join(process.env.LOCALAPPDATA ?? "", "com.macrovix.studio");
  if (!isDebugBuild && path.resolve(dataDirectory).toLowerCase() !== path.resolve(realDirectory).toLowerCase()) {
    throw new Error(`A release build always uses ${realDirectory}; MACROVIX_APP_DATA_DIR must name it.`);
  }

  const grantHelper = path.join(root, "target", "debug", "examples", "issue_local_grant.exe");
  if (!existsSync(grantHelper)) {
    throw new Error("Grant helper missing. Build it: cargo build --locked -p macrovix-workbench --example issue_local_grant");
  }
  const running = execFileSync("tasklist", ["/FI", "IMAGENAME eq macrovix-studio.exe", "/NH"], { encoding: "utf8" });
  if (running.toLowerCase().includes("macrovix-studio.exe")) {
    throw new Error("Close every MacroVix Studio window first.");
  }
  return { executable, dataDirectory, grantHelper, dbPath: path.join(dataDirectory, "studio.sqlite3") };
}

export function issueGrant(env, scope, action = "1") {
  execFileSync(env.grantHelper, [env.dbPath, action, scope], { stdio: "inherit" });
}

export function revokeGrants(env) {
  for (const scope of ["build_workspace", "execute_runtime", "workbench_write"]) {
    try {
      issueGrant(env, scope, "revoke");
    } catch (error) {
      console.error(`WARNING: could not revoke ${scope}: ${error.message}`);
    }
  }
}

export function query(dbPath, sql, ...parameters) {
  const db = new DatabaseSync(dbPath, { timeout: 2000 });
  try {
    db.exec("PRAGMA query_only = ON;");
    const statement = db.prepare(sql);
    statement.setReadBigInts(true);
    return statement.all(...parameters);
  } finally {
    db.close();
  }
}

export async function launchStudio(env, executable = env.executable) {
  await mkdir(env.dataDirectory, { recursive: true });
  const webviewDirectory = await mkdtemp(path.join(tmpdir(), "macrovix-qualify-webview-"));
  const port = 12_700 + Math.floor(Math.random() * 400);
  const child = spawn(executable, [], {
    cwd: path.dirname(executable),
    env: {
      ...process.env,
      MACROVIX_DATA_DIR: env.dataDirectory,
      WEBVIEW2_USER_DATA_FOLDER: webviewDirectory,
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port}`,
    },
    stdio: "ignore",
  });
  const context = { child, webviewDirectory };
  try {
    const deadline = Date.now() + 25_000;
    let ready = false;
    while (!ready && Date.now() < deadline && child.exitCode === null) {
      try {
        ready = (await fetch(`http://127.0.0.1:${port}/json/version`)).ok;
      } catch {
        // Not listening yet.
      }
      if (!ready) await sleep(250);
    }
    if (!ready) throw new Error(`WebView2 debugging port unavailable (Studio exit code ${child.exitCode}).`);

    context.browser = await chromium.connectOverCDP(`http://127.0.0.1:${port}`);
    context.page = context.browser.contexts()[0].pages()[0];
    await context.page.waitForSelector('[aria-label="Activity"]', { timeout: 15_000 });
    await context.page.waitForFunction(() => Boolean(window.__TAURI_INTERNALS__?.invoke));
  } catch (error) {
    await closeStudio(context);
    throw error;
  }
  context.invoke = (command, args) =>
    context.page.evaluate(
      async ({ command, args }) => {
        try {
          return { ok: true, data: await window.__TAURI_INTERNALS__.invoke(command, args) };
        } catch (error) {
          return { ok: false, error: String(error) };
        }
      },
      { command, args },
    );
  return context;
}

export async function closeStudio(context) {
  if (!context) return;
  await context.browser?.close().catch(() => {});
  if (context.child.exitCode === null && context.child.signalCode === null) {
    context.child.kill("SIGKILL");
    await Promise.race([once(context.child, "exit"), sleep(2_000)]);
  }
  await rm(context.webviewDirectory, { recursive: true, force: true }).catch(() => {});
}

export async function waitForOpenProject(context, name) {
  await context.page.waitForFunction(
    (expected) => document.querySelector(".header-project")?.textContent === expected,
    name,
    { timeout: 20_000 },
  );
}

/** Create a uniquely named project through the broker, then reload so the
 * application opens it the way it does at startup. */
export async function openFreshProject(context, env, tag) {
  const name = `F1 Qualification ${tag} ${Date.now()}`;
  const created = await context.invoke("workbench_create_project", { request: { name, template: "starter" } });
  if (!created.ok) throw new Error(`Project creation failed: ${created.error}`);
  await context.page.reload();
  await context.page.waitForSelector('[aria-label="Activity"]', { timeout: 15_000 });
  await waitForOpenProject(context, name);
  const projectRoot = path.join(env.dataDirectory, path.dirname(created.data.manifestPath));
  await mkdir(path.join(projectRoot, "src"), { recursive: true });
  return { name, projectId: created.data.projectId, projectRoot };
}

export async function openBuildTab(context) {
  await context.page.locator('[aria-label="Activity"] button[aria-label="Run"]').click();
  await context.page.getByRole("button", { name: "Build" }).click();
}

export function buildRequest(projectId, buildId, extra = {}) {
  return {
    projectId,
    buildId,
    assemblyName: "QualifyApp",
    targetFramework: "net10.0",
    sourceRelPaths: ["src/Program.cs"],
    timeoutMs: 25_000,
    ...extra,
  };
}

/** Preview and run one build; returns the raw run response. */
export async function previewAndRun(context, request) {
  const preview = await context.invoke("build_workspace_preview", { request });
  if (!preview.ok) throw new Error(`Preview of ${request.buildId} failed: ${preview.error}`);
  return context.invoke("build_workspace_run", {
    request: {
      projectId: request.projectId,
      buildId: request.buildId,
      previewId: preview.data.previewId,
      operatorConfirmed: true,
    },
  });
}
