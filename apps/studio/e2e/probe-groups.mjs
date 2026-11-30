// Groups-refactor probe: inspect the live DOM state after opening a document.
import { chromium } from "playwright";
import { spawn, execSync } from "node:child_process";
import { mkdtemp } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "..", "..");
const executable = path.join(root, "target", "debug", "macrovix-studio.exe");
const port = 9450 + Math.floor(Math.random() * 100);
const stateDirectory = await mkdtemp(path.join(tmpdir(), "macrovix-groupprobe-"));
const webviewDirectory = await mkdtemp(path.join(tmpdir(), "macrovix-groupprobe-webview-"));
execSync(
  `${path.join(root, "target", "debug", "examples", "issue_local_grant.exe")} ${path.join(stateDirectory, "studio.sqlite3")} 1`,
  { stdio: "ignore" },
);
const child = spawn(executable, [], {
  env: { ...process.env, MACROVIX_DATA_DIR: stateDirectory, WEBVIEW2_USER_DATA_FOLDER: webviewDirectory, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port}` },
  stdio: "ignore",
});
try {
  const deadline = Date.now() + 30_000;
  while (Date.now() < deadline) {
    try { await fetch(`http://127.0.0.1:${port}/json/version`); break; } catch { await new Promise((r) => setTimeout(r, 500)); }
  }
  const browser = await chromium.connectOverCDP(`http://127.0.0.1:${port}`);
  const page = browser.contexts()[0].pages()[0];
  page.on("pageerror", (error) => console.log("pageerror:", String(error).slice(0, 200)));
  page.on("console", (message) => {
    if (message.type() === "error") console.log("console.error:", message.text().slice(0, 200));
  });
  await page.waitForLoadState("domcontentloaded");
  await page.getByRole("button", { name: "New Project" }).click();
  await page.locator("ul[aria-label='Project files']").waitFor({ timeout: 20_000 });
  await page.getByRole("button", { name: /main\.bas/ }).first().click();
  await page.locator(".monaco-container").waitFor({ timeout: 20_000 });
  await page.locator(".monaco-container .view-lines").click();
  await page.keyboard.press("Control+Backslash");
  await page.waitForTimeout(1200);
  await page.waitForTimeout(1000);

  // Palette "close group" behavior probe.
  await page.keyboard.press("Control+Shift+P");
  await page.locator(".palette").waitFor({ timeout: 10_000 });
  await page.getByLabel("Command search").fill("close group");
  await page.waitForTimeout(400);
  const paletteItems = await page.locator(".palette-item").allTextContents();
  console.log("palette items:", JSON.stringify(paletteItems));
  await page.keyboard.press("Enter");
  await page.waitForTimeout(900);
  const after = await page.evaluate(() => ({
    groups: document.querySelectorAll(".editor-group").length,
    overlay: document.querySelectorAll(".palette-overlay").length,
    items: [...document.querySelectorAll(".palette-item")].length,
  }));
  console.log("after enter:", JSON.stringify(after));
  const state = await page.evaluate(() => ({
    groups: document.querySelectorAll(".editor-group").length,
    strips: document.querySelectorAll(".tab-strip").length,
    stripChildren: [...document.querySelectorAll(".tab-strip")].map((strip) => strip.children.length),
    containers: document.querySelectorAll(".monaco-container").length,
    monacoEditors: document.querySelectorAll(".monaco-editor").length,
    viewLines: document.querySelectorAll(".view-lines").length,
    tabs: [...document.querySelectorAll(".tab")].map((tab) => tab.textContent?.trim()), debugGroup: document.querySelector(".editor-group")?.getAttribute("data-debug-group"), debugTabkeys: document.querySelector(".editor-group")?.getAttribute("data-debug-tabkeys"),
    secondGroupActive: document.querySelectorAll(".editor-group")[1]?.getAttribute("class"),
    secondGroupTabkeys: document.querySelectorAll(".editor-group")[1]?.getAttribute("data-debug-tabkeys"),
  }));
  console.log(JSON.stringify(state, null, 2));
  await page.close();
  browser.close();
} finally {
  child.kill();
  await new Promise((resolve) => child.once("exit", resolve));
}
