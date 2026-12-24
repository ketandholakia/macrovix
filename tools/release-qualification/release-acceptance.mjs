// Packaged release acceptance: the 21 C# build checks of
// apps/studio/e2e/stage-f1-csharp-build-acceptance.mjs (Part A) and the 16
// crash/restart recovery checks of stage-f1-recovery-acceptance.mjs (Part B),
// run against a release executable and its real data directory.
import { once } from "node:events";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import {
  assertActiveWitnessForCrash,
  createInFlightBuildTracker,
  runWithStrictExitCode,
} from "../../apps/studio/e2e/stage-f1-recovery-harness.mjs";
import {
  buildRequest, closeStudio, createChecks, issueGrant, launchStudio, openBuildTab, openFreshProject,
  preflight, previewAndRun, query, revokeGrants, root, sha256File, sleep, waitForOpenProject,
} from "./common.mjs";

const EXPECTED_CHECKS = 37;
const checks = createChecks();
const { check } = checks;
const run = Date.now().toString(36);
const id = (suffix) => `q_${suffix}_${run}`;

function isPidAlive(pid) {
  try {
    process.kill(pid, 0);
    return true;
  } catch (error) {
    return error?.code === "EPERM";
  }
}

// Same controlled long-running compiler workload as the F1 recovery test.
function longCompilerSource() {
  const lines = ['System.Console.WriteLine("NEVER_EXECUTED");'];
  for (let i = 0; i < 60_000; i += 1) lines.push(`public class C${i} { public int Value { get; set; } }`);
  return `${lines.join("\n")}\n`;
}

async function waitForCompileWitness(env, buildId, tracker) {
  const deadline = Date.now() + 20_000;
  let lastError = null;
  while (Date.now() < deadline) {
    if (tracker.unexpectedError) throw tracker.unexpectedError;
    let row;
    try {
      [row] = query(
        env.dbPath,
        "SELECT root_pid, creation_time_100ns, exited_at FROM build_process_witnesses WHERE build_id = ? AND step = 'compile' ORDER BY witness_id DESC LIMIT 1",
        buildId,
      );
    } catch (error) {
      lastError = error; // A locked database is retried until the deadline.
    }
    if (row) {
      return assertActiveWitnessForCrash(
        { rootPid: row.root_pid, creationTime100ns: row.creation_time_100ns, exitedAt: row.exited_at },
        isPidAlive,
      );
    }
    await sleep(25);
  }
  throw new Error(`No active compile witness for ${buildId}. ${lastError?.message ?? ""}`);
}

async function partBuild(env, scratch) {
  let studio = await launchStudio(env);
  try {
    const { projectId, projectRoot } = await openFreshProject(studio, env, "build");
    const listed = await studio.invoke("workbench_list_projects", {});
    check(listed.ok && listed.data.recent[0]?.projectId === projectId, "Created disposable project");

    const sentinel = path.join(scratch, "build-must-not-execute.txt");
    const program = `using System;\nSystem.IO.File.WriteAllText(${JSON.stringify(sentinel)}, "EXECUTED");\nConsole.WriteLine(App.Util.Add(2, 3));\n`;
    const source = (name) => path.join(projectRoot, "src", name);
    await writeFile(source("Util.cs"), "namespace App { public static class Util { public static int Add(int a, int b) => a + b; } }\n");
    await writeFile(source("Program.cs"), program);
    await writeFile(source("Bad.cs"), "syntax error;\n");

    const request = (buildId, extra) =>
      buildRequest(projectId, buildId, { sourceRelPaths: ["src/Program.cs", "src/Util.cs"], ...extra });
    const preview = (buildId, extra) => studio.invoke("build_workspace_preview", { request: request(buildId, extra) });
    const dispatch = (buildId, previewId, operatorConfirmed = true) =>
      studio.invoke("build_workspace_run", { request: { projectId, buildId, previewId, operatorConfirmed } });

    issueGrant(env, "execute_runtime");
    check(!(await preview(id("b1"))).ok, "Missing build_workspace grant (and execute_runtime misuse) refused");

    issueGrant(env, "build_workspace");
    const ok = await preview(id("b1"));
    check(
      ok.ok && ok.data.generatedCsproj.includes("src/Program.cs") && ok.data.generatedCsproj.includes("src/Util.cs"),
      "Backend issued controlled C# build preview for multiple .cs files",
    );
    const built = await dispatch(id("b1"), ok.data.previewId);
    const manifest = built.data?.outputManifest;
    check(
      built.ok && built.data.lifecycle === "completed" && manifest?.dllSha256?.length === 64
        && manifest?.runtimeconfigSha256?.length === 64 && manifest?.depsSha256?.length === 64,
      "Multi-file C# compilation succeeded and returned an output manifest",
    );
    for (const [file, hash] of [["dllPath", "dllSha256"], ["runtimeconfigPath", "runtimeconfigSha256"], ["depsPath", "depsSha256"]]) {
      check((await sha256File(manifest[file])) === manifest[hash].toLowerCase(), `${file} matches its manifest hash`);
    }
    let executed = true;
    try {
      await readFile(sentinel);
    } catch (error) {
      if (error.code !== "ENOENT") throw error;
      executed = false;
    }
    check(!executed, "Build did not execute the compiled assembly");

    const [persisted] = query(env.dbPath, "SELECT lifecycle, recovery_required FROM build_runs WHERE build_id = ?", id("b1"));
    check(persisted?.lifecycle === "completed" && persisted.recovery_required === 0n, "Successful build outcome persisted");
    const [consent] = query(env.dbPath, "SELECT COUNT(*) AS count FROM build_consents WHERE consumed_build_id = ? AND consumed_at IS NOT NULL", id("b1"));
    check(consent.count === 1n, "Exactly one consumed build consent persisted");

    check(!(await dispatch(id("b1"), ok.data.previewId, false)).ok, "Unconfirmed C# build refused");
    check(!(await dispatch(id("b1"), "fabricated")).ok, "Fabricated build preview refused");

    const mutation = await preview(id("mut"));
    check(mutation.ok, "Source-substitution preview issued");
    await writeFile(source("Program.cs"), "// changed after preview\n");
    check(!(await dispatch(id("mut"), mutation.data.previewId)).ok, "Source substitution after preview refused");
    await writeFile(source("Program.cs"), program);

    await writeFile(path.join(projectRoot, "Directory.Packages.props"), "<Project />");
    check(!(await preview(id("inh"))).ok, "Inherited Directory.Packages.props refused");
    await rm(path.join(projectRoot, "Directory.Packages.props"));
    check(!(await preview(id("trav"), { sourceRelPaths: ["../escape.cs"] })).ok, "Parent path traversal refused");
    check(!(await preview("../escape_id")).ok, "Build ID path traversal refused");

    const badPreview = await preview(id("bad"), { sourceRelPaths: ["src/Bad.cs"] });
    const bad = await dispatch(id("bad"), badPreview.data?.previewId);
    check(
      bad.ok && bad.data.lifecycle === "failed" && bad.data.diagnostics[0]?.severity === "error",
      "Compiler error diagnostics returned cleanly",
    );
    check(!(await dispatch(id("bad"), badPreview.data.previewId)).ok, "Consumed build preview replay refused");

    await openBuildTab(studio);
    await studio.page.locator('[aria-label="C# Workspace Build (Stage F1)"]').waitFor({ timeout: 10_000 });
    check(true, "Studio Build tab renders Stage F1 controls");

    const acl = JSON.parse(await readFile(path.join(root, "apps", "studio", "src-tauri", "capabilities", "main.json"), "utf8"));
    check(acl.permissions?.length === 47, "capabilities/main.json ACL in this checkout has exactly 47 entries");
  } finally {
    await closeStudio(studio);
    studio = null;
  }
}

async function partRecovery(env, scratch) {
  let studio = await launchStudio(env);
  try {
    const { name, projectId, projectRoot } = await openFreshProject(studio, env, "recovery");
    check(Boolean(projectId), "Created disposable project for crash/restart test");
    await writeFile(path.join(projectRoot, "src", "Program.cs"), 'using System;\nConsole.WriteLine("F1_RECOVERY_OK");\n');
    await writeFile(path.join(projectRoot, "src", "CrashWorkload.cs"), longCompilerSource());

    await openBuildTab(studio);
    await studio.page.locator('[aria-label="C# Workspace Build (Stage F1)"]').waitFor({ timeout: 10_000 });
    const status = () => studio.invoke("build_workspace_status", { request: { projectId } });
    const normal = await status();
    check(normal.ok && normal.data.recoveryBlocked === false, "Normal Build status is unblocked");
    const cross = await studio.invoke("build_workspace_status", { request: { projectId: "unrelated_proj" } });
    check(!cross.ok, "Cross-workspace build_workspace_status rejected");

    const buildId = id("crash");
    const preview = await studio.invoke("build_workspace_preview", {
      request: buildRequest(projectId, buildId, { sourceRelPaths: ["src/CrashWorkload.cs"], timeoutMs: 30_000 }),
    });
    check(preview.ok && Boolean(preview.data.previewId), "Issued build preview prior to crash");
    const previewId = preview.data.previewId;

    const tracker = createInFlightBuildTracker(
      studio.page.evaluate(
        (request) => window.__TAURI_INTERNALS__.invoke("build_workspace_run", { request }),
        { projectId, buildId, previewId, operatorConfirmed: true },
      ),
    );
    const witness = await waitForCompileWitness(env, buildId, tracker);
    check(witness.rootPid > 0 && isPidAlive(witness.rootPid), "Observed active durable compile witness before crash");

    tracker.intentionalTerminationInFlight = true;
    studio.child.kill("SIGKILL");
    await Promise.race([
      once(studio.child, "exit"),
      sleep(5_000).then(() => { if (studio.child.signalCode === null) throw new Error("Studio did not exit."); }),
    ]);
    const settled = await tracker.settled;
    check(settled.interruptedByIntentionalCrash === true, "In-flight IPC promise interrupted by the intentional crash");

    const deadline = Date.now() + 3_000;
    while (isPidAlive(witness.rootPid) && Date.now() < deadline) await sleep(50);
    check(!isPidAlive(witness.rootPid), "Dispatched worker PID terminated on Studio crash");
    await closeStudio(studio);

    studio = await launchStudio(env);
    await waitForOpenProject(studio, name);
    await openBuildTab(studio);
    await studio.page.locator('[aria-label="Build Recovery Required"]').waitFor({ timeout: 15_000 });
    await studio.page.screenshot({ path: path.join(scratch, "recovery-blocked.png") });
    check(true, "Restarted Studio displayed the Recovery Required banner");

    let blocked = await status();
    const quiescenceDeadline = Date.now() + 5_000;
    while (blocked.data?.unresolvedRecovery?.verificationStatus === "process_still_active" && Date.now() < quiescenceDeadline) {
      await sleep(50);
      blocked = await status();
    }
    const incident = blocked.data?.unresolvedRecovery;
    check(
      blocked.data?.recoveryBlocked === true && incident?.buildId === buildId
        && incident.historicalLifecycle === "unknown" && incident.verificationStatus === "ready_for_verification"
        && String(incident.availableEvidenceSummary).includes("ActiveProcesses=0"),
      "Status reports blocked, historical unknown and verified watchdog quiescence",
    );
    check(
      await studio.page.getByRole("button", { name: "Build (Controlled C#)" }).isDisabled(),
      "Build action is disabled while recovery is unresolved",
    );
    const replay = await studio.invoke("build_workspace_run", {
      request: { projectId, buildId, previewId, operatorConfirmed: true },
    });
    check(!replay.ok, "Stale preview replay refused after crash");
    const unconfirmed = await studio.invoke("build_workspace_resolve_recovery", {
      request: { projectId, buildId, operatorConfirmed: false },
    });
    check(!unconfirmed.ok, "Unconfirmed recovery resolution refused");

    await studio.page.getByRole("button", { name: "Verify and Resolve Recovery" }).click();
    await studio.page.locator('[aria-label="Build Recovery Resolved"]').waitFor({ timeout: 15_000 });
    check(true, "Operator verified recovery clearance succeeded via UI");
    const after = await status();
    check(
      after.data?.recoveryBlocked === false
        && after.data.recentBuilds.some((entry) => entry.buildId === buildId && entry.lifecycle === "unknown"),
      "Historical unknown outcome preserved after verified clearance",
    );

    const freshId = id("fresh");
    const fresh = await studio.invoke("build_workspace_preview", { request: buildRequest(projectId, freshId) });
    check(fresh.ok, "Fresh preview succeeds after verified recovery");
    const rebuilt = await studio.invoke("build_workspace_run", {
      request: { projectId, buildId: freshId, previewId: fresh.data.previewId, operatorConfirmed: true },
    });
    check(rebuilt.ok && rebuilt.data.lifecycle === "completed", "Fresh controlled C# build succeeds after recovery");
  } finally {
    await closeStudio(studio);
  }
}

const { exitCode } = await runWithStrictExitCode(async () => {
  const env = preflight();
  console.log(`Studio: ${env.executable}\nData:   ${env.dataDirectory}`);
  const scratch = await mkdtemp(path.join(tmpdir(), "macrovix-qualify-"));
  try {
    // The application creates its database on first launch.
    await closeStudio(await launchStudio(env));
    issueGrant(env, "workbench_write");
    // A grant left over from earlier use would defeat the refusal check.
    issueGrant(env, "build_workspace", "revoke");
    await partBuild(env, scratch);
    await partRecovery(env, scratch);
  } finally {
    revokeGrants(env);
  }
  console.log(`Screenshot: ${path.join(scratch, "recovery-blocked.png")}`);
  return checks.passed;
}, EXPECTED_CHECKS);

if (exitCode !== 0) process.exit(exitCode);
if (checks.passed !== EXPECTED_CHECKS) {
  console.error(`Expected ${EXPECTED_CHECKS} checks, ran ${checks.passed}.`);
  process.exit(1);
}
console.log(`PASS packaged release acceptance (${checks.passed} checks).`);
