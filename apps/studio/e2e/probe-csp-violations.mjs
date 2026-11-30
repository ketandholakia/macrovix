// CSP investigation: classify every Content Security Policy violation through
// SecurityPolicyViolationEvent (effective directive, source file/line, sample)
// while exercising the full editor surface. Read-only; no CSP is modified.
import { chromium } from "playwright";
import { spawn, execSync } from "node:child_process";
import { mkdtemp } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "..", "..");
const executable = path.join(root, "target", "debug", "macrovix-studio.exe");
const port = 9650 + Math.floor(Math.random() * 100);
const stateDirectory = await mkdtemp(path.join(tmpdir(), "macrovix-csp-investigate-"));
const webviewDirectory = await mkdtemp(path.join(tmpdir(), "macrovix-csp-investigate-webview-"));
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
  await page.waitForLoadState("domcontentloaded");
  await page.getByRole("heading", { name: "Welcome to MacroVix" }).waitFor({ timeout: 20_000 });
  await page.evaluate(() => {
    window.__cspViolations = [];
    window.addEventListener("securitypolicyviolation", (event) => {
      window.__cspViolations.push({
        effectiveDirective: event.effectiveDirective,
        violatedDirective: event.violatedDirective,
        sourceFile: event.sourceFile,
        lineNumber: event.lineNumber,
        columnNumber: event.columnNumber,
        sample: (event.sample ?? "").slice(0, 120),
        disposition: event.disposition,
        statusCode: event.statusCode,
      });
    });
  });
  await page.getByRole("button", { name: "New Project" }).click();
  await page.locator("ul[aria-label='Project files']").waitFor({ timeout: 20_000 });
  await page.getByRole("button", { name: /main\.bas/ }).first().click();
  await page.locator(".monaco-container").waitFor({ timeout: 20_000 });
  await page.locator(".monaco-container .view-lines").click();
  await page.keyboard.type("' probe\nSub Main()\nEnd Sub\n");
  await page.waitForTimeout(400);
  await page.keyboard.press("Control+F");
  await page.waitForTimeout(400);
  await page.keyboard.press("Escape");
  // Split editor + context menu to cover group rendering paths.
  await page.keyboard.press("Control+\\");
  await page.waitForTimeout(600);
  await page.locator(".tab").first().click({ button: "right" });
  await page.waitForTimeout(400);
  await page.keyboard.press("Escape");
  await page.waitForTimeout(800);

  const violations = await page.evaluate(() => window.__cspViolations);
  const distinct = new Map();
  for (const violation of violations) {
    const key = `${violation.effectiveDirective}|${violation.sourceFile ?? "inline"}|${violation.lineNumber}`;
    if (!distinct.has(key)) distinct.set(key, violation);
  }
  console.log(`total violations: ${violations.length}, distinct sources: ${distinct.size}`);
  for (const [, violation] of distinct) {
    console.log(
      `${violation.effectiveDirective} @ ${violation.sourceFile ?? "(inline)"}:${violation.lineNumber}:${violation.columnNumber} disposition=${violation.disposition} sample=${JSON.stringify(violation.sample)}`,
    );
  }
  // Attribute styles vs style elements in the live DOM.
  const dom = await page.evaluate(() => {
    const withAttributeStyles = Array.from(document.querySelectorAll("*")).filter(
      (element) => element instanceof HTMLElement && (element.getAttribute("style") ?? "").length > 0,
    );
    return {
      styleElements: document.querySelectorAll("style").length,
      attributeStyles: withAttributeStyles.length,
      attributeSamples: withAttributeStyles.slice(0, 5).map((element) => ({
        tag: element.tagName,
        cls: (element.className ?? "").toString().slice(0, 60),
        style: (element.getAttribute("style") ?? "").slice(0, 100),
      })),
      macrovixAttributeSamples: withAttributeStyles
        .filter((element) => (element.className ?? "").toString().includes("monaco"))
        .slice(0, 6)
        .map((element) => ({
          tag: element.tagName,
          cls: (element.className ?? "").toString().slice(0, 60),
          style: (element.getAttribute("style") ?? "").slice(0, 110),
        })),
      monacoAttributeCount: withAttributeStyles.filter((element) =>
        (element.className ?? "").toString().includes("monaco"),
      ).length,
    };
  });
  console.log("dom:", JSON.stringify(dom, null, 2).slice(0, 1200));
  await page.close();
  browser.close();
} finally {
  child.kill();
  await new Promise((resolve) => child.once("exit", resolve));
}
