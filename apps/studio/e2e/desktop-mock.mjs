// Drives the real Studio window in mock-connected mode over WebView2 remote debugging.
// Uses the debug build because the packaged build refuses the mock bridge by policy.
// No CorelDRAW activation: the connected bridge is the deterministic simulator.
import { chromium } from "playwright";
import { spawn, execSync } from "node:child_process";
import { mkdtemp } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "..", "..");
const executable = path.join(root, "target", "debug", "macrovix-studio.exe");
const port = 9800 + Math.floor(Math.random() * 300);

const child = spawn(executable, [], {
  env: {
    ...process.env,
    // Debug builds only: a fresh database, so the operator's projects do not affect the run.
    MACROVIX_DATA_DIR: await mkdtemp(path.join(tmpdir(), "macrovix-mock-state-")),
    WEBVIEW2_USER_DATA_FOLDER: await mkdtemp(path.join(tmpdir(), "macrovix-mock-ui-")),
    WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port}`,
  },
  stdio: "ignore",
});
try {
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
  await page.setViewportSize({ width: 900, height: 640 });
  await page.waitForLoadState("domcontentloaded");
  await page.getByRole("heading", { name: "Welcome to MacroVix" }).waitFor({ timeout: 15_000 });

  // Mock connection through the real Tauri command and authenticated pipe.
  await page.getByRole("button", { name: "Connect mock" }).click();
  const status = page.getByRole("status");
  await status.filter({ hasText: "Mock · generation 1" }).waitFor({ timeout: 45_000 }).catch(async () => {
    const alert = await page.getByRole("alert").textContent().catch(() => "(no alert)");
    const footer = await status.textContent();
    throw new Error(`Mock connect did not establish a session. alert=${alert} footer=${footer}`);
  });
  console.log("mock connection established, simulation label shown");  await page.locator("li").filter({ hasText: "document.list" }).waitFor();
  const capability = await page.locator("li").filter({ hasText: "document.list" }).textContent();
  if (!capability.includes("unsupported") || !capability.includes("Mock transport only.")) {
    throw new Error(`Simulated capability was presented as something else: ${capability}`);
  }
  console.log("capability reporting carries explicit simulated provenance");
  // Session identity is exposed through the generation label; native stays unavailable.
  if ((await status.textContent()).includes("Native unavailable") === false) {
    throw new Error("Native availability must stay disclaimed during a mock session.");
  }

  // Reconnect: disconnect returns to Offline, a fresh session is created afterwards.
  await page.getByRole("button", { name: "Disconnect mock" }).click();
  await status.filter({ hasText: "Offline" }).waitFor({ timeout: 20_000 });
  console.log("disconnect cleared the mock session");
  await page.getByRole("button", { name: "Connect mock" }).click();
  await status.filter({ hasText: "Mock · generation 1" }).waitFor({ timeout: 20_000 });
  console.log("reconnect established a fresh session");

  // Stale state removal and failure presentation: kill the owned bridge child, then
  // the UI must surface the failure and drop the session instead of pretending.
  execSync(
    'powershell -NoProfile -Command "Get-Process MacroVix.MockBridge -ErrorAction SilentlyContinue | Stop-Process -Force"',
  );
  await page.getByRole("button", { name: "Disconnect mock" }).click();
  await page.getByRole("alert").waitFor({ timeout: 20_000 });
  const alert = await page.getByRole("alert").textContent();
  if (!/mock bridge/i.test(alert)) throw new Error(`Unexpected failure presentation: ${alert}`);
  await status.filter({ hasText: "Offline" }).waitFor({ timeout: 10_000 });
  console.log("transport failure surfaced and stale session state removed");

  // The stale session is fully cleared: a reconnect works again.
  await page.getByRole("button", { name: "Connect mock" }).click();
  await status.filter({ hasText: "Mock · generation 1" }).waitFor({ timeout: 20_000 });
  console.log("reconnect after failure works");
  await page.getByRole("button", { name: "Disconnect mock" }).click();
  await status.filter({ hasText: "Offline" }).waitFor({ timeout: 20_000 });

  console.log("PASS mock-connected desktop UI smoke.");
} finally {
  child.kill();
  await new Promise((resolve) => child.once("exit", resolve));
}
