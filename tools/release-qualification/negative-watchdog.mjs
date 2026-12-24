// Packaged watchdog negatives: a missing and a tampered
// macrovix-job-watchdog.exe must both fail closed. Both run from disposable
// copies of the extracted package; the package itself is never modified.
import { copyFile, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { runWithStrictExitCode } from "../../apps/studio/e2e/stage-f1-recovery-harness.mjs";
import {
  buildRequest, closeStudio, createChecks, issueGrant, launchStudio, openFreshProject, preflight,
  previewAndRun, query, revokeGrants, sha256File,
} from "./common.mjs";

const STUDIO = "macrovix-studio.exe";
const WATCHDOG = "macrovix-job-watchdog.exe";
const EXPECTED_CHECKS = 17;
const checks = createChecks();
const { check } = checks;
const run = Date.now().toString(36);

async function copyPackage(env) {
  const directory = await mkdtemp(path.join(tmpdir(), "macrovix-negative-"));
  await copyFile(env.executable, path.join(directory, STUDIO));
  await copyFile(path.join(path.dirname(env.executable), WATCHDOG), path.join(directory, WATCHDOG));
  return directory;
}

const buildRow = (env, buildId) =>
  query(env.dbPath, "SELECT lifecycle, recovery_required FROM build_runs WHERE build_id = ?", buildId)[0];
const witnessCount = (env, buildId) =>
  query(env.dbPath, "SELECT COUNT(*) AS count FROM build_process_witnesses WHERE build_id = ?", buildId)[0].count;

async function scenario(env, tag, damage, body) {
  const directory = await copyPackage(env);
  let studio;
  try {
    await damage(path.join(directory, WATCHDOG));
    studio = await launchStudio(env, path.join(directory, STUDIO));
    const { projectId, projectRoot } = await openFreshProject(studio, env, tag);
    check(Boolean(projectId), `${tag}: created disposable project`);
    await writeFile(path.join(projectRoot, "src", "Program.cs"), 'System.Console.WriteLine("NEVER_EXECUTED");\n');
    issueGrant(env, "build_workspace");
    const buildId = `n_${tag}_${run}`;
    const result = await previewAndRun(studio, buildRequest(projectId, buildId));
    const status = () => studio.invoke("build_workspace_status", { request: { projectId } });
    await body({ studio, projectId, buildId, result, status });
  } finally {
    await closeStudio(studio);
    await rm(directory, { recursive: true, force: true }).catch(() => {});
  }
}

const { exitCode } = await runWithStrictExitCode(async () => {
  const env = preflight();
  const packaged = path.join(path.dirname(env.executable), WATCHDOG);
  const originalHash = await sha256File(packaged);
  try {
    await closeStudio(await launchStudio(env));
    issueGrant(env, "workbench_write");
    const [open] = query(
      env.dbPath,
      "SELECT COUNT(*) AS count FROM build_runs r WHERE r.recovery_required = 1 AND NOT EXISTS (SELECT 1 FROM build_recovery_resolutions x WHERE x.build_id = r.build_id)",
    );
    check(open.count === 0n, "No unresolved build recovery before the negatives");

    await scenario(env, "missing", (watchdog) => rm(watchdog), async ({ buildId, result, status }) => {
      check(!result.ok, "missing: build refused");
      check(result.error === "Failed to configure Job Object watchdog for asset preparation.", "missing: refusal names watchdog configuration");
      const row = buildRow(env, buildId);
      check(row?.lifecycle === "failed", "missing: run recorded failed");
      check(row.recovery_required === 0n, "missing: no recovery required");
      check(witnessCount(env, buildId) === 0n, "missing: no process witness");
      check((await status()).data?.recoveryBlocked === false, "missing: workspace stays unblocked");
    });

    const flipOneStubByte = async (watchdog) => {
      const bytes = await readFile(watchdog);
      bytes[0x4e] ^= 0x01; // Inside the DOS stub message: still a loadable PE.
      await writeFile(watchdog, bytes);
    };
    await scenario(env, "tampered", flipOneStubByte, async ({ studio, projectId, buildId, result, status }) => {
      check(!result.ok, "tampered: build refused");
      check(result.error === "Failed to spawn contained dotnet restore worker.", "tampered: restore worker never spawned");
      const row = buildRow(env, buildId);
      check(row?.lifecycle === "unknown", "tampered: run recorded unknown");
      check(row.recovery_required === 1n, "tampered: recovery required");
      check(witnessCount(env, buildId) === 0n, "tampered: no process witness");
      const blocked = (await status()).data;
      check(blocked?.unresolvedRecovery?.verificationStatus === "ready_for_verification", "tampered: ready for verification");
      const resolved = await studio.invoke("build_workspace_resolve_recovery", {
        request: { projectId, buildId, operatorConfirmed: true },
      });
      check(
        resolved.ok && resolved.data.evidenceKind === "pre_spawn_no_worker_dispatched",
        "tampered: operator resolution succeeds on pre-spawn evidence",
      );
    });

    check((await sha256File(packaged)) === originalHash, "Extracted package watchdog is unchanged");
  } finally {
    revokeGrants(env);
  }
  return checks.passed;
}, EXPECTED_CHECKS);

if (exitCode !== 0) process.exit(exitCode);
if (checks.passed !== EXPECTED_CHECKS) {
  console.error(`Expected ${EXPECTED_CHECKS} checks, ran ${checks.passed}.`);
  process.exit(1);
}
console.log(`PASS packaged watchdog negative qualification (${checks.passed} checks).`);
