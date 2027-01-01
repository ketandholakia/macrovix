// T6-09 real-window acceptance of the AI panel over WebView2 remote debugging.
// Uses the debug build: only it accepts a disposable state directory and a
// scripted mock (MACROVIX_AI_SCRIPT) that requests tools. Trust is written to
// the disposable database, never to operator state. No model, no CorelDRAW.
import { chromium } from "playwright";
import { execFileSync, spawn } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdir, mkdtemp, readFile, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { DatabaseSync } from "node:sqlite";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "..", "..");
const executable = path.join(root, "target", "debug", "macrovix-studio.exe");
const release = path.join(root, "target", "release", "macrovix-studio.exe");
const state = await mkdtemp(path.join(tmpdir(), "macrovix-ai-ui-"));
const script = path.join(state, "mock-script.json");
const databasePath = path.join(state, "studio.sqlite3");

const TOKEN = "sk-acceptance0123456789abcdefghij";
const SOURCE = `Attribute VB_Name = "main"\r\n' ${TOKEN}\r\nSub Run()\r\nEnd Sub\r\n`;
const ORDINARY = "[]";

let checks = 0;
function check(name, passed, detail = "") {
  if (!passed) throw new Error(`FAIL ${name} ${detail}`);
  checks += 1;
  console.log(`PASS ${name}`);
}

// Each launch gets its own port and profile, so a closing WebView2 cannot answer.
let port = 10100 + Math.floor(Math.random() * 300);

async function launch() {
  port += 1;
  const webview = await mkdtemp(path.join(tmpdir(), "macrovix-ai-webview-"));
  const child = spawn(executable, [], {
    env: {
      ...process.env,
      MACROVIX_DATA_DIR: state,
      MACROVIX_AI_SCRIPT: script,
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

function database(work, options = {}) {
  const db = new DatabaseSync(databasePath, options);
  try {
    db.exec("PRAGMA busy_timeout = 3000");
    return work(db);
  } finally {
    db.close();
  }
}

await writeFile(script, ORDINARY);
// First run creates and migrates the database.
await stop((await launch()).child);

const project = path.join(state, "projects", "demo");
const source = path.join(project, "src", "main.bas");
await mkdir(path.dirname(source), { recursive: true });
await writeFile(source, SOURCE);
await writeFile(path.join(project, "macrovix.json"), JSON.stringify({
  schemaVersion: 1, name: "demo", runtime: "vba", entryPoints: ["src/main.bas"], sourceDirs: ["src"],
}));
const now = "2026-12-31T00:00:00Z";
database((db) => {
  db.prepare("INSERT INTO projects(id, workspace_id, name, manifest_path, created_utc) VALUES (?, ?, ?, ?, ?)")
    .run("prj-ai", "studio-local", "demo", "projects/demo/macrovix.json", now);
  db.prepare("INSERT INTO recent_projects(project_id, opened_utc) VALUES (?, ?)").run("prj-ai", now);
});

const patch = (targetPath) => ({
  name: "proposePatch",
  arguments: JSON.stringify({
    targetPath,
    baseRevisionToken: `mvxrev-${createHash("sha256").update(SOURCE).digest("hex")}`,
    summary: "Add a line",
    hunks: [{ startLine: 3, lineCount: 1, replacement: "Sub Run()\r\n    ' changed by acceptance" }],
  }),
});
const unchanged = async () => (await readFile(source, "utf8")) === SOURCE;

const { child, page } = await launch();
try {
  const remote = [];
  page.on("request", (request) => {
    const { protocol, hostname } = new URL(request.url());
    const local = ["tauri:", "ipc:", "data:", "blob:"].includes(protocol)
      || ["tauri.localhost", "ipc.localhost", "localhost", "127.0.0.1"].includes(hostname);
    if (!local) remote.push(request.url());
  });
  await page.setViewportSize({ width: 1100, height: 720 });
  await page.getByRole("button", { name: "AI", exact: true }).click();
  const request = page.getByRole("textbox", { name: "Request" });
  await request.waitFor({ timeout: 20_000 });
  const mode = page.getByRole("combobox", { name: "Mode" });
  const preview = page.getByRole("button", { name: "Preview what would be sent" });
  const reviewing = page.getByRole("heading", { name: "Review before sending" });
  const send = page.getByRole("button", { name: "Send", exact: true });
  const toolStep = page.getByRole("heading", { name: "Allow this tool once?" });
  const stopped = page.getByText("Stopped: a tool call was denied.");

  async function ask(calls) {
    await writeFile(script, JSON.stringify(calls));
    await mode.selectOption("agent");
    await request.fill("prompt_marker please");
    await preview.click();
    await reviewing.waitFor({ timeout: 20_000 });
  }

  // Consent.
  await ask([]);
  await page.getByRole("button", { name: "Don't send" }).click();
  await page.getByText("Nothing was sent.").waitFor({ timeout: 10_000 });
  check("rejected context sends nothing", true);

  // Simulated label (the release build's text-only mock, without a script).
  await writeFile(script, "not a script");
  await request.fill("prompt_marker please");
  await preview.click();
  await send.click();
  await page.getByText("Simulated", { exact: true }).waitFor({ timeout: 20_000 });
  await page.getByText("No model was contacted").waitFor();
  check("the mock answer is labelled simulated", true);

  // Restricted workspace.
  await ask([patch("src/main.bas")]);
  await send.click();
  await stopped.waitFor({ timeout: 20_000 });
  check("a restricted workspace refuses tools", await unchanged());

  database((db) => db.prepare(
    "INSERT INTO workspace_trust(workspace_id, trusted) VALUES ('studio-local', 1)",
  ).run());

  // Obedient provider: forbidden tool, then a target outside the project.
  for (const calls of [[{ name: "terminal", arguments: "{}" }], [{ name: "runMacro", arguments: "{}" }]]) {
    await ask(calls);
    await send.click();
    await stopped.waitFor({ timeout: 20_000 });
    check(`${calls[0].name} is refused even when trusted`, await unchanged());
  }
  await ask([patch("../../studio.sqlite3")]);
  await send.click();
  await toolStep.waitFor({ timeout: 20_000 });
  await page.getByRole("button", { name: "Allow once" }).click();
  await page.getByText("Stopped: a tool failed.").waitFor({ timeout: 20_000 });
  check("a patch outside the project is refused", await unchanged());

  // Deny, then stop.
  for (const button of ["Deny", "Stop"]) {
    await ask([patch("src/main.bas")]);
    await send.click();
    await toolStep.waitFor({ timeout: 20_000 });
    await page.getByRole("button", { name: button, exact: true }).click();
    await page.getByText(button === "Deny" ? "Stopped: a tool call was denied." : "Cancelled.")
      .waitFor({ timeout: 20_000 });
    check(`${button} leaves the file alone`, await unchanged());
  }

  // Forged calls from the page, past the panel.
  const forged = await page.evaluate(async () => {
    const attempts = [
      ["ai_proposal_apply", { sessionId: "forged", proposalId: "forged" }],
      ["ai_tool_decide", { sessionId: "forged", toolCallId: "call-0", decision: "approved" }],
      ["ai_context_decide", { sessionId: "forged", digest: "0".repeat(64), decision: "approved" }],
    ];
    const results = [];
    for (const [command, args] of attempts) {
      results.push(await window.__TAURI_INTERNALS__.invoke(command, { args }).then(
        () => "RESOLVED",
        () => "REJECTED",
      ));
    }
    return results;
  });
  check("forged decisions are rejected", forged.every((result) => result === "REJECTED"), forged.join());

  // The approved path, with the secret in the included file.
  await page.getByRole("button", { name: "Explorer", exact: true }).click();
  const tree = page.getByRole("list", { name: "Project files" });
  const file = tree.getByRole("button", { name: /main\.bas/ });
  if (!(await file.isVisible())) await tree.getByRole("button", { name: /src/ }).click();
  await file.click();
  await page.locator(".monaco-editor").first().waitFor({ timeout: 20_000 });
  await page.getByRole("button", { name: "AI", exact: true }).click();
  await page.getByRole("checkbox", { name: /Include src\/main\.bas/ }).check();
  await ask([patch("src/main.bas")]);
  const outbound = page.getByRole("region", { name: "Outbound context" });
  await outbound.getByText("src/main.bas").click();
  const shown = await outbound.textContent();
  check("the included file is shown with its secret redacted",
    shown.includes("Sub Run()") && !shown.includes(TOKEN) && shown.includes("redacted"));
  await send.click();
  await toolStep.waitFor({ timeout: 20_000 });
  await page.getByRole("button", { name: "Allow once" }).click();
  const dialog = page.getByRole("dialog", { name: "Proposed change" });
  await dialog.waitFor({ timeout: 20_000 });
  check("a proposal is reviewed before anything is written", await unchanged());
  await dialog.getByRole("button", { name: "Approve" }).click();
  await dialog.getByRole("button", { name: "Apply to file" }).waitFor({ timeout: 20_000 });
  check("approval alone writes nothing", await unchanged());
  // Trusted but without the write grant: the same refusal an editor save gets.
  await dialog.getByRole("button", { name: "Apply to file" }).click();
  await page.getByText("The workbench write authorization is not active.").waitFor({ timeout: 20_000 });
  check("apply without the write grant writes nothing", await unchanged());

  database((db) => db.prepare(
    "INSERT INTO authorization_grants(actor, workspace_id, scope, expires_at) VALUES ('studio-broker', 'studio-local', 'workbench_write', ?)",
  ).run(Date.now() + 3_600_000));
  await ask([patch("src/main.bas")]);
  await send.click();
  await toolStep.waitFor({ timeout: 20_000 });
  await page.getByRole("button", { name: "Allow once" }).click();
  await dialog.waitFor({ timeout: 20_000 });
  await dialog.getByRole("button", { name: "Approve" }).click();
  await dialog.getByRole("button", { name: "Apply to file" }).click();
  await page.getByText("The approved change was written.").waitFor({ timeout: 20_000 });
  const written = await readFile(source, "utf8");
  check("apply writes the reviewed change and keeps the rest",
    written.includes("' changed by acceptance") && written.includes(TOKEN));

  // Egress: nothing from the page left this computer, and Studio holds no socket.
  check("the page requested nothing remote", remote.length === 0, remote.join());
  const sockets = execFileSync("powershell", ["-NoProfile", "-Command",
    `@(Get-NetTCPConnection -OwningProcess ${child.pid} -ErrorAction SilentlyContinue).Count`,
  ]).toString().trim();
  check("the Studio process holds no TCP connection", sockets === "0", sockets);
} finally {
  await stop(child);
}

const rows = database((db) => ({
  sessions: db.prepare("SELECT * FROM ai_sessions").all(),
  calls: db.prepare("SELECT * FROM ai_tool_calls").all(),
  proposals: db.prepare("SELECT * FROM ai_diff_proposals").all(),
}), { readOnly: true });
const history = JSON.stringify(rows);
check("every session ended", rows.sessions.every((row) => row.ended_at));
check("history holds the applied proposal", rows.proposals.some((row) => row.status === "applied"));
check("history holds no prompt, source or secret",
  !["prompt_marker", "Sub Run", TOKEN, "changed by acceptance"].some((text) => history.includes(text)));
try {
  const binary = await readFile(release);
  check("the release build has no scripted-mock hook", !binary.includes("MACROVIX_AI_SCRIPT"));
} catch (error) {
  if (error.code !== "ENOENT") throw error;
  console.log("SKIP release build not present");
}
console.log(`PASS AI acceptance: ${checks} checks.`);
