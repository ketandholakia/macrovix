// Explicit, local-only acceptance of a caller-supplied qualified metadata file.
// The dataset is copied only into a disposable Studio state directory and is
// never written to the repository or logged.
import { chromium } from "playwright";
import { spawn, execFileSync } from "node:child_process";
import { mkdtemp, mkdir, copyFile, readFile, realpath, rm, stat } from "node:fs/promises";
import { constants as fsConstants } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = await realpath(path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "..", ".."));
const suppliedDatasetPath = process.argv[2] ? path.resolve(process.argv[2]) : "";
if (!suppliedDatasetPath) {
  throw new Error("Pass the already-qualified local metadata JSON path; no extractor is run.");
}
const datasetPath = await realpath(suppliedDatasetPath);
const rootPrefix = `${root}${path.sep}`.toLocaleLowerCase("en-US");
if (datasetPath.toLocaleLowerCase("en-US").startsWith(rootPrefix)) {
  throw new Error("Refusing a metadata input inside the repository.");
}
const datasetInfo = await stat(datasetPath);
if (!datasetInfo.isFile() || datasetInfo.size > 8 * 1024 * 1024) {
  throw new Error("The local metadata input must be a regular file no larger than 8 MiB.");
}
const datasetBytes = await readFile(datasetPath);
const dataset = JSON.parse(datasetBytes.toString("utf8"));
if (
  dataset.schemaVersion !== 2 ||
  dataset.identity?.productVersion !== "23.5.0.506" ||
  dataset.identity?.architecture !== "x64" ||
  dataset.identity?.extraction?.documentationIncluded !== false
) {
  throw new Error("The local dataset does not match the qualified schema/build/policy.");
}

const type = [...dataset.types].sort((left, right) => left.members.length - right.members.length).find((candidate) =>
  candidate.kind === "dispatch-interface" &&
  candidate.name.length <= 128 &&
  candidate.members.slice(0, 100).some((member) =>
    member.invocation === "func" &&
    member.name.startsWith("On") &&
    member.descriptorStatus === "available" &&
    member.parameters.length > 0 &&
    member.returnType.kind !== "unavailable",
  ),
);
if (!type) throw new Error("No bounded representative interface/member is available.");
const member = type.members.slice(0, 100).find((candidate) =>
  candidate.invocation === "func" &&
  candidate.name.startsWith("On") &&
  candidate.descriptorStatus === "available" &&
  candidate.parameters.length > 0 &&
  candidate.returnType.kind !== "unavailable",
);
if (!member || member.name.length > 128) {
  throw new Error("No bounded representative callable member is available.");
}
const parameter = member.parameters[0];

const tempRoot = path.join(process.env.LOCALAPPDATA ?? tmpdir(), "Temp", "opencode");
await mkdir(tempRoot, { recursive: true });
const stateDirectory = await mkdtemp(path.join(tempRoot, "macrovix-local-metadata-state-"));
const webviewDirectory = await mkdtemp(path.join(tempRoot, "macrovix-local-metadata-webview-"));
const executable = path.join(root, "target", "debug", "macrovix-studio.exe");
const grantHelper = path.join(root, "target", "debug", "examples", "issue_local_grant.exe");
const port = 9600 + Math.floor(Math.random() * 300);
const metadataDirectory = path.join(stateDirectory, "api-metadata");
const localCopy = path.join(metadataDirectory, "23.5.0.506.json");
await mkdir(metadataDirectory, { recursive: true });
await copyFile(datasetPath, localCopy, fsConstants.COPYFILE_EXCL);
execFileSync(grantHelper, [path.join(stateDirectory, "studio.sqlite3"), "1"], { stdio: "inherit" });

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
let page;
let failures = 0;
let checks = 0;
function check(label, condition) {
  checks += 1;
  if (!condition) failures += 1;
  console.log(`${condition ? "PASS" : "FAIL"} ${label}`);
}

try {
  const deadline = Date.now() + 30_000;
  while (Date.now() < deadline) {
    try {
      await fetch(`http://127.0.0.1:${port}/json/version`);
      break;
    } catch {
      await new Promise((resolve) => setTimeout(resolve, 250));
    }
  }
  browser = await chromium.connectOverCDP(`http://127.0.0.1:${port}`, { timeout: 30_000 });
  page = browser.contexts()[0].pages()[0];
  await page.setViewportSize({ width: 1100, height: 720 });
  await page.getByRole("heading", { name: "Welcome to MacroVix Studio" }).waitFor({ timeout: 20_000 });

  await page.getByRole("button", { name: "API Browser" }).click();
  await page.getByLabel("API type kind").selectOption("dispatch-interface");
  await page.getByLabel("API search").fill(type.name);
  await page.getByRole("button", { name: "Search local metadata" }).click();
  await page.getByText("Exact build", { exact: false }).waitFor({ timeout: 20_000 });
  const typeButton = page.getByRole("button", { name: `dispatch-interface ${type.name}`, exact: true });
  await typeButton.waitFor({ timeout: 20_000 });
  check("production dataset exact-version API Browser query", true);
  await typeButton.click();
  const inspector = page.getByLabel("Static Object Inspector");
  await inspector.waitFor();
  const inspectorText = await inspector.textContent();
  check(
    "production static inspector shows descriptors and exact provenance",
    inspectorText.includes("descriptor available") &&
      inspectorText.includes(parameter.name ?? "parameter 1") &&
      inspectorText.includes("Returns:") &&
      (await page.getByLabel("Metadata provenance").textContent()).includes("Exact build"),
  );

  await page.getByLabel("API search").fill(member.name);
  await page.getByLabel("API member kind").selectOption("func");
  await page.getByRole("button", { name: "Search local metadata" }).click();
  const memberButton = page.getByRole("button", {
    name: new RegExp(`${type.name}\\.${member.name.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}`),
  }).first();
  await memberButton.waitFor({ timeout: 20_000 });
  check("production member query returns a parameterized callable", true);

  await page.getByRole("button", { name: "Welcome" }).click();
  await page.getByRole("button", { name: "New Project" }).click();
  await page.locator("ul[aria-label='Project files']").waitFor({ timeout: 20_000 });
  const sourceButton = page.getByRole("button", { name: /main\.bas/ }).first();
  if ((await sourceButton.count()) === 0) await page.getByRole("button", { name: /src/ }).first().click();
  await sourceButton.click();
  const editor = page.locator(".monaco-container .view-lines");
  await editor.click();
  await page.keyboard.press("Control+A");
  await page.keyboard.type(
    `Attribute VB_Name = "main"\r\nDim metaDoc As ${type.name}\r\nSub LocalMetadataUse()\r\n  metaDoc.`,
  );
  await page.waitForTimeout(1_000);
  await page.keyboard.press("Control+Space");
  const suggestions = page.locator(".suggest-widget");
  await suggestions.waitFor({ timeout: 15_000 });
  await page.locator(".suggest-widget .monaco-list-row").first().waitFor({ timeout: 15_000 });
  const suggestionText = await suggestions.textContent();
  const completionHasMember = suggestionText.includes(member.name);
  const completionHasProvenance = suggestionText.includes("exact static metadata");
  check(
    "production member completion carries exact static provenance",
    completionHasMember && completionHasProvenance,
  );
  await page.keyboard.press("Escape");

  await editor.click();
  await page.keyboard.press("Control+A");
  await page.keyboard.type(
    `Attribute VB_Name = "main"\r\nDim metaDoc As ${type.name}\r\nSub LocalMetadataUse()\r\n  metaDoc.${member.name}(`,
  );
  const hints = page.locator(".parameter-hints-widget");
  await hints.waitFor({ timeout: 15_000 });
  const hintText = await hints.textContent();
  check(
    "production signature help shows parameter and return descriptor provenance",
    hintText.includes(member.name) &&
      hintText.includes(parameter.name ?? "parameter") &&
      hintText.includes("exact static metadata"),
  );

  await page.keyboard.press("Escape");
  await editor.click();
  await page.keyboard.press("Control+A");
  await page.keyboard.type(
    `Attribute VB_Name = "main"\r\nDim metaDoc As ${type.name}\r\nSub LocalMetadataUse()\r\n  metaDoc.${member.name}\r\nEnd Sub\r\n`,
  );
  await page.waitForTimeout(1_200);
  const token = page.locator(".monaco-container .view-line span", { hasText: member.name }).first();
  await token.hover();
  const hover = page.locator(".monaco-hover", { hasText: member.name }).first();
  await hover.waitFor({ timeout: 15_000 });
  const hoverText = await hover.textContent();
  check(
    "production hover shows typed descriptors and exact provenance",
    hoverText.includes(type.name) && hoverText.includes("exact static metadata"),
  );

  console.log(failures === 0
    ? `PASS local production-metadata acceptance (${checks}/${checks})`
    : `FAIL local production-metadata acceptance (${checks - failures}/${checks})`);
  process.exitCode = failures === 0 ? 0 : 1;
} finally {
  if (page) await page.close().catch(() => undefined);
  if (browser) await browser.close().catch(() => undefined);
  if (child.exitCode === null) {
    await Promise.race([
      new Promise((resolve) => child.once("exit", resolve)),
      new Promise((resolve) => setTimeout(resolve, 5_000)),
    ]);
  }
  if (child.exitCode === null) {
    child.kill();
    await Promise.race([
      childExit,
      new Promise((resolve) => setTimeout(resolve, 10_000)),
    ]);
  }
  if (child.exitCode !== null || child.signalCode !== null) {
    await rm(stateDirectory, { recursive: true, force: true });
    await rm(webviewDirectory, { recursive: true, force: true });
  } else {
    console.error(`Studio did not exit; retained disposable state at ${stateDirectory}`);
    process.exitCode = 1;
  }
}
