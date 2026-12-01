// T3-12 Git behavior/design probe only. This never invokes MacroVix mutation
// commands and creates its entire repository under the approved temp root.
// Passing this probe does not qualify or authorize app-driven mutations.
import { execFileSync } from "node:child_process";
import {
  mkdtemp,
  mkdir,
  readFile,
  readdir,
  rm,
  stat,
  writeFile,
} from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { createHash } from "node:crypto";

const git = "C:\\Program Files\\Git\\ucrt64\\bin\\git.exe";
const tempRoot = path.join(
  process.env.LOCALAPPDATA ?? tmpdir(),
  "Temp",
  "opencode",
);
const root = await mkdtemp(path.join(tempRoot, "macrovix-t3-12-git-design-"));
const emptyHooks = `${root}-empty-hooks`;
const hookDir = path.join(root, ".git", "hooks");
const sentinel = path.join(root, "hook-sentinel.log");
const hookNames = [
  "pre-commit",
  "prepare-commit-msg",
  "commit-msg",
  "post-commit",
  "reference-transaction",
];
const env = {
  SYSTEMROOT: "C:\\Windows",
  WINDIR: "C:\\Windows",
  PATH: "C:\\Program Files\\Git\\ucrt64\\bin;C:\\Program Files\\Git\\usr\\bin;C:\\Windows\\System32",
  GIT_EXEC_PATH: "C:\\Program Files\\Git\\ucrt64\\libexec\\git-core",
  GIT_CONFIG_NOSYSTEM: "1",
  GIT_CONFIG_SYSTEM: "NUL",
  GIT_CONFIG_GLOBAL: "NUL",
  GIT_OPTIONAL_LOCKS: "0",
  GIT_TERMINAL_PROMPT: "0",
};
const results = [];

function gitRun(args, { hooksOverride = false } = {}) {
  const prefix = hooksOverride
    ? ["-c", `core.hooksPath=${emptyHooks}`]
    : [];
  return execFileSync(git, [...prefix, ...args], {
    cwd: root,
    env,
    encoding: "utf8",
    stdio: ["ignore", "pipe", "pipe"],
  }).trim();
}

function check(name, condition) {
  results.push({ name, passed: Boolean(condition) });
  console.log(`${condition ? "PASS" : "FAIL"} ${name}`);
}

async function hashGitState() {
  const tracked = [".git/index", ".git/HEAD", ".git/config"];
  const state = {};
  for (const relative of tracked) {
    state[relative] = createHash("sha256")
      .update(await readFile(path.join(root, relative)))
      .digest("hex");
  }
  const refs = path.join(root, ".git", "refs");
  async function walk(directory, prefix = "") {
    for (const entry of await readdir(directory, { withFileTypes: true }).catch(() => [])) {
      const name = path.posix.join(prefix, entry.name);
      const absolute = path.join(directory, entry.name);
      if (entry.isDirectory()) await walk(absolute, name);
      else state[`refs/${name}`] = createHash("sha256").update(await readFile(absolute)).digest("hex");
    }
  }
  await walk(refs);
  return JSON.stringify(state, Object.keys(state).sort());
}

try {
  if (!(await stat(git).catch(() => null))) {
    throw new Error("Qualified absolute Git executable is unavailable.");
  }
  await mkdir(emptyHooks);
  gitRun(["init", "--quiet"]);
  gitRun(["config", "--local", "user.name", "MacroVix T3-12 Design Probe"]);
  gitRun(["config", "--local", "user.email", "t3-12@example.invalid"]);
  gitRun(["config", "--local", "core.hooksPath", hookDir]);
  for (const hook of hookNames) {
    await writeFile(
      path.join(hookDir, hook),
      `#!/bin/sh\nprintf '%s\\n' '${hook}' >> '${sentinel.replaceAll("\\", "/")}'\n`,
    );
  }

  await writeFile(path.join(root, "selected.txt"), "baseline\n");
  await writeFile(path.join(root, "unselected.txt"), "baseline\n");
  gitRun(["add", "--", "selected.txt", "unselected.txt"]);
  gitRun([
    "-c",
    "user.name=MacroVix T3-12 Design Probe",
    "-c",
    "user.email=t3-12@example.invalid",
    "-c",
    "commit.gpgsign=false",
    "commit",
    "--quiet",
    "-m",
    "baseline",
  ], { hooksOverride: true });
  const hookBytesBefore = await Promise.all(
    hookNames.map((hook) => readFile(path.join(hookDir, hook))),
  );
  const configBefore = await readFile(path.join(root, ".git", "config"));

  await writeFile(path.join(root, "selected.txt"), "explicit staged content\n");
  await writeFile(path.join(root, "unselected.txt"), "must remain unstaged\n");
  gitRun(["add", "--", "selected.txt"]);
  check(
    "literal explicit path staging leaves the unrelated path unstaged",
    gitRun(["diff", "--cached", "--name-only", "--", "."]).split(/\r?\n/).join("") === "selected.txt" &&
      gitRun(["diff", "--name-only", "--", "."]).split(/\r?\n/).join("") === "unselected.txt",
  );

  // This is an illustrative caller-side stale-preview guard, not app code:
  // compare the pinned staged tree before and immediately before the commit.
  const stagedTreeBefore = gitRun(["write-tree"]);
  const indexStateBefore = await hashGitState();
  check(
    "the staged-content identity can be pinned for a review/confirmation step",
    /^[0-9a-f]{40,64}$/i.test(stagedTreeBefore) && indexStateBefore.length > 0,
  );
  check(
    "operation-scoped empty hooks directory is empty and outside the repository",
    (await readdir(emptyHooks)).length === 0 && !emptyHooks.startsWith(root + path.sep),
  );
  const configHashBefore = createHash("sha256").update(configBefore).digest("hex");
  check(
    "staged-tree identity remains unchanged between preview and confirmation",
    gitRun(["write-tree"]) === stagedTreeBefore,
  );
  gitRun([
    "-c",
    "user.name=MacroVix T3-12 Design Probe",
    "-c",
    "user.email=t3-12@example.invalid",
    "-c",
    "commit.gpgsign=false",
    "commit",
    "--quiet",
    "-m",
    "explicitly confirmed selected file",
  ], { hooksOverride: true });
  check(
    "commit contains only the explicitly staged tree; unrelated worktree content is preserved",
    gitRun(["rev-parse", "HEAD^{tree}"]) === stagedTreeBefore &&
      gitRun(["show", "HEAD:unselected.txt"]) === "baseline" &&
      await readFile(path.join(root, "unselected.txt"), "utf8") === "must remain unstaged\n",
  );
  check(
    "operation-scoped override prevents all five commit/ref hook sentinels",
    !(await stat(sentinel).catch(() => null)),
  );
  check(
    "operation-scoped override leaves repository hook config and hook files unchanged",
    createHash("sha256").update(await readFile(path.join(root, ".git", "config"))).digest("hex") === configHashBefore &&
      JSON.stringify(await Promise.all(hookNames.map((hook) => readFile(path.join(hookDir, hook))))) ===
        JSON.stringify(hookBytesBefore),
  );
  check(
    "ordinary Git invocation still honors configured hooks",
    (() => {
      gitRun([
        "-c",
        "user.name=MacroVix T3-12 Design Probe",
        "-c",
        "user.email=t3-12@example.invalid",
        "-c",
        "commit.gpgsign=false",
        "commit",
        "--allow-empty",
        "--quiet",
        "-m",
        "ordinary user operation",
      ]);
      return true;
    })(),
  );
  const executed = (await readFile(sentinel, "utf8")).trim().split(/\r?\n/).sort();
  check(
    "ordinary operation executes the original hooks, proving the override is scoped",
    hookNames.slice(0, 4).every((hook) => executed.includes(hook)) &&
      executed.includes("reference-transaction"),
  );

  console.log(
    results.every((result) => result.passed)
      ? `PASS T3-12 disposable Git design probe (${results.length}/${results.length}) — not app qualification`
      : `FAIL T3-12 disposable Git design probe (${results.filter((result) => result.passed).length}/${results.length})`,
  );
  if (results.some((result) => !result.passed)) process.exitCode = 1;
} finally {
  await rm(root, { recursive: true, force: true }).catch((error) => {
    console.error(`Could not remove disposable repository ${root}: ${error.message}`);
    process.exitCode = 1;
  });
  await rm(emptyHooks, { recursive: true, force: true }).catch((error) => {
    console.error(`Could not remove disposable hooks directory ${emptyHooks}: ${error.message}`);
    process.exitCode = 1;
  });
}
