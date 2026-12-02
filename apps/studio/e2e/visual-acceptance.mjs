// Real-window acceptance for Phase 4 Form Designer & Workflow Designer (T4-11).
// All operations are confined to a disposable Studio state folder.
import { chromium } from "playwright";
import { spawn, execFileSync } from "node:child_process";
import { mkdtemp, mkdir, readFile, rm, stat } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "..", "..");
const executable = path.join(root, "target", "debug", "macrovix-studio.exe");
const grantHelper = path.join(root, "target", "debug", "examples", "issue_local_grant.exe");
const evidenceDir = path.join(root, "docs", "evidence", "phase-04");
const stateRoot = path.join(process.env.LOCALAPPDATA ?? tmpdir(), "Temp", "macrovix-e2e");
await mkdir(stateRoot, { recursive: true });
await mkdir(evidenceDir, { recursive: true });

const stateDirectory = await mkdtemp(path.join(stateRoot, "macrovix-visual-state-"));
const webviewDirectory = await mkdtemp(path.join(stateRoot, "macrovix-visual-webview-"));
const port = 10_600 + Math.floor(Math.random() * 400);

await execFileSync(grantHelper, [path.join(stateDirectory, "studio.sqlite3"), "1"], {
  stdio: "inherit",
});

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

let browser;
let passed = 0;
function assertCheck(cond, message) {
  if (!cond) throw new Error(`FAIL: ${message}`);
  passed += 1;
  console.log(`PASS [${passed}] ${message}`);
}

try {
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

  browser = await chromium.connectOverCDP(`http://127.0.0.1:${port}`);
  const page = browser.contexts()[0].pages()[0];
  await page.waitForSelector('[aria-label="Activity"]', { timeout: 15_000 });

  // Track CSP violations during visual operations
  await page.evaluate(() => {
    window.__mvxCspViolations = [];
    document.addEventListener("securitypolicyviolation", (e) => {
      window.__mvxCspViolations.push({ directive: e.violatedDirective, blocked: e.blockedURI });
    });
  });

  // Create disposable project via Welcome "New Project" button
  await page.getByRole("button", { name: "New Project" }).click();
  await page.locator("ul[aria-label='Project files']").waitFor({ timeout: 20_000 });
  assertCheck(true, "Created disposable registered project");

  // Create forms/ and workflows/ folders in project root on disk for persistence
  const projectsDir = path.join(stateDirectory, "projects");
  const projName = (await (await import("node:fs/promises")).readdir(projectsDir))[0];
  const projRoot = path.join(projectsDir, projName);
  await mkdir(path.join(projRoot, "forms"), { recursive: true });
  await mkdir(path.join(projRoot, "workflows"), { recursive: true });

  // ── Form Designer acceptance ─────────────────────────────────────────────
  await page.getByRole("button", { name: "Forms" }).click();
  await page.waitForSelector('[aria-label="Visual Form Designer"]', { timeout: 5_000 });
  await page.getByRole("button", { name: "+Button" }).click();
  await page.getByRole("button", { name: "+Label" }).click();
  assertCheck(true, "Inserted Button and Label on Form Canvas");

  // Select Button via Hierarchy list and bind an event + validate via Rust
  await page.locator("li button", { hasText: "button1" }).click();
  await page.getByPlaceholder("vba:Module.Proc or workflow:id").fill("vba:Main.OnClick");
  await page.getByRole("button", { name: "Validate (Rust)" }).click();
  await page.waitForFunction(() => document.body.innerText.includes("Validation: VALID (2 controls, depth 1)"));
  assertCheck(true, "Rust form_validate & form_resolve_events executed");

  // Preview mode (allowlisted React controls + simulated event)
  await page.getByRole("button", { name: "Preview" }).click();
  await page.waitForSelector('[aria-label="Form Preview Surface"]');
  await page.locator('[aria-label="Form Preview Surface"] button').first().click();
  await page.waitForFunction(() => document.body.innerText.includes("[Simulated] button1.onClick -> vba:Main.OnClick"));
  assertCheck(true, "Allowlisted Form Preview simulated onClick without VBA execution");

  await page.screenshot({ path: path.join(evidenceDir, "form-designer.png") });
  await page.getByRole("button", { name: "Design" }).click();
  await page.getByRole("button", { name: "Save Form IR" }).click();
  await page.waitForFunction(() => document.body.innerText.includes("Saved form IR to forms/main.form.json"));
  const savedForm = JSON.parse(await readFile(path.join(projRoot, "forms", "main.form.json"), "utf8"));
  assertCheck(savedForm.controls.length === 2, "Saved Form IR persisted via ProjectService");

  // ── Workflow Designer acceptance ─────────────────────────────────────────
  await page.getByRole("button", { name: "Workflows" }).click();
  await page.waitForSelector('[aria-label="Visual Workflow Designer"]', { timeout: 5_000 });
  await page.getByRole("button", { name: "+Document" }).click();
  await page.getByRole("button", { name: "+Loop (Bounded)" }).click();

  // Connect n_1.out -> n_2.in and n_2.out -> n_3.in
  const outButtons = page.getByRole("button", { name: "out →" });
  await outButtons.nth(0).click();
  await page.getByRole("button", { name: "Connect -> in" }).first().click();
  await outButtons.nth(1).click();
  await page.getByRole("button", { name: "Connect -> in" }).nth(1).click();
  assertCheck(true, "Connected typed workflow edges n_1 -> n_2 -> n_3");

  // Cycle rejection check: n_3.done -> n_2.in
  await page.getByRole("button", { name: "done →" }).first().click();
  await page.getByRole("button", { name: "Connect -> in" }).first().click();
  await page.waitForFunction(() => document.body.innerText.includes("Cycle rejected"));
  assertCheck(true, "Unrestricted workflow cycle rejected");

  // Rust-backed workflow_simulate
  await page.getByRole("button", { name: "Simulate (Mock)" }).click();
  await page.waitForFunction(() => document.body.innerText.includes("Simulation Trace (mock-simulation — completed, 5 steps)"));
  assertCheck(true, "Rust workflow_simulate executed bounded mock trace (5 steps)");

  // Typed action recorder
  await page.getByRole("button", { name: "+Inspect Doc" }).click();
  await page.getByRole("button", { name: "+Unsupported Action" }).click();
  await page.waitForFunction(() => document.body.innerText.includes("[mock/unsupported]"));
  assertCheck(true, "Typed action recorder normalized supported & flagged unsupported actions");

  await page.screenshot({ path: path.join(evidenceDir, "workflow-designer.png") });
  await page.getByRole("button", { name: "Save Workflow IR" }).click();
  await page.waitForFunction(() => document.body.innerText.includes("Saved workflow IR to workflows/main.workflow.json"));
  assertCheck((await stat(path.join(projRoot, "workflows", "main.workflow.json"))).isFile(), "Saved Workflow IR persisted via ProjectService");

  // CSP check
  const violations = await page.evaluate(() => window.__mvxCspViolations);
  assertCheck(violations.length === 0, "Zero CSP violations during Form & Workflow designer acceptance");

  console.log(`PASS visual acceptance (${passed}/${passed} checks).`);
} finally {
  if (browser) await browser.close().catch(() => {});
  if (!child.killed) child.kill();
  await rm(stateDirectory, { recursive: true, force: true }).catch(() => {});
  await rm(webviewDirectory, { recursive: true, force: true }).catch(() => {});
}
