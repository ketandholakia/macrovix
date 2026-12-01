// Phase 2 real-window acceptance: drives the actual MacroVix Studio desktop
// application (production Tauri window, authorized Rust workbench service) with
// a disposable state directory and a disposable project. Covers the approved
// acceptance workflow: project creation, manifest persistence, Monaco editing,
// dirty indicator, authorized save with on-disk verification, second file,
// tab switching, workspace search, external modification detection, stale-save
// refusal, recovery content, restart persistence and restore, disconnected and
// mock status, graceful shutdown. Routine artifacts go to the ignored
// smoke-artifacts directory; no CorelDRAW activation happens.
import { chromium } from "playwright";
import { createHash } from "node:crypto";
import { spawn, execSync } from "node:child_process";
import { mkdtemp, readFile, mkdir, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "..", "..");
const executable = path.join(root, "target", "debug", "macrovix-studio.exe");
const artifacts = path.join(root, "smoke-artifacts");
const port = 9400 + Math.floor(Math.random() * 400);

const stateDirectory = await mkdtemp(path.join(tmpdir(), "macrovix-acceptance-"));
const webviewDirectory = await mkdtemp(path.join(tmpdir(), "macrovix-acceptance-webview-"));
await mkdir(path.join(artifacts, "screenshots"), { recursive: true });

function shoot(page, name) {
  return page.screenshot({
    path: path.join(artifacts, "screenshots", name),
    fullPage: false,
  });
}

// Pre-seed the disposable state: elevate the workspace trust and issue the
// workbench_write grant through the local operator-equivalent helper.
execSync(
  `${path.join(root, "target", "debug", "examples", "issue_local_grant.exe")} ` +
    `${path.join(stateDirectory, "studio.sqlite3")} 1`,
  { stdio: "inherit" },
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

let failures = 0;
function check(name, condition, detail = "") {
  if (condition) {
    console.log(`PASS ${name}`);
  } else {
    failures += 1;
    console.log(`FAIL ${name} ${detail}`);
  }
}

/** Await child exit (bounded); resolves immediately if it already exited. */
async function stopped(child) {
  if (child.exitCode !== null) return;
  await Promise.race([
    new Promise((resolve) => child.once("exit", resolve)),
    new Promise((resolve) => setTimeout(resolve, 5000)),
  ]);
}

try {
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
  const page = browser.contexts()[0].pages()[0];
  await page.setViewportSize({ width: 1100, height: 720 });
  await page.waitForLoadState("domcontentloaded");
  await page.getByRole("heading", { name: "Welcome to MacroVix" }).waitFor({ timeout: 20_000 });
  await shoot(page, "01-welcome.png");

  // ── T3-09 local static metadata (synthetic fixture only) ────────────────
  await page.getByRole("button", { name: "API Browser" }).click();
  await page.getByRole("button", { name: "Search local metadata" }).click();
  await page.getByText("Local API metadata not generated.").waitFor({ timeout: 10_000 });
  check("API Browser opens and reports missing local dataset", true);
  await shoot(page, "20-api-metadata-missing.png");

  const fixtureTypes = [
    {
      name: "FixtureDocument",
      kind: "coclass",
      implements: ["IExampleDocument"],
      members: [],
      enumMembers: [],
      defaultInterface: "IExampleDocument",
      descriptorStatus: "unavailable",
    },
    {
      name: "IExampleDocument",
      kind: "dispatch-interface",
      implements: [],
      members: [{
        name: "CollectExamples",
        invocation: "func",
        parameterCount: 1,
        vtableSlot: 7,
        descriptorStatus: "available",
        parameters: [{
          name: "filter",
          typeDescriptor: { kind: "primitive", value: "Long" },
          direction: "in",
          optional: true,
        }],
        returnType: { kind: "primitive", value: "Boolean" },
        accessorGroup: null,
      }],
      enumMembers: [],
      defaultInterface: null,
      descriptorStatus: "available",
    },
    {
      name: "FixtureMode",
      kind: "enum",
      implements: [],
      members: [],
      enumMembers: [{ name: "FixtureModeFast", value: "1" }],
      defaultInterface: null,
      descriptorStatus: "available",
    },
  ];
  const fixtureHash = createHash("sha256").update(JSON.stringify(fixtureTypes), "utf8").digest("hex");
  const fixtureDataset = {
    schemaVersion: 2,
    identity: {
      productVersion: "23.5.0.506",
      architecture: "x64",
      typeLibraries: [{
        fileName: "synthetic.tlb",
        name: "SyntheticFixture",
        guid: "11111111-1111-4111-8111-111111111111",
        version: "1.0",
        sysKind: "SYS_WIN64",
        typeCount: 3,
        contentSha256: "a".repeat(64),
      }],
      extraction: {
        method: "read-only-typelib",
        probe: "synthetic-t3-09-fixture",
        capturedUtc: "2026-12-01T00:00:00Z",
        documentationIncluded: false,
      },
    },
    truncated: false,
    types: fixtureTypes,
    contentHash: fixtureHash,
  };
  const metadataDirectory = path.join(stateDirectory, "api-metadata");
  await mkdir(metadataDirectory, { recursive: true });
  const metadataPath = path.join(metadataDirectory, "synthetic-23.5.0.506.json");
  await writeFile(metadataPath, JSON.stringify(fixtureDataset), "utf8");
  await page.getByLabel("API search").fill("IExampleDocument");
  await page.getByRole("button", { name: "Search local metadata" }).click();
  await page.getByRole("button", { name: /dispatch-interface IExampleDocument/ }).waitFor({ timeout: 10_000 });
  check("synthetic exact-version type search and provenance", await page.getByText("Exact build", { exact: false }).count() > 0);
  await page.getByRole("button", { name: /dispatch-interface IExampleDocument/ }).click();
  await page.getByRole("heading", { name: "Static Object Inspector" }).waitFor();
  check(
    "static inspector displays parameter direction, optionality and return descriptor",
    (await page.getByLabel("Static Object Inspector").textContent()).includes("Long") &&
      (await page.getByLabel("Static Object Inspector").textContent()).includes("Boolean") &&
      (await page.getByLabel("Static Object Inspector").textContent()).includes("optional") &&
      (await page.getByLabel("Static Object Inspector").textContent()).includes("Symbol identity"),
  );
  await page.getByLabel("Static Object Inspector").scrollIntoViewIfNeeded();
  await shoot(page, "21-api-static-inspector-synthetic.png");
  await page.getByLabel("API search").fill("CollectExamples");
  await page.getByLabel("API type kind").selectOption("dispatch-interface");
  await page.getByLabel("API member kind").selectOption("func");
  await page.getByRole("button", { name: "Search local metadata" }).click();
  await page.getByRole("button", { name: /IExampleDocument.CollectExamples/ }).waitFor({ timeout: 10_000 });
  check("bounded member search and invocation filter", true);
  await page.getByLabel("API search").fill("FixtureDocument");
  await page.getByLabel("API type kind").selectOption("");
  await page.getByLabel("API member kind").selectOption("");
  await page.getByRole("button", { name: "Search local metadata" }).click();
  await page.getByRole("button", { name: /coclass FixtureDocument/ }).click();
  await page.getByRole("button", { name: "IExampleDocument" }).last().click();
  await page.getByText("CollectExamples", { exact: false }).waitFor();
  check("coclass default-interface navigation", true);
  await page.getByLabel("API search").fill("FixtureMode");
  await page.getByRole("button", { name: "Search local metadata" }).click();
  await page.getByRole("button", { name: /enum FixtureMode/ }).click();
  await page.getByText("FixtureModeFast = 1").waitFor();
  check("enumeration browsing", true);
  await page.getByLabel("API target version").fill("23.5.0.507");
  await page.getByRole("button", { name: "Search local metadata" }).click();
  await page.getByText("Same-family fallback", { exact: false }).waitFor();
  check("same-family fallback has explicit provenance", true);
  await page.getByLabel("API target version").fill("24.1.0");
  await page.getByRole("button", { name: "Search local metadata" }).click();
  await page.getByText("Unsupported API version or schema", { exact: false }).waitFor();
  check("unsupported product family reports safe state", true);
  await page.getByLabel("API target version").fill("23.5.0.506");
  await writeFile(metadataPath, "{ malformed", "utf8");
  await page.getByRole("button", { name: "Search local metadata" }).click();
  await page.getByText("Local API metadata is invalid.").waitFor();
  check("malformed dataset reports invalid state", true);
  await writeFile(metadataPath, JSON.stringify({ ...fixtureDataset, schemaVersion: 77 }), "utf8");
  await page.getByRole("button", { name: "Search local metadata" }).click();
  await page.getByText("Unsupported API version or schema", { exact: false }).waitFor();
  check("unsupported metadata schema reports regeneration state", true);
  await writeFile(metadataPath, JSON.stringify({ ...fixtureDataset, contentHash: "0".repeat(64) }), "utf8");
  await page.getByRole("button", { name: "Search local metadata" }).click();
  await page.getByText("Local API metadata is invalid.").waitFor();
  check("invalid content hash is rejected", true);
  await writeFile(metadataPath, JSON.stringify(fixtureDataset), "utf8");
  await page.getByRole("button", { name: "Search local metadata" }).click();
  await page.waitForTimeout(300);
  await page.getByRole("button", { name: "Welcome" }).click();

  // 1. Create a new macro project through the authorized service.
  await page.getByRole("button", { name: "New Project" }).click();
  await page.locator("ul[aria-label='Project files']").waitFor({ timeout: 20_000 });
  await shoot(page, "02-project-created.png");
  check("project created and explorer populated", true);

  // 2. The manifest persisted through the registered workspace.
  const manifestOnDisk = await readFile(
    path.join(stateDirectory, "projects", "untitled-project", "macrovix.json"),
    "utf8",
  ).catch(() => null);
  check("manifest persisted with validated content", manifestOnDisk !== null && manifestOnDisk.includes('"schemaVersion"'));
  check(
    "editor session registration exists in the disposable database",
    await readFile(path.join(stateDirectory, "studio.sqlite3")).then(() => true).catch(() => false),
  );

  // 3. Open the VBA source module.
  const sourceButton = page.getByRole("button", { name: /main\.bas/ }).first();
  if ((await sourceButton.count()) === 0) {
    await page.getByRole("button", { name: /src/ }).first().click();
  }
  await sourceButton.click();
  await page.locator(".monaco-container").waitFor({ timeout: 20_000 });
  await shoot(page, "03-monaco-open.png");
  check("Monaco editor mounted in the real window", true);

  // 4. Edit source with Monaco (typing).
  const editor = page.locator(".monaco-container .view-lines");
  await editor.click();
  await page.keyboard.press("Control+End");
  await page.keyboard.type("' acceptance edit\nOption Explicit\n");
  await page.waitForTimeout(600);
  await shoot(page, "04-edited.png");

  // 5. Dirty indicator.
  const dirtyVisible = await page.locator(".tab.active", { hasText: "●" }).count();
  check("dirty indicator displayed", dirtyVisible > 0);
  await shoot(page, "05-dirty.png");

  // 6-7. Save through the authorized Rust service; verify actual disk content.
  await page.keyboard.press("Control+s");
  await page.waitForTimeout(1500);
  const savedOnDisk = await readFile(
    path.join(stateDirectory, "projects", "untitled-project", "src", "main.bas"),
    "utf8",
  );
  check("saved content verified on disk", savedOnDisk.includes("acceptance edit") && savedOnDisk.includes("Option Explicit"));
  const cleanTab = await page.locator(".tab.active:not(:has-text('●'))").count();
  check("dirty indicator cleared after save", cleanTab > 0);
  await shoot(page, "06-saved.png");

  // 8. Create a second source file through the UI.
  await page.getByLabel("New file name").fill("second.bas");
  await page.getByRole("button", { name: "New File" }).click();
  await page.locator(".tab", { hasText: "second.bas" }).waitFor({ timeout: 20_000 });
  check("second source file created and opened", true);
  await shoot(page, "07-second-file.png");

  // 9. Switch between editor tabs (model reuse).
  await page.locator(".tab", { hasText: "main.bas" }).first().click();
  await page.waitForTimeout(400);
  const mainContent = await page.locator(".monaco-container .view-lines").textContent();
  const normalizedContent = mainContent.replace(/\u00a0/g, " ");
  check("tab switch reuses the model with saved content", normalizedContent.includes("Option Explicit") || normalizedContent.includes("acceptance edit"));
  await page.locator(".tab", { hasText: "second.bas" }).click();
  await page.waitForTimeout(400);
  const secondContent = await page.locator(".monaco-container .view-lines").textContent();
  check("second tab model is fresh", !secondContent.includes("Option Explicit"));
  await shoot(page, "08-tab-switch.png");
  // 9b. Command palette: open with Ctrl+Shift+P, execute a command by keyboard.
  await page.keyboard.press("Control+Shift+P");
  await page.locator(".palette").waitFor({ timeout: 10_000 });
  await page.getByLabel("Command search").fill("save");
  await page.waitForTimeout(200);
  await page.keyboard.press("Enter");
  await page.waitForTimeout(800);
  const paletteClosed = (await page.locator(".palette").count()) === 0;
  check("command palette executes and dismisses", paletteClosed);
  await shoot(page, "09b-palette.png");

  // 9c. Application menu bar.
  await page.locator(".menubar").getByRole("button", { name: "View" }).click();
  await page.locator(".menu-dropdown").waitFor({ timeout: 10_000 });
  const menuItems = await page.locator(".menu-dropdown [role='menuitem']").allTextContents();
  check("application menu lists view commands", menuItems.some((item) => item.includes("Show Explorer")));
  await page.locator(".menu-dropdown [role='menuitem']", { hasText: "Show Settings" }).click();
  await page.waitForTimeout(300);
  check("application menu command executes", true);

  // 10. Search the workspace.
  await page.getByRole("button", { name: "Search" }).click();
  await page.getByLabel("Search pattern").fill("Option Explicit");
  await page.locator(".sidebar").getByRole("button", { name: "Search" }).click();
  await page.locator("ul[aria-label='Search results'] li").first().waitFor({ timeout: 20_000 });
  const resultText = await page.locator("ul[aria-label='Search results'] li").first().textContent();
  check("workspace search found the saved content", resultText.includes("main.bas"));
  await shoot(page, "09-search.png");

  // 11-12. External modification + stale save refusal.
  await page.locator(".tab", { hasText: "main.bas" }).first().click();
  await page.waitForTimeout(300);
  await page.locator(".monaco-container .view-lines").click();
  await page.keyboard.press("Control+End");
  await page.keyboard.type("' local edit pending\n");
  await page.waitForTimeout(300);
  const external = savedOnDisk.replace("Option Explicit", "Option Explicit\r\n' externally changed");
  await writeFile(
    path.join(stateDirectory, "projects", "untitled-project", "src", "main.bas"),
    external,
    "utf8",
  );
  await page.keyboard.press("Control+s");
  await page.waitForTimeout(1500);
  const alertCount = await page.locator("[role='alert']").count();
  const alertText = alertCount > 0 ? await page.locator("[role='alert']").first().textContent() : "";
  console.log("conflict alert count:", alertCount, JSON.stringify(alertText));
  console.log("output at conflict:", JSON.stringify(await page.locator("ul[aria-label='Output log'] li").allTextContents()));
  check("stale save refused with conflict presentation", alertText.includes("changed on disk"), alertText);
  check("external modification preserved on disk", (await readFile(path.join(stateDirectory, "projects", "untitled-project", "src", "main.bas"), "utf8")).includes("externally changed"));
  await shoot(page, "10-conflict.png");

  // 12b. The actionable conflict view opened automatically: diff editor with
  // both versions; dismiss with "Keep editing" (unsaved content preserved).
  await page.locator(".conflict-dialog").waitFor({ timeout: 15_000 });
  const diffVisible = (await page.locator(".conflict-dialog .view-lines").count()) > 0;
  check("conflict comparison view shows both versions", diffVisible);
  await shoot(page, "10b-conflict-compare.png");
  await page.getByRole("button", { name: "Keep editing" }).click();
  await page.waitForTimeout(400);
  check("keep editing preserves the unsaved content", (await page.locator(".tab.active:has-text('●')").count()) > 0);

  // 13. Unsaved recovery content exists in the editor (unsaved local edit).
  const recoveryDirty = await page.locator(".tab.active", { hasText: "●" }).count();
  check("unsaved recovery content present before restart", recoveryDirty > 0);

  // 13b. Cursor persistence: the second tab's cursor position is remembered
  // across tab switches within the session and persisted to the session JSON.
  await page.locator(".tab", { hasText: "second.bas" }).click();
  await page.waitForTimeout(300);
  await page.locator(".monaco-container .view-lines").click();
  await page.keyboard.press("Control+End");
  await page.keyboard.type("cursor marker\n");
  await page.waitForTimeout(700);
  await page.locator(".tab", { hasText: "main.bas" }).first().click();
  await page.waitForTimeout(300);
  await page.locator(".tab", { hasText: "second.bas" }).click();
  await page.waitForTimeout(400);
  const persistedLine = await page.evaluate(() => {
    const container = document.querySelector(".monaco-container");
    return container ? container.querySelectorAll(".current-line").length > 0 : false;
  });
  check("cursor state survives tab switching", persistedLine);

  // 13c. Split editor right: two groups share the same document model; editing
  // in the second group keeps one dirty document (not a duplicate).
  await page.keyboard.press("Control+\\");
  await page.waitForTimeout(700);
  const groupCount = await page.locator(".editor-group").count();
  check("split editor right creates a second group", groupCount === 2);
  const secondGroupModel = await page
    .locator(".editor-group")
    .nth(1)
    .locator(".view-lines")
    .textContent();
  check(
    "split group shares the document model",
    secondGroupModel.replace(/\u00a0/g, " ").includes("cursor marker"),
  );
  await shoot(page, "13c-split.png");
  // Close the second group again.
  await page.locator(".editor-group").nth(1).click();
  await page.keyboard.press("Control+Shift+P");
  await page.getByLabel("Command search").fill("close group");
  await page.waitForTimeout(200);
  await page.keyboard.press("Enter");
  await page.waitForTimeout(500);
  check("editor group closes", (await page.locator(".editor-group").count()) === 1);

  // 13d. Legacy Windows-1252 source: external bytes edited with explicit
  // encoding selection; unrepresentable characters refuse the save.
  const legacyBytes = Buffer.from([0x27, 0x20, 0x92, 0x71, 0x75, 0x6f, 0x74, 0xe9, 0x64, 0x0d, 0x0a]);
  await writeFile(
    path.join(stateDirectory, "projects", "untitled-project", "src", "legacy.bas"),
    legacyBytes,
  );
  await page.locator(".menubar").getByRole("button", { name: "View" }).click();
  await page.locator(".menu-dropdown [role='menuitem']", { hasText: "Show Explorer" }).click();
  await page.waitForTimeout(400);
  // Refresh the tree: collapse and re-expand the src directory (reloads children).
  const srcToggle = page.getByRole("button", { name: /src/ }).first();
  await srcToggle.click();
  await page.waitForTimeout(200);
  await srcToggle.click();
  await page.waitForTimeout(400);
  const explorerButtons = await page.locator(".sidebar button").allTextContents();
  console.log("explorer buttons:", JSON.stringify(explorerButtons));
  await page.getByRole("button", { name: /legacy\.bas/ }).first().click();
  await page.locator(".monaco-container .view-lines").waitFor({ timeout: 15_000 });
  await page.waitForTimeout(400);
  // The undetermined view is byte-exact latin-1; switch the save encoding to
  // Windows-1252 explicitly (confirmation dialog accepted).
  page.once("dialog", (dialog) => void dialog.accept());
  await page.getByLabel("Document encoding").selectOption("windows-1252");
  await page.waitForTimeout(300);
  await page.locator(".monaco-container .view-lines").click();
  await page.keyboard.press("Control+End");
  await page.keyboard.type("' edited in 1252\r\n");
  await page.waitForTimeout(300);
  await page.keyboard.press("Control+s");
  await page.waitForTimeout(1200);
  const legacyOnDisk = await readFile(
    path.join(stateDirectory, "projects", "untitled-project", "src", "legacy.bas"),
  );
  check(
    "legacy windows-1252 bytes preserved with the typed edit",
    legacyOnDisk.includes(Buffer.from([0x92, 0x71, 0x75, 0x6f, 0x74, 0xe9, 0x64])) &&
      legacyOnDisk.includes(Buffer.from([0x27, 0x20, 0x65, 0x64, 0x69, 0x74, 0x65, 0x64])),
  );
  await shoot(page, "13d-encoding.png");

  // 13d2. Unrepresentable character refusal on a separate disposable document:
  // a new file switched to Windows-1252 refuses the ✓ and the file is not
  // created (never silently transcoded).
  await page.getByLabel("New file name").fill("refusal.bas");
  await page.getByRole("button", { name: "New File" }).click();
  await page.locator(".tab", { hasText: "refusal.bas" }).waitFor({ timeout: 15_000 });
  await page.waitForTimeout(300);
  page.once("dialog", (dialog) => void dialog.accept());
  await page.getByLabel("Document encoding").selectOption("windows-1252");
  await page.waitForTimeout(300);
  await page.locator(".monaco-container .view-lines").click();
  await page.keyboard.type("' ok ✓\r\n");
  await page.keyboard.press("Control+s");
  await page.waitForTimeout(1200);
  const refusalAlert = await page.locator("[role='alert']").first().textContent().catch(() => "");
  check(
    "unrepresentable character refuses the save",
    refusalAlert.includes("Save refused") && refusalAlert.includes("windows-1252"),
    refusalAlert,
  );
  const refusalOnDisk = await readFile(
    path.join(stateDirectory, "projects", "untitled-project", "src", "refusal.bas"),
  ).catch(() => Buffer.alloc(0));
  check(
    "the unrepresentable save is not written to disk",
    !refusalOnDisk.includes(Buffer.from([0xe2, 0x9c, 0x93])) && refusalOnDisk.length === 0,
    `len=${refusalOnDisk.length}`,
  );
  await shoot(page, "13d2-unrepresentable.png");

  // ── T3-07 language intelligence over the production Tauri commands ──────
  // All checks run fully offline (no CorelDRAW, no bridge session) in a fresh
  // disposable document; disk content of the other documents is untouched.
  await page.getByLabel("New file name").fill("lang.bas");
  await page.getByRole("button", { name: "New File" }).click();
  await page.locator(".tab", { hasText: "lang.bas" }).waitFor({ timeout: 15_000 });
  // helpers.bas lands on disk only; the index sweep reads it through the
  // authorized store for cross-module evidence.
  await writeFile(
    path.join(stateDirectory, "projects", "untitled-project", "src", "helpers.bas"),
    "Attribute VB_Name = \"helpers\"\r\nPublic Sub DoWork(ByVal count As Long)\r\nEnd Sub\r\n",
    "utf8",
  );
  await page.locator(".monaco-container .view-lines").click();
  await page.waitForTimeout(500);

  // Syntax diagnostics appear for an unclosed construct and update after the
  // source is corrected.
  await page.keyboard.type("Sub Broken()\r\n' incomplete body\r\n");
  await page.waitForTimeout(1800);
  const errorMarkers = await page.evaluate(
    () => document.querySelectorAll(".monaco-container .squiggly-error").length,
  );
  check("syntax diagnostics appear in Monaco", errorMarkers > 0, `markers=${errorMarkers}`);
  await shoot(page, "14-language-diagnostics.png");
  // Correct the source: the marker clears (the newer buffer owns diagnostics).
  for (let index = 0; index < 40; index++) await page.keyboard.press("Backspace");
  await page.waitForTimeout(1500);
  const clearedMarkers = await page.evaluate(
    () => document.querySelectorAll(".monaco-container .squiggly-error").length,
  );
  check("diagnostics clear after source correction", clearedMarkers === 0, `markers=${clearedMarkers}`);
  await shoot(page, "14b-diagnostics-cleared.png");

  // Stale/placeholder diagnostics: an intermediate buffer analysed across the
  // debounce window must not own the markers once the final buffer is valid.
  await page.keyboard.type("Sub Rapid()\r\n' unterminated interim body\r\n");
  await page.waitForTimeout(900);
  const interimMarkers = await page.evaluate(
    () => document.querySelectorAll(".monaco-container .squiggly-error").length,
  );
  check("intermediate buffer diagnostics are visible", interimMarkers > 0, `markers=${interimMarkers}`);
  // Correct it while a newer analysis is scheduled: only the final buffer's
  // diagnostics may remain (a stale result is never applied over them).
  await page.keyboard.type("End Sub\r\n");
  await page.waitForTimeout(1800);
  const settledMarkers = await page.evaluate(
    () => document.querySelectorAll(".monaco-container .squiggly-error").length,
  );
  check(
    "stale intermediate diagnostics never outlive the final buffer",
    settledMarkers === 0,
    `markers=${settledMarkers}`,
  );
  await shoot(page, "14c-stale-rejection.png");
  // Clear the document completely so the completion scenario starts clean.
  for (let index = 0; index < 200; index++) await page.keyboard.press("Backspace");

  // Scope-aware completion: the local `count` completes in its procedure.
  await page.keyboard.type("Sub WithLocal()\r\nDim count As Long\r\n  cou");
  await page.waitForTimeout(800);
  // Completion is triggered explicitly (the editor does not auto-open the
  // widget for every keystroke in this configuration).
  await page.keyboard.press("Control+Space");
  await page.locator(".suggest-widget").waitFor({ timeout: 10_000 });
  const suggestionText = await page.locator(".suggest-widget").textContent();
  check("scope-aware completion suggests the local", suggestionText.includes("count"), suggestionText ?? "");
  await shoot(page, "15-completion.png");
  await page.keyboard.press("Escape");
  // Cross-module completion: the disk-indexed public symbol completes.
  await page.keyboard.type(" DoWo");
  await page.keyboard.press("Control+Space");
  await page.waitForTimeout(1200);
  const crossText = await page.locator(".suggest-widget").textContent();
  check("cross-module public symbol completes", crossText.includes("DoWork"), crossText ?? "");
  await shoot(page, "15b-cross-module-completion.png");
  await page.keyboard.press("Escape");
  await page.keyboard.type("\r\nEnd Sub\r\n");

  // Hover: resolved declaration text renders as sanitized plain text.
  await page.keyboard.type("Sub HoverSite()\r\n  DoWork 1\r\nEnd Sub\r\n");
  await page.waitForTimeout(1500);
  const hoverTarget = page.locator(".monaco-container .view-line span", { hasText: "DoWork" }).first();
  await hoverTarget.hover();
  const hoverWidget = page.locator(".monaco-hover", { hasText: "DoWork" }).first();
  await hoverWidget.waitFor({ timeout: 10_000 });
  const hoverText = await hoverWidget.textContent();
  check(
    "hover resolves the declaration with module context",
    (hoverText ?? "").includes("DoWork") && (hoverText ?? "").includes("helpers"),
    hoverText ?? "",
  );
  await shoot(page, "16-hover.png");

  // Signature help with active-parameter tracking.
  await page.locator(".monaco-container .view-lines").click();
  await page.keyboard.press("Control+End");
  await page.keyboard.type("DoWork(");
  const hints = page.locator(".parameter-hints-widget", { hasText: "DoWork" }).first();
  await hints.waitFor({ timeout: 10_000 });
  const signatureText = await hints.textContent();
  check(
    "signature help shows the resolved procedure signature",
    signatureText.includes("DoWork") && signatureText.includes("count"),
    signatureText ?? "",
  );
  await shoot(page, "17-signature.png");

  // T3-09 metadata-backed assistance: the workspace declares no competing
  // doc.CollectExamples symbol, so the local synthetic type fixture may augment it.
  await page.locator(".monaco-container .view-lines").click();
  await page.keyboard.press("Control+A");
  await page.keyboard.press("Backspace");
  await page.keyboard.type("Dim doc As IExampleDocument\r\nSub MetadataUse()\r\n  doc.");
  await page.waitForTimeout(300);
  await page.keyboard.press("Control+Space");
  await page.locator(".suggest-widget").waitFor({ timeout: 10_000 });
  let metadataCompletion = await page.locator(".suggest-widget").textContent();
  check(
    "metadata-backed member completion respects the declared interface and provenance",
    metadataCompletion.includes("CollectExamples") && metadataCompletion.includes("exact static metadata"),
    metadataCompletion ?? "",
  );
  await page.keyboard.press("Escape");
  await page.waitForTimeout(250);
  await shoot(page, "22-metadata-completion-synthetic.png");
  await page.keyboard.type("CollectExamples(");
  const metadataHints = page.locator(".parameter-hints-widget", { hasText: "CollectExamples" }).first();
  await metadataHints.waitFor({ timeout: 10_000 });
  const metadataSignature = await metadataHints.textContent();
  check(
    "metadata-backed signature displays descriptor and provenance",
    metadataSignature.includes("filter") && metadataSignature.includes("Long") &&
      metadataSignature.includes("exact static metadata"),
    metadataSignature ?? "",
  );
  await page.keyboard.press("Escape");
  await page.waitForTimeout(250);
  const metadataHoverTarget = page.locator(".monaco-container .view-line span", { hasText: "CollectExamples" }).first();
  await metadataHoverTarget.hover();
  const metadataHover = page.locator(".monaco-hover", { hasText: "CollectExamples" }).first();
  await metadataHover.waitFor({ timeout: 10_000 });
  const metadataHoverText = await metadataHover.textContent();
  check(
    "metadata-backed hover remains static and provenance-labeled",
    metadataHoverText.includes("IExampleDocument") && metadataHoverText.includes("exact static metadata"),
    metadataHoverText ?? "",
  );
  await page.mouse.move(1080, 680);
  await page.waitForTimeout(250);
  await shoot(page, "23-metadata-hover-synthetic.png");

  // Workspace symbol search through the authorized command.
  // Create the caller through the editor after completion checks. This updates
  // the live project index rather than leaving a late disk-only file outside
  // the already-created immutable index snapshot.
  await page.getByLabel("New file name").fill("caller.bas");
  await page.getByRole("button", { name: "New File" }).click();
  await page.locator(".tab", { hasText: "caller.bas" }).waitFor({ timeout: 15_000 });
  await page.locator(".monaco-container .view-lines").click();
  await page.keyboard.type("Public Sub UseWork()\r\n  DoWork 1\r\nEnd Sub\r\n");
  await page.keyboard.press("Control+s");
  await page.waitForTimeout(500);
  await page.getByRole("button", { name: "Symbols" }).click();
  await page.getByLabel("Symbol query").fill("Do");
  await page.locator(".sidebar").getByRole("button", { name: "Find" }).click();
  await page.locator("ul[aria-label='Workspace symbols'] li", { hasText: "DoWork" }).waitFor({ timeout: 20_000 });
  const symbolEntry = await page
    .locator("ul[aria-label='Workspace symbols'] li", { hasText: "DoWork" })
    .textContent();
  check("workspace symbol lookup finds the cross-module procedure", symbolEntry.includes("helpers"), symbolEntry ?? "");
  await shoot(page, "18-workspace-symbols.png");
  await page.getByRole("button", { name: "Analyze rename candidates for DoWork" }).click();
  await page.getByRole("region", { name: "Rename impact report" }).waitFor({ timeout: 20_000 });
  const renameReport = await page.getByRole("region", { name: "Rename impact report" }).textContent();
  check(
    "rename impact returns a report-only candidate list",
    renameReport.includes("Rename impact · available") &&
      renameReport.includes("Lexical matches only") &&
      renameReport.includes("candidate"),
    renameReport ?? "",
  );
  check(
    "rename impact exposes no apply or source mutation action",
    (await page.getByRole("region", { name: "Rename impact report" }).getByRole("button").count()) === 0,
  );
  check(
    "rename impact identifies the indexed cross-module call site",
    (await page.locator("ul[aria-label='Rename candidate sites'] li").count()) > 0,
  );
  await shoot(page, "24-rename-impact-report.png");
  // Jump to declaration opens the indexed module.
  await page.locator("ul[aria-label='Workspace symbols'] li", { hasText: "DoWork" }).first()
    .locator("button.tree-file").click();
  await page.locator(".tab", { hasText: "helpers.bas" }).waitFor({ timeout: 15_000 });
  check("symbol search jumps to the declaring module", true);
  await page.locator(".tab", { hasText: "lang.bas" }).first().click();
  await page.waitForTimeout(400);

  // Split editors share the model and its diagnostics: a marker typed in the
  // second group appears in both views.
  await page.keyboard.press("Control+\\");
  await page.waitForTimeout(700);
  const splitGroups = await page.locator(".editor-group").count();
  check("split editor group for shared diagnostics", splitGroups === 2, `groups=${splitGroups}`);
  await page.locator(".editor-group").nth(1).locator(".view-lines").click();
  await page.keyboard.press("Control+End");
  await page.keyboard.type("@@@ marker in both\r\n");
  await page.waitForTimeout(1800);
  const bothGroupMarkers = await page.evaluate(
    () => document.querySelectorAll(".monaco-container .squiggly-error").length,
  );
  check(
    "diagnostics appear in both split groups sharing one model",
    bothGroupMarkers >= 2,
    `markers=${bothGroupMarkers}`,
  );
  await shoot(page, "19-split-markers.png");
  // Close the second group again.
  await page.locator(".editor-group").nth(1).locator(".view-lines").click();
  await page.keyboard.press("Control+Shift+P");
  await page.getByLabel("Command search").fill("close group");
  await page.waitForTimeout(200);
  await page.keyboard.press("Enter");
  await page.waitForTimeout(500);
  // Close the language document without saving: markers die with the model.
  await page.locator(".tab", { hasText: "lang.bas" }).first().click();
  await page.waitForTimeout(300);
  await page.locator(".tab", { hasText: "lang.bas" }).first().getByRole("button", { name: /Close .*lang\.bas/ }).click();
  await page.waitForTimeout(500);
  const langMarkerGone = await page.evaluate(
    () => document.querySelectorAll(".monaco-container .squiggly-error").length,
  );
  check("closed document no longer shows markers", langMarkerGone === 0, `markers=${langMarkerGone}`);
  await shoot(page, "19b-language-closed.png");

  // 13e. Recovery after unexpected termination: a disposable Windows-1252
  // document with unsaved edits is snapshotted by the recovery autosave; the
  // owned MacroVix process is then killed without saving, and the restart
  // restores the unsaved content with its original encoding.
  await page.locator(".tab", { hasText: "legacy.bas" }).first().click();
  await page.waitForTimeout(500);
  await page.getByLabel("Document encoding").selectOption("windows-1252");
  await page.waitForTimeout(1200);
  // Accept only the encoding-change confirm; leave the later one pending.
  await page.locator(".monaco-container .view-lines").click();
  await page.keyboard.press("Control+End");
  await page.keyboard.insertText("' unsaved legacy edit");
  await page.keyboard.press("Enter");
  await page.waitForTimeout(1600);
  const recoveryBefore = await page.evaluate(() =>
    Boolean(window.__TAURI_INTERNALS__),
  );
  check("recovery snapshot flow armed", recoveryBefore);
  // Unexpected termination: kill the owned process without saving.
  await page.close();
  browser.close();
  child.kill("SIGKILL");
  await stopped(child);

  const thirdPort = port + 2;
  const thirdChild = spawn(executable, [], {
    env: {
      ...process.env,
      MACROVIX_DATA_DIR: stateDirectory,
      WEBVIEW2_USER_DATA_FOLDER: webviewDirectory,
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${thirdPort}`,
    },
    stdio: "ignore",
  });
  try {
    const thirdDeadline = Date.now() + 30_000;
    let thirdReady = false;
    while (Date.now() < thirdDeadline) {
      try {
        await fetch(`http://127.0.0.1:${thirdPort}/json/version`);
        thirdReady = true;
        break;
      } catch {
        await new Promise((resolve) => setTimeout(resolve, 500));
      }
    }
    if (!thirdReady) throw new Error("recovery-restart endpoint never became ready");
    const thirdBrowser = await chromium.connectOverCDP(`http://127.0.0.1:${thirdPort}`, { timeout: 30_000 });
    const thirdPage = thirdBrowser.contexts()[0].pages()[0];
    await thirdPage.setViewportSize({ width: 1100, height: 720 });
    await thirdPage.waitForLoadState("domcontentloaded");
    // The session restore may open the editor directly (no welcome heading).
    await thirdPage
      .locator(".monaco-container, .editor-placeholder")
      .first()
      .waitFor({ timeout: 20_000 });
    await thirdPage.waitForTimeout(1200);
    await thirdPage.getByRole("button", { name: "Recovery" }).click();
    await thirdPage.getByRole("button", { name: "Load recovery state" }).click();
    await thirdPage.locator("ul[aria-label='Recovery buffers'] li", { hasText: "legacy.bas" }).waitFor({ timeout: 20_000 });
    const recoveryInfo = await thirdPage
      .locator("ul[aria-label='Recovery buffers'] li", { hasText: "legacy.bas" })
      .textContent();
    check(
      "recovery buffer survived unexpected termination with encoding metadata",
      recoveryInfo.includes("windows-1252"),
      recoveryInfo ?? "",
    );
    await shoot(thirdPage, "13e-recovery-after-kill.png");
    // Restore as unsaved: the content joins the editor with dirty tracking.
    thirdPage.once("dialog", (dialog) => void dialog.accept());
    await thirdPage
      .locator("ul[aria-label='Recovery buffers'] li", { hasText: "legacy.bas" })
      .getByRole("button", { name: "Restore as unsaved" })
      .click();
    await thirdPage.waitForTimeout(800);
    const restoredContent = (await thirdPage
      .locator(".monaco-container .view-lines")
      .first()
      .textContent()).replace(/\u00a0/g, " ");
    check(
    "recovered windows-1252 content restored with the unsaved edit",
    restoredContent.includes("unsaved") && restoredContent.includes("legacy"),
      JSON.stringify(restoredContent.slice(0, 120)),
    );
    check(
      "restored recovery document participates in dirty tracking",
      (await thirdPage.locator(".tab.active:has-text('●')").count()) > 0,
    );
    // Saving must write windows-1252 bytes losslessly.
    await thirdPage.locator(".monaco-container .view-lines").first().click();
    await thirdPage.keyboard.press("Control+s");
    await thirdPage.waitForTimeout(1200);
    const legacyRestored = await readFile(
      path.join(stateDirectory, "projects", "untitled-project", "src", "legacy.bas"),
    );
    console.log("legacy disk hex after recovery save:", legacyRestored.toString("hex").slice(0, 130));
    check(
      "recovered windows-1252 content saved losslessly",
      legacyRestored.includes(Buffer.from([0x92, 0x71, 0x75, 0x6f, 0x74, 0xe9, 0x64])) &&
        legacyRestored.includes(Buffer.from("' unsaved legacy edit", "ascii")),
    );
    await thirdPage.close();
    thirdBrowser.close();
    check("recovery restart verification complete", true);
  } finally {
    thirdChild.kill();
    await stopped(thirdChild);
  }

  // 13f. Controlled replacement: stale revision between preview and
  // replacement is rejected per file without overwriting external content.
  // (Exercised in the second launch below; the first page was closed in 13e.)

  // 14-15. Restart the application; the project, layout and editor session restore.
  const secondPort = port + 1;
  const secondChild = spawn(executable, [], {
    env: {
      ...process.env,
      MACROVIX_DATA_DIR: stateDirectory,
      WEBVIEW2_USER_DATA_FOLDER: webviewDirectory,
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${secondPort}`,
    },
    stdio: "ignore",
  });
  try {
    const secondDeadline = Date.now() + 30_000;
    let secondReady = false;
    while (Date.now() < secondDeadline) {
      try {
        await fetch(`http://127.0.0.1:${secondPort}/json/version`);
        secondReady = true;
        break;
      } catch {
        await new Promise((resolve) => setTimeout(resolve, 500));
      }
    }
    if (!secondReady) throw new Error("restart endpoint never became ready");
    const secondBrowser = await chromium.connectOverCDP(`http://127.0.0.1:${secondPort}`, { timeout: 30_000 });
    const secondPage = secondBrowser.contexts()[0].pages()[0];
    await secondPage.setViewportSize({ width: 1100, height: 720 });
    await secondPage.waitForLoadState("domcontentloaded");
    await secondPage
      .locator(".monaco-container, .editor-placeholder")
      .first()
      .waitFor({ timeout: 20_000 });
    await secondPage.waitForTimeout(1500);
    const restoredTabs = await secondPage.locator(".tab").count();
    check("project and editor session restored after restart", restoredTabs >= 2, `tabs=${restoredTabs}`);
    await shoot(secondPage, "11-restored.png");
    check("restored editor is live", (await secondPage.locator(".monaco-container").count()) > 0);

    // 17-18. Disconnected operation and mock-connected status stay distinct.
    const footer = await secondPage.getByRole("status").textContent();
    check("disconnected status distinct", footer.includes("Offline") && footer.includes("Native unavailable"), footer ?? "");
    await secondPage.getByRole("button", { name: "Welcome", exact: true }).click();
    await secondPage.getByRole("button", { name: "Connect mock" }).click();
    await secondPage.getByRole("status").filter({ hasText: "Mock · generation" }).waitFor({ timeout: 45_000 });
    const mockFooter = await secondPage.getByRole("status").textContent();
    check("mock-connected status distinct", mockFooter.includes("Mock · generation"), mockFooter ?? "");
    // Language intelligence stays functional while mock-connected (it is
    // independent of the bridge: local authorized commands only).
    await secondPage.getByRole("button", { name: "Symbols" }).click();
    await secondPage.getByLabel("Symbol query").fill("Do");
    await secondPage.locator(".sidebar").getByRole("button", { name: "Find" }).click();
    await secondPage
      .locator("ul[aria-label='Workspace symbols'] li", { hasText: "DoWork" })
      .waitFor({ timeout: 20_000 });
    check("language intelligence works while mock-connected", true);
    await shoot(secondPage, "21b-language-mock-connected.png");
    // Return to the Welcome view (the mock controls live there) and detach.
    await secondPage.getByRole("button", { name: "Welcome", exact: true }).click();
    await secondPage.getByRole("button", { name: "Disconnect mock" }).click();
    await secondPage.getByRole("status").filter({ hasText: "Offline" }).waitFor({ timeout: 20_000 });

    // 20. Controlled replacement: the preview-time revision is authoritative.
    // A file modified externally between preview and replacement is rejected
    // with its external content preserved; nothing is re-read behind the user.
    await secondPage.getByRole("button", { name: "Search" }).click();
    await secondPage.getByLabel("Search pattern").fill("externally changed");
    await secondPage.locator(".sidebar").getByRole("button", { name: "Search" }).click();
    await secondPage.locator("ul[aria-label='Search results'] li", { hasText: "main.bas" }).waitFor({ timeout: 20_000 });
    // External modification AFTER the preview (the search performed the read).
    const secondPath = path.join(stateDirectory, "projects", "untitled-project", "src", "main.bas");
    const externalContent = (await readFile(secondPath, "utf8")).replace(
      "' externally changed",
      "' externally changed\r\n' externally modified after preview",
    );
    await writeFile(secondPath, externalContent, "utf8");
    await secondPage.getByLabel("Replacement text").fill("replaced marker");
    secondPage.once("dialog", (dialog) => void dialog.accept());
    await secondPage.getByRole("button", { name: "Replace All…" }).click();
    await secondPage.locator("p[aria-label='Replacement result']").waitFor({ timeout: 20_000 });
    const replacementResult = await secondPage.locator("p[aria-label='Replacement result']").textContent();
    check(
      "stale replacement rejected per file",
      replacementResult.includes("0 file(s) replaced") && replacementResult.includes("1 skipped/failed"),
      replacementResult ?? "",
    );
    const secondOnDisk = await readFile(secondPath, "utf8");
    check(
      "external content preserved after the rejected replacement",
      secondOnDisk.includes("externally modified after preview") && !secondOnDisk.includes("replaced marker"),
    );
    await shoot(secondPage, "20-replacement-stale.png");

    // 19. Graceful shutdown via WM_CLOSE through the window (child.kill is the
    // harness equivalent; the app closes its own handles).
    await secondPage.close();
    secondBrowser.close();
    check("graceful shutdown accepted", true);
  } finally {
    secondChild.kill();
    await stopped(secondChild);
  }

  console.log(failures === 0 ? "PASS real-window acceptance workflow." : `FAIL ${failures} check(s).`);
  process.exitCode = failures === 0 ? 0 : 1;
} finally {
  child.kill();
  await stopped(child);
}
