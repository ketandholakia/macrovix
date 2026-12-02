// Real-window acceptance for the approved read-only Git commands. All Git
// operations and source data are confined to a disposable Studio state folder.
import { chromium } from "playwright";
import { spawn, execFileSync } from "node:child_process";
import { mkdtemp, mkdir, readFile, readdir, rm, stat, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { createHash } from "node:crypto";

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

if (!(await stat(gitExecutable).catch(() => null))) {
  throw new Error("The qualified absolute Git executable is not installed.");
}
await execFileSync(grantHelper, [path.join(stateDirectory, "studio.sqlite3"), "1"], {
  stdio: "inherit",
});

function runGit(args) {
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
    },
    stdio: ["ignore", "pipe", "pipe"],
  }).trim();
}

async function gitState() {
  const files = [".git/index", ".git/HEAD", ".git/packed-refs"];
  const snapshot = {};
  for (const file of files) {
    const bytes = await readFile(path.join(projectRoot, file)).catch(() => Buffer.alloc(0));
    snapshot[file] = createHash("sha256").update(bytes).digest("hex");
  }
  const refsRoot = path.join(projectRoot, ".git", "refs");
  async function visit(directory, prefix = "") {
    for (const entry of await readdir(directory, { withFileTypes: true }).catch(() => [])) {
      const relative = path.posix.join(prefix, entry.name);
      const absolute = path.join(directory, entry.name);
      if (entry.isDirectory()) await visit(absolute, relative);
      else snapshot[`.git/refs/${relative}`] = createHash("sha256")
        .update(await readFile(absolute))
        .digest("hex");
    }
  }
  await visit(refsRoot);
  snapshot[projectRelativePath] = createHash("sha256")
    .update(await readFile(projectFile))
    .digest("hex");
  return JSON.stringify(snapshot, Object.keys(snapshot).sort());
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

  const sourceBefore = await readFile(projectFile);
  const repositoryBefore = await gitState();
  const gitNavigation = page.locator('button[aria-label="Git"]');
  if (await gitNavigation.count() !== 1) {
    throw new Error(`Git navigation button missing; visible buttons: ${(await page.getByRole("button").allTextContents()).join(" | ")}`);
  }
  await gitNavigation.click();
  await page.getByRole("button", { name: "Refresh Git status" }).click();
  await Promise.race([
    page.getByText("3 changed path(s).", { exact: false }).waitFor({ timeout: 20_000 }),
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
    "Git UI offers no automatic mutation, push or shell action",
    await page.getByRole("button", { name: /Stage selected files/ }).isDisabled() &&
      (await page.getByRole("button").allTextContents()).every((text) => !/\b(push|shell)\b/i.test(text)),
  );
  check(
    "inspection preserved source bytes, Git index and repository refs",
    Buffer.compare(sourceBefore, await readFile(projectFile)) === 0 &&
      repositoryBefore === await gitState(),
  );

  console.log(failures === 0
    ? `PASS Git inspection real-window acceptance (${checks}/${checks})`
    : `FAIL Git inspection real-window acceptance (${checks - failures}/${checks})`);
  process.exitCode = failures === 0 ? 0 : 1;
} finally {
  if (browser) await browser.close().catch(() => undefined);
  if (child.exitCode === null && child.signalCode === null) {
    child.kill();
    await Promise.race([
      childExit,
      new Promise((resolve) => setTimeout(resolve, 10_000)),
    ]);
  }
  if (child.exitCode !== null || child.signalCode !== null) {
    for (const directory of [stateDirectory, webviewDirectory]) {
      await rm(directory, { recursive: true, force: true }).catch(() => {
        console.error(`Could not remove disposable test directory; retained at ${directory}`);
      });
    }
  } else {
    console.error(`Studio did not exit; retained disposable state at ${stateDirectory}`);
    process.exitCode = 1;
  }
}
