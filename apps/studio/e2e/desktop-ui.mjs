// Drives the real production Studio window over WebView2 remote debugging.
// Covers welcome, workbench navigation, settings persistence, connection status,
// production command boundary and navigation guard. No CorelDRAW activation.
import { chromium } from "playwright";
import { spawn } from "node:child_process";
import { mkdtemp } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "..", "..");
const executable = path.join(root, "target", "release", "macrovix-studio.exe");
const port = 9300 + Math.floor(Math.random() * 500);

const child = spawn(executable, [], {
  env: {
    ...process.env,
    // Isolated user data folder so the smoke cannot touch operator WebView state.
    WEBVIEW2_USER_DATA_FOLDER: await mkdtemp(path.join(tmpdir(), "macrovix-ui-smoke-")),
    WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port}`,
  },
  stdio: "ignore",
});
try {
  // Wait until WebView2 has actually opened its debugging endpoint.
  const deadline = Date.now() + 30_000;
  let ready = false;
  while (Date.now() < deadline) {
    try {
      await fetch(`http://127.0.0.1:${port}/json/version`);
      ready = true;
      break;
    } catch {
      await new Promise((resolve) => setTimeout(resolve, 500));
    }
  }
  if (!ready) throw new Error("WebView2 debugging endpoint never became ready.");
  const browser = await chromium.connectOverCDP(`http://127.0.0.1:${port}`, { timeout: 30_000 });
  const context = browser.contexts()[0];
  // The app page is already open on the registered custom protocol; CDP cannot
  // navigate to it directly, so attach to the existing page.
  const existing = context.pages();
  const page = existing.length > 0 ? existing[0] : await context.newPage();
  await page.setViewportSize({ width: 900, height: 640 });
  await page.waitForLoadState("domcontentloaded");

  // The operator's workspace may reopen a project, which switches to the Explorer.
  // Wait for that before navigating; an empty workspace reopens nothing.
  const reopened = () => page.getByText(/Reopened "/).waitFor({ timeout: 10_000 }).catch(() => {});
  await reopened();
  await page.getByRole("button", { name: "Welcome", exact: true }).click();
  await page.getByRole("heading", { name: "Welcome", exact: true }).waitFor({ timeout: 15_000 });
  await page.getByRole("status").filter({ hasText: "Offline · Native unavailable" }).waitFor();
  console.log("welcome screen and offline status verified");

  // Workbench navigation.
  await page.getByRole("button", { name: "Settings" }).click();
  await page.getByRole("heading", { name: "Settings" }).waitFor();
  await page.getByRole("button", { name: "Welcome", exact: true }).click();
  await page.getByRole("heading", { name: "Welcome", exact: true }).waitFor();
  console.log("workbench navigation verified");

  // Production command boundary: an unregistered command must be rejected by the ACL.
  const unauthorized = await page.evaluate(() =>
    window.__TAURI_INTERNALS__.invoke("nonexistent_command").then(
      () => "RESOLVED",
      (error) => `REJECTED: ${String(error?.message ?? error)}`,
    ),
  );
  if (!unauthorized.startsWith("REJECTED")) throw new Error("An unregistered command was allowed.");
  console.log("unauthorized command rejected:", unauthorized.slice(0, 80));

  // Invalid argument rejection: the typed settings contract refuses bogus values.
  const invalid = await page.evaluate(() =>
    window.__TAURI_INTERNALS__.invoke("save_settings", {
      settings: { theme: "bogus", bridgeMode: "offline" },
    }).then(
      () => "RESOLVED",
      (error) => `REJECTED: ${String(error?.message ?? error)}`,
    ),
  );
  if (!invalid.startsWith("REJECTED")) throw new Error("Invalid settings arguments were accepted.");
  console.log("invalid arguments rejected:", invalid.slice(0, 80));

  // Production build refuses the mock bridge instead of silently connecting.
  await page.getByRole("button", { name: "Connect mock" }).click();
  await page.getByRole("alert").filter({ hasText: "mock bridge" }).waitFor();
  console.log("mock refusal surfaced in the UI alert region");

  // Settings persistence through the real Tauri command and SQLite store.
  await page.getByRole("button", { name: "Settings" }).click();
  await page.getByRole("combobox", { name: "Theme" }).selectOption("dark");
  await page.waitForFunction(() => document.documentElement.dataset.theme === "dark");
  await page.reload({ waitUntil: "domcontentloaded" });
  await page.getByRole("status").filter({ hasText: "Offline · Native unavailable" }).waitFor();
  await reopened();
  await page.getByRole("button", { name: "Settings" }).click();
  await page.getByRole("heading", { name: "Settings" }).waitFor();
  const persisted = await page.getByRole("combobox", { name: "Theme" }).inputValue();
  if (persisted !== "dark") throw new Error(`Theme did not persist: ${persisted}`);
  console.log("theme persisted through load_settings after reload");

  // Navigation guard: a remote navigation is refused and the app content stays.
  await page.evaluate(() => { location.href = "http://evil.example/"; });
  await page.waitForTimeout(1500);
  if (page.url().includes("evil.example")) throw new Error(`Remote navigation was not blocked: ${page.url()}`);
  await page.getByRole("heading", { name: "Settings" }).waitFor();  console.log("remote navigation blocked by the runtime guard");

  await page.close();
  browser.close();
  console.log("PASS desktop UI smoke over the real production WebView2 window.");
} finally {
  child.kill();
  await new Promise((resolve) => child.once("exit", resolve));
}
