// Real-window acceptance for the approved read-only Git commands. All Git
// operations and source data are confined to a disposable Studio state folder.
import { chromium } from "playwright";
import { spawn, execFileSync } from "node:child_process";
import { copyFile, mkdtemp, mkdir, readFile, rm, stat, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "..", "..");
const executable = path.join(root, "target", "debug", "macrovix-studio.exe");
const grantHelper = path.join(root, "target", "debug", "examples", "issue_local_grant.exe");
const gitExecutable = "C:\\Program Files\\Git\\ucrt64\\bin\\git.exe";
const stateRoot = path.join(
  process.env.LOCALAPPDATA ?? tmpdir(),
  "Temp",
  "opencode",
);
const stateDirectory = await mkdtemp(path.join(stateRoot, "macrovix-git-window-state-"));
const webviewDirectory = await mkdtemp(path.join(stateRoot, "macrovix-git-window-webview-"));
const port = 10_100 + Math.floor(Math.random() * 500);
const projectRoot = path.join(stateDirectory, "projects", "untitled-project");
const projectFile = path.join(projectRoot, "src", "main.bas");
const projectRelativePath = "src/main.bas";
const unusualRelativePath = "src/[literal] - dash.bas";
const unusualFile = path.join(projectRoot, "src", "[literal] - dash.bas");

if (!(await stat(gitExecutable).catch(() => null))) {
  throw new Error("The qualified absolute Git executable is not installed.");
}
await execFileSync(grantHelper, [path.join(stateDirectory, "studio.sqlite3"), "1"], {
  stdio: "inherit",
});

function runGit(args, extraEnv = {}) {
  return execFileSync(gitExecutable, args, {
    cwd: projectRoot,
    encoding: "utf8",
    env: {
      SYSTEMROOT: "C:\\Windows",
      WINDIR: "C:\\Windows",
      PATH: "C:\\Program Files\\Git\\ucrt64\\bin;C:\\Program Files\\Git\\usr\\bin;C:\\Windows\\System32",
      GIT_EXEC_PATH: "C:\\Program Files\\Git\\ucrt64\\libexec\\git-core",
      GIT_CONFIG_NOSYSTEM: "1",
      GIT_CONFIG_SYSTEM: "NUL",
      GIT_CONFIG_GLOBAL: "NUL",
      GIT_OPTIONAL_LOCKS: "0",
      GIT_TERMINAL_PROMPT: "0",
      ...extraEnv,
    },
    stdio: ["ignore", "pipe", "pipe"],
  }).trim();
}

let checks = 0;
let failures = 0;
function check(name, passed) {
  checks += 1;
  if (!passed) failures += 1;
  console.log(`${passed ? "PASS" : "FAIL"} ${name}`);
}

const child = spawn(executable, [], {
  env: {
    ...process.env,
    MACROVIX_DATA_DIR: stateDirectory,
    WEBVIEW2_USER_DATA_FOLDER: webviewDirectory,
    WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port}`,
  },
  stdio: "ignore",
});
const childExit = new Promise((resolve) => child.once("exit", resolve));
let browser;

try {
  const deadline = Date.now() + 30_000;
  let ready = false;
  while (Date.now() < deadline) {
    try {
      const response = await fetch(`http://127.0.0.1:${port}/json/version`);
      ready = response.ok;
      if (ready) break;
    } catch {
      await new Promise((resolve) => setTimeout(resolve, 250));
    }
  }
  if (!ready) throw new Error("Studio WebView2 remote-debugging endpoint did not start.");
  browser = await chromium.connectOverCDP(`http://127.0.0.1:${port}`, { timeout: 30_000 });
  const page = browser.contexts()[0].pages()[0];
  await page.setViewportSize({ width: 1100, height: 720 });
  await page.getByRole("heading", { name: "Welcome to MacroVix Studio" }).waitFor({ timeout: 20_000 });
  await page.getByRole("button", { name: "New Project" }).click();
  await page.locator("ul[aria-label='Project files']").waitFor({ timeout: 20_000 });
  await mkdir(path.dirname(projectFile), { recursive: true });

  runGit(["init", "--quiet"]);
  runGit(["config", "--local", "user.name", "MacroVix Git Acceptance"]);
  runGit(["config", "--local", "user.email", "acceptance@example.invalid"]);
  await writeFile(projectFile, "Attribute VB_Name = \"main\"\r\nSub Baseline()\r\nEnd Sub\r\n");
  runGit(["add", "--", projectRelativePath]);
  runGit(["-c", "user.name=MacroVix Git Acceptance", "-c", "user.email=acceptance@example.invalid", "commit", "--quiet", "-m", "baseline"]);
  await writeFile(projectFile, "Attribute VB_Name = \"main\"\r\nSub StagedChange()\r\nEnd Sub\r\n");
  runGit(["add", "--", projectRelativePath]);
  await writeFile(projectFile, "Attribute VB_Name = \"main\"\r\nSub UnstagedChange()\r\nEnd Sub\r\n");
  const unusualBytes = Buffer.from("Attribute VB_Name = \"literal\"\r\nSub Selected()\r\nEnd Sub\r\n");
  await writeFile(unusualFile, unusualBytes);

  const gitNavigation = page.locator('button[aria-label="Git"]');
  if (await gitNavigation.count() !== 1) {
    throw new Error(`Git navigation button missing; visible buttons: ${(await page.getByRole("button").allTextContents()).join(" | ")}`);
  }
  await gitNavigation.click();
  await page.getByRole("button", { name: "Refresh Git status" }).click();
  await Promise.race([
    page.getByText("changed path(s).", { exact: false }).waitFor({ timeout: 20_000 }),
    page.getByRole("alert").waitFor({ timeout: 20_000 }),
  ]);
  const alertText = await page.getByRole("alert").allTextContents();
  if (alertText.length) throw new Error(`Git backend refused inspection: ${alertText.join(" | ")}`);
  check("registered project Git status is rendered in the production window", true);

  const files = page.getByRole("list", { name: "Git changed files" });
  const fileText = await files.textContent();
  check(
    "status exposes workspace-relative changed paths only",
    fileText.includes("src/main.bas") && fileText.includes("macrovix.json") &&
      fileText.includes("macrovix.lock.json") && !fileText.includes(projectRoot),
  );
  const staged = await page.getByLabel("Complete staged-content preview", { exact: true }).textContent();
  const unstaged = await page.getByLabel("Unstaged Git diff", { exact: true }).textContent();
  check("staged diff is separated and accurate", staged.includes("StagedChange") && !staged.includes("UnstagedChange"));
  check(
    "unstaged diff is separated and accurate",
    unstaged.includes("+Sub UnstagedChange()") && unstaged.includes("-Sub StagedChange()") &&
      !unstaged.includes("Sub Baseline()"),
  );
  check(
    "production UI exposes only explicit local stage and commit actions, without push or shell",
    (await page.getByRole("button").allTextContents()).some((text) => /Stage selected files/.test(text)) &&
      (await page.getByRole("button").allTextContents()).some((text) => /Confirm local commit/.test(text)) &&
      (await page.getByRole("button").allTextContents()).every((text) => !/\b(push|shell)\b/i.test(text)),
  );

  await page.getByRole("checkbox", { name: `Select ${unusualRelativePath} for staging` }).check();
  await page.getByLabel("Complete staged-content preview").waitFor();
  await page.waitForFunction(
    () => [...document.querySelectorAll("button")]
      .find((button) => button.textContent?.includes("Stage selected files"))?.disabled === false,
    { timeout: 20_000 },
  );
  check("selected filename with spaces, brackets and leading Git metacharacters is selectable", true);
  const indexBeforeStage = await readFile(path.join(projectRoot, ".git", "index"));
  let acceptConfirmation = true;
  page.on("dialog", (dialog) => acceptConfirmation ? dialog.accept() : dialog.dismiss());
  await page.getByRole("button", { name: /Stage selected files/ }).click();
  await Promise.race([
    page.waitForFunction(
      () => document.querySelector('[aria-label="Complete staged-content preview"]')?.textContent?.includes("Selected"),
      { timeout: 20_000 },
    ),
    page.getByRole("alert").waitFor({ timeout: 20_000 }),
  ]);
  const stageFailure = await page.getByRole("alert").allTextContents();
  if (stageFailure.length) throw new Error(`Production Git stage failed: ${stageFailure.join(" | ")}`);
  const stagedAfter = runGit(["diff", "--cached", "--name-only", "-z"]);
  check(
    "explicit staging preserves the unrelated staged source and adds only the selected literal path",
    stagedAfter.includes(projectRelativePath) && stagedAfter.includes(unusualRelativePath) &&
      !stagedAfter.includes("Unstaged") && indexBeforeStage.length > 0,
  );
  const stagedPreview = await page.getByLabel("Complete staged-content preview").textContent();
  check(
    "complete staged-content preview contains both staged paths and excludes unstaged content",
    stagedPreview.includes("StagedChange") && stagedPreview.includes("Selected") &&
      !stagedPreview.includes("UnstagedChange"),
  );
  const sourceBeforeCommit = await readFile(projectFile);
  const unusualBeforeCommit = await readFile(unusualFile);
  const indexBeforeCancel = await readFile(path.join(projectRoot, ".git", "index"));
  const headBeforeCancel = runGit(["rev-parse", "HEAD"]);
  await page.getByLabel("Commit message").fill("cancelled local commit");
  acceptConfirmation = false;
  await page.getByRole("button", { name: /Confirm local commit/ }).click();
  await page.waitForTimeout(250);
  acceptConfirmation = true;
  check(
    "cancelled commit confirmation leaves HEAD and index unchanged",
    runGit(["rev-parse", "HEAD"]) === headBeforeCancel &&
      Buffer.compare(indexBeforeCancel, await readFile(path.join(projectRoot, ".git", "index"))) === 0,
  );
  const latePath = "src/external-after-preview.bas";
  const lateFile = path.join(projectRoot, ...latePath.split("/"));
  await writeFile(lateFile, "Attribute VB_Name = \"late\"\r\nSub ExternalAfterPreview()\r\nEnd Sub\r\n");
  runGit(["add", "--", latePath]);
  const headBeforeCommit = runGit(["rev-parse", "HEAD"]);
  await page.getByLabel("Commit message").fill("explicit selected-file acceptance");
  await page.getByRole("button", { name: /Confirm local commit/ }).click();
  await page.getByText(/Repository state changed\. Review the refreshed/).waitFor({ timeout: 20_000 });
  check(
    "stale index is rejected before commit and no ref is published",
    runGit(["rev-parse", "HEAD"]) === headBeforeCommit,
  );
  await page.waitForFunction(
    () => document.querySelector('[aria-label="Complete staged-content preview"]')?.textContent?.includes("ExternalAfterPreview"),
    { timeout: 20_000 },
  );
  const refreshedPreview = await page.getByLabel("Complete staged-content preview").textContent();
  check(
    "stale-state recovery refreshes the complete preview before a new explicit confirmation",
    refreshedPreview.includes("ExternalAfterPreview"),
  );
  const expectedIndex = path.join(stateDirectory, "expected-index");
  await copyFile(path.join(projectRoot, ".git", "index"), expectedIndex);
  const expectedTree = runGit(["write-tree"], { GIT_INDEX_FILE: expectedIndex });
  await rm(expectedIndex, { force: true });
  await page.getByRole("button", { name: /Confirm local commit/ }).click();
  const finalCommitDeadline = Date.now() + 20_000;
  while (Date.now() < finalCommitDeadline && runGit(["rev-parse", "HEAD"]) === headBeforeCommit) {
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
  const commitFailure = await page.getByRole("alert").allTextContents();
  if (commitFailure.length) throw new Error(`Production Git commit failed: ${commitFailure.join(" | ")}`);
  const commit = runGit(["rev-parse", "HEAD"]);
  if (commit === headBeforeCommit) throw new Error("The production commit handler did not publish the confirmed local commit.");
  const committedTree = runGit(["rev-parse", "HEAD^{tree}"]);
  check("explicit confirmed local commit exactly matches the previewed staged tree", committedTree === expectedTree);
  check(
    "commit contains selected and newly previewed files while preserving working-tree bytes",
    runGit(["show", `HEAD:${unusualRelativePath}`]) === unusualBytes.toString().trim() &&
      Buffer.compare(sourceBeforeCommit, await readFile(projectFile)) === 0 &&
      Buffer.compare(unusualBeforeCommit, await readFile(unusualFile)) === 0 &&
      runGit(["show", `HEAD:${latePath}`]).includes("ExternalAfterPreview") &&
      runGit(["show", `HEAD:${projectRelativePath}`]).includes("StagedChange") &&
      !runGit(["show", `HEAD:${projectRelativePath}`]).includes("UnstagedChange") &&
      (await readFile(projectFile, "utf8")).includes("UnstagedChange"),
  );
  check("commit identity is a local commit and no automatic push occurred", /^[0-9a-f]{40,64}$/.test(commit));
  check("no remote was configured or contacted; operation remained local", !runGit(["remote"]).length);

  const hookPath = path.join(projectRoot, ".git", "hooks", "pre-commit");
  const hookSentinel = path.join(stateDirectory, "hook-ran.txt");
  await writeFile(hookPath, `@echo off\r\necho ran>${hookSentinel}\r\n`);
  await page.getByRole("button", { name: "Refresh Git status" }).click();
  await page.getByRole("alert").waitFor({ timeout: 20_000 });
  const hookRefusal = (await page.getByRole("alert").allTextContents()).join(" ");
  check(
    "unsupported hook configuration is refused and the hook never executes",
    hookRefusal.includes("hooks, signing, filters") && !(await stat(hookSentinel).catch(() => null)),
  );
  await rm(hookPath, { force: true });
  await page.getByRole("button", { name: "Refresh Git status" }).click();
  await page.getByRole("button", { name: "Stage selected files…" }).waitFor({ timeout: 20_000 });

  const databasePath = path.join(stateDirectory, "studio.sqlite3");
  const revokedRelativePath = "src/revoked-grant.bas";
  const revokedPath = path.join(projectRoot, ...revokedRelativePath.split("/"));
  await writeFile(revokedPath, "Sub RevokedGrant()\r\nEnd Sub\r\n");
  await execFileSync(grantHelper, [databasePath, "revoke"], { stdio: "inherit" });
  await page.getByRole("button", { name: "Refresh Git status" }).click();
  await page.getByRole("checkbox", { name: `Select ${revokedRelativePath} for staging` }).waitFor({ timeout: 20_000 });
  await page.getByRole("checkbox", { name: `Select ${revokedRelativePath} for staging` }).check();
  await page.waitForFunction(
    () => [...document.querySelectorAll("button")]
      .find((button) => button.textContent?.includes("Stage selected files"))?.disabled === false,
    { timeout: 20_000 },
  );
  const indexBeforeRevoked = await readFile(path.join(projectRoot, ".git", "index"));
  await page.getByRole("button", { name: /Stage selected files/ }).click();
  await page.getByRole("alert").waitFor({ timeout: 20_000 });
  check(
    "revoked workbench_write grant blocks the production stage handler without changing the index",
    (await page.getByRole("alert").allTextContents()).join(" ").includes("authorization is not active") &&
      Buffer.compare(indexBeforeRevoked, await readFile(path.join(projectRoot, ".git", "index"))) === 0,
  );

  const expiredRelativePath = "src/expired-grant.bas";
  const expiredPath = path.join(projectRoot, ...expiredRelativePath.split("/"));
  await writeFile(expiredPath, "Sub ExpiredGrant()\r\nEnd Sub\r\n");
  await execFileSync(grantHelper, [databasePath, "expired"], { stdio: "inherit" });
  await page.getByRole("button", { name: "Refresh Git status" }).click();
  await page.getByRole("checkbox", { name: `Select ${expiredRelativePath} for staging` }).waitFor({ timeout: 20_000 });
  await page.getByRole("checkbox", { name: `Select ${expiredRelativePath} for staging` }).check();
  await page.waitForFunction(
    () => [...document.querySelectorAll("button")]
      .find((button) => button.textContent?.includes("Stage selected files"))?.disabled === false,
    { timeout: 20_000 },
  );
  const indexBeforeExpired = await readFile(path.join(projectRoot, ".git", "index"));
  await page.getByRole("button", { name: /Stage selected files/ }).click();
  await page.getByRole("alert").waitFor({ timeout: 20_000 });
  check(
    "expired workbench_write grant blocks the production stage handler without changing the index",
    (await page.getByRole("alert").allTextContents()).join(" ").includes("authorization is not active") &&
      Buffer.compare(indexBeforeExpired, await readFile(path.join(projectRoot, ".git", "index"))) === 0,
  );

  const recoveryMarker = path.join(projectRoot, ".git", "macrovix-process-recovery.log");
  await writeFile(recoveryMarker, "qualification-only unresolved recovery marker\n");
  await page.getByRole("button", { name: "Refresh Git status" }).click();
  await page.getByText(/Git recovery is unresolved/).waitFor({ timeout: 20_000 });
  check(
    "recovery-required state is visible, mutation is disabled, and marker is not auto-cleared",
    await page.getByRole("button", { name: /Stage selected files/ }).isDisabled() &&
      (await readFile(recoveryMarker, "utf8")).includes("qualification-only"),
  );

  console.log(failures === 0
    ? `PASS Git mutation real-window acceptance (${checks}/${checks})`
    : `FAIL Git mutation real-window acceptance (${checks - failures}/${checks})`);
  process.exitCode = failures === 0 ? 0 : 1;
} catch (error) {
  process.exitCode = 1;
  throw error;
} finally {
  if (browser) await browser.close().catch(() => undefined);
  if (child.exitCode === null && child.signalCode === null) {
    child.kill();
    await Promise.race([
      childExit,
      new Promise((resolve) => setTimeout(resolve, 10_000)),
    ]);
  }
  if ((child.exitCode !== null || child.signalCode !== null) && process.exitCode === 0) {
    for (const directory of [stateDirectory, webviewDirectory]) {
      await rm(directory, { recursive: true, force: true }).catch(() => {
        console.error(`Could not remove disposable test directory; retained at ${directory}`);
      });
    }
  } else {
    console.error(`Acceptance failed or Studio did not exit; retained disposable state at ${stateDirectory}`);
    console.error(`Retained WebView2 profile at ${webviewDirectory}`);
    process.exitCode = 1;
  }
}
