// Drives the AI panel of the real Studio window over WebView2 remote debugging:
// preview and reject, then preview and send to the offline mock. Uses the debug
// build because only it accepts a disposable state directory, which is seeded
// with one restricted project. No network, no CorelDRAW.
import { chromium } from "playwright";
import { spawn } from "node:child_process";
import { mkdir, mkdtemp, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { DatabaseSync } from "node:sqlite";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "..", "..");
const executable = path.join(root, "target", "debug", "macrovix-studio.exe");
const state = await mkdtemp(path.join(tmpdir(), "macrovix-ai-ui-"));

// Each launch gets its own port and profile, so a closing WebView2 cannot answer.
let port = 10100 + Math.floor(Math.random() * 300);

async function launch() {
  port += 1;
  const webview = await mkdtemp(path.join(tmpdir(), "macrovix-ai-webview-"));
  const child = spawn(executable, [], {
    env: {
      ...process.env,
      MACROVIX_DATA_DIR: state,
      WEBVIEW2_USER_DATA_FOLDER: webview,
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port}`,
    },
    stdio: "ignore",
  });
  const deadline = Date.now() + 30_000;
  while (Date.now() < deadline) {
    try {
      await fetch(`http://127.0.0.1:${port}/json/version`);
      break;
    } catch {
      await new Promise((resolve) => setTimeout(resolve, 500));
    }
  }
  const browser = await chromium.connectOverCDP(`http://127.0.0.1:${port}`, { timeout: 30_000 });
  const page = browser.contexts()[0].pages()[0];
  await page.waitForLoadState("domcontentloaded");
  await page.getByRole("heading", { name: "Welcome to MacroVix" }).waitFor({ timeout: 20_000 });
  return { child, page };
}

async function stop(child) {
  const exited = new Promise((resolve) => child.once("exit", resolve));
  child.kill();
  await exited;
}

// First run creates and migrates the database.
await stop((await launch()).child);

const project = path.join(state, "projects", "demo");
await mkdir(path.join(project, "src"), { recursive: true });
await writeFile(path.join(project, "src", "main.bas"), "Attribute VB_Name = \"main\"\r\n");
await writeFile(path.join(project, "macrovix.json"), JSON.stringify({
  schemaVersion: 1, name: "demo", runtime: "vba", entryPoints: ["src/main.bas"], sourceDirs: ["src"],
}));
const database = new DatabaseSync(path.join(state, "studio.sqlite3"));
const now = "2026-12-31T00:00:00Z";
database.prepare("INSERT INTO projects(id, workspace_id, name, manifest_path, created_utc) VALUES (?, ?, ?, ?, ?)")
  .run("prj-ai-smoke", "studio-local", "demo", "projects/demo/macrovix.json", now);
database.prepare("INSERT INTO recent_projects(project_id, opened_utc) VALUES (?, ?)").run("prj-ai-smoke", now);
database.close();

const { child, page } = await launch();
try {
  await page.setViewportSize({ width: 1100, height: 720 });
  await page.getByRole("button", { name: "AI", exact: true }).click();
  const request = page.getByRole("textbox", { name: "Request" });
  await request.waitFor({ timeout: 20_000 });
  const preview = page.getByRole("button", { name: "Preview what would be sent" });

  await request.fill("explain this project");
  await preview.click();
  await page.getByRole("heading", { name: "Review before sending" }).waitFor({ timeout: 20_000 });
  await page.getByRole("button", { name: "Don't send" }).click();
  await page.getByText("Nothing was sent.").waitFor({ timeout: 10_000 });
  console.log("context previewed and rejected");

  await preview.click();
  await page.getByRole("button", { name: "Send", exact: true }).click();
  await page.getByText("Simulated", { exact: true }).waitFor({ timeout: 20_000 });
  await page.getByText("No model was contacted").waitFor();
  console.log("approved context answered by the offline mock, labelled simulated");
} finally {
  await stop(child);
}

const check = new DatabaseSync(path.join(state, "studio.sqlite3"), { readOnly: true });
const rows = check.prepare("SELECT consent, ended_at FROM ai_sessions ORDER BY started_at").all();
check.close();
if (rows.map((row) => row.consent).join() !== "rejected,approved" || rows.some((row) => !row.ended_at)) {
  throw new Error(`Unexpected AI history: ${JSON.stringify(rows)}`);
}
console.log("PASS desktop AI smoke over the real production WebView2 window.");
