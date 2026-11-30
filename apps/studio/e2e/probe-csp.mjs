// CSP verification probe: dump every inline style block in the real production
// window, hash each with Node's crypto (independent calculation), and compare
// with the four approved hashes from PHASE_02_PERMISSION_DIFF.md §6.
import { chromium } from "playwright";
import { spawn, execSync } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdtemp } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "..", "..");
const executable = path.join(root, "target", "debug", "macrovix-studio.exe");
const port = 9550 + Math.floor(Math.random() * 100);
const stateDirectory = await mkdtemp(path.join(tmpdir(), "macrovix-cspprobe-"));
const webviewDirectory = await mkdtemp(path.join(tmpdir(), "macrovix-cspprobe-webview-"));
execSync(
  `${path.join(root, "target", "debug", "examples", "issue_local_grant.exe")} ${path.join(stateDirectory, "studio.sqlite3")} 1`,
  { stdio: "ignore" },
);

const child = spawn(executable, [], {
  env: {
    ...process.env,
    MACROVIX_DATA_DIR: stateDirectory,
    WEBVIEW2_USER_DATA_FOLDER: webviewDirectory,
    WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port}`,
  },
  stdio: "ignore",
});
try {
  const deadline = Date.now() + 30_000;
  while (Date.now() < deadline) {
    try { await fetch(`http://127.0.0.1:${port}/json/version`); break; } catch { await new Promise((r) => setTimeout(r, 500)); }
  }
  const browser = await chromium.connectOverCDP(`http://127.0.0.1:${port}`);
  const page = browser.contexts()[0].pages()[0];
  const violations = [];
  page.on("console", (message) => {
    const text = message.text();
    if (text.includes("Content Security Policy") || text.includes("inline style")) {
      violations.push(text);
    }
  });
  await page.waitForLoadState("domcontentloaded");

  // Record every <style> element ever added, with its content hash, via a
  // MutationObserver installed before the app boots further.
  await page.evaluate(() => {
    window.__styleBlocks = new Map();
    const record = (element) => {
      if (!(element instanceof HTMLStyleElement)) return;
      if (element.id && element.id.startsWith("vite-")) return;
      // Store the element itself: textContent may be populated after insertion.
      window.__styleBlocks.set(element, element.id || null);
    };
    new MutationObserver((mutations) => {
      for (const mutation of mutations) {
        for (const node of mutation.addedNodes) record(node);
      }
    }).observe(document.documentElement, { childList: true, subtree: true });
  });

  // Create a project and open the editor so Monaco injects all its styles;
  // interact broadly to trigger transient style injections.
  await page.getByRole("button", { name: "New Project" }).click();
  await page.locator("ul[aria-label='Project files']").waitFor({ timeout: 20_000 }).catch(async (error) => {
    console.log("alert:", await page.locator("[role='alert']").textContent().catch(() => "(none)"));
    console.log("footer:", await page.getByRole("status").textContent());
    throw error;
  });
  await page.getByRole("button", { name: /main\.bas/ }).first().click();
  await page.locator(".monaco-container").waitFor({ timeout: 20_000 });
  await page.locator(".monaco-container .view-lines").click();
  await page.keyboard.type("' csp probe\nSub Main()\nEnd Sub\n");
  await page.waitForTimeout(500);
  await page.keyboard.press("Control+F");
  await page.waitForTimeout(500);
  await page.keyboard.press("Escape");
  await page.locator(".tab").first().hover();
  await page.waitForTimeout(500);

  const blocks = await page.evaluate(() => {
    const results = [];
    for (const [element, id] of window.__styleBlocks) {
      const content = element.textContent ?? "";
      results.push({ id, media: element.media || null, length: content.length, content, connected: element.isConnected });
    }
    return results;
  });
  const approved = new Set([
    "sha256-1njxzdDs7AMcT/2CZuda5wck2AekNM0e8Fdhyugs+fs=",
    "sha256-YUkg6HxSpJ+QbxmPWihGnTSpnVZrlZ4hHiF4a917zb4=",
    "sha256-09uXW+0VzePVCer5PoYChriIfYeI2uu+oN6cW3rtwSU=",
    "sha256-rItPwDa7UW4lp9r8HtpJJ5j/SKhS+I1OImMaJ1tB4mI=",
  ]);
  console.log(`inline style blocks: ${blocks.length}`);
  for (const block of blocks) {
    const hash = createHash("sha256").update(block.content, "utf8").digest("base64");
    const marker = approved.has(`sha256-${hash}`) ? "APPROVED" : "unapproved";
    console.log(`${marker} id=${block.id} media=${block.media} len=${block.length} sha256-${hash}`);
    if (marker === "unapproved") {
      console.log("  head:", JSON.stringify(block.content.slice(0, 120)));
    }
  }
  console.log(`csp violation messages: ${violations.length}`);
  const distinct = new Map();
  for (const message of violations) {
    const match = message.match(/sha256-([A-Za-z0-9+/=]+)/);
    const key = match ? match[1] : message.slice(0, 60);
    if (!distinct.has(key)) distinct.set(key, message);
  }
  for (const [hash, message] of distinct) {
    console.log(`violation hash ${hash}: ${message.slice(0, 160)}`);
  }
  await page.close();
  browser.close();
} finally {
  child.kill();
  await new Promise((resolve) => child.once("exit", resolve));
}
