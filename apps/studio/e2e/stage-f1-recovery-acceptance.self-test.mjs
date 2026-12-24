// Regression self-test for stage-f1-recovery-harness.mjs and stage-f1-recovery-acceptance.mjs:
// Verifies crash-window tracking, premature completion, exited witness rejection,
// 64-bit SQLite BigInt retrieval & JSON serialization, cleanup on failure, and nonzero exit code.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { DatabaseSync } from "node:sqlite";
import { fileURLToPath } from "node:url";
import {
  assertActiveWitnessForCrash,
  createInFlightBuildTracker,
  jsonStringifyWithBigInt,
  parseExactCreationTime,
  parseExactPid,
  runWithStrictExitCode,
} from "./stage-f1-recovery-harness.mjs";

// 1. Expected browser close during intentional termination is cleanly recorded
{
  let rejectFn;
  const p = new Promise((_, rej) => {
    rejectFn = rej;
  });
  const tracker = createInFlightBuildTracker(p);
  tracker.intentionalTerminationInFlight = true;
  rejectFn(new Error("page.evaluate: Target page, context or browser has been closed"));
  const res = await tracker.settled;
  assert.equal(res.interruptedByIntentionalCrash, true);
  assert.equal(tracker.unexpectedError, null);
}

// 2. Unexpected page closure BEFORE intentional termination fails
{
  let rejectFn;
  const p = new Promise((_, rej) => {
    rejectFn = rej;
  });
  const tracker = createInFlightBuildTracker(p);
  rejectFn(new Error("page.evaluate: Target page, context or browser has been closed"));
  await assert.rejects(tracker.settled, /Target page, context or browser has been closed/);
  assert.ok(tracker.unexpectedError instanceof Error);
}

// 3. Premature completion before crash window fails
{
  const tracker = createInFlightBuildTracker(Promise.resolve({ lifecycle: "completed" }));
  await assert.rejects(tracker.settled, /prematurely/);
  assert.ok(tracker.prematureCompletion);
}

// 4. Exited witness (already exited_at or dead PID) is rejected before crash
{
  assert.throws(
    () =>
      assertActiveWitnessForCrash(
        { rootPid: 4242n, creationTime100ns: 134417609057255208n, exitedAt: 99999n },
        () => true,
      ),
    /already recorded exited_at/,
  );
  assert.throws(
    () =>
      assertActiveWitnessForCrash(
        { rootPid: 4242n, creationTime100ns: 134417609057255208n, exitedAt: null },
        () => false,
      ),
    /already exited before crash window/,
  );
  const ok = assertActiveWitnessForCrash(
    { rootPid: 4242n, creationTime100ns: 134417609057255208n, exitedAt: null },
    () => true,
  );
  assert.equal(ok.rootPid, 4242);
  assert.equal(ok.creationTime100ns, 134417609057255208n);
}

// 5. Cleanup runs on failure and incomplete check count produces nonzero exit code
{
  let cleaned = false;
  const out = await runWithStrictExitCode(async () => {
    try {
      throw new Error("simulated failure");
    } finally {
      cleaned = true;
    }
  }, 5);
  assert.equal(cleaned, true);
  assert.equal(out.exitCode, 1);
  process.exitCode = 0;

  const inc = await runWithStrictExitCode(async () => 2, 5);
  assert.equal(inc.exitCode, 1);
  process.exitCode = 0;
}

// 6. Subprocess verification: deliberate failure returns nonzero exit code to OS
const selfDir = path.dirname(fileURLToPath(import.meta.url));
const harnessUrl = new URL("./stage-f1-recovery-harness.mjs", import.meta.url).href;
let failedExit = 0;
try {
  execFileSync(
    process.execPath,
    [
      "--input-type=module",
      "-e",
      `import { runWithStrictExitCode } from ${JSON.stringify(harnessUrl)}; await runWithStrictExitCode(async () => { throw new Error("deliberate failure"); }, 1);`,
    ],
    { cwd: selfDir, stdio: "pipe" },
  );
} catch (err) {
  failedExit = err.status ?? 1;
}
assert.notEqual(failedExit, 0, "Deliberate harness failure must exit nonzero");

// 7. Actual acceptance script top-level failure path exits nonzero
let topLevelFailedExit = 0;
try {
  execFileSync(
    process.execPath,
    [path.join(selfDir, "stage-f1-recovery-acceptance.mjs"), "--self-test-fail"],
    { cwd: selfDir, stdio: "pipe" },
  );
} catch (err) {
  topLevelFailedExit = err.status ?? 1;
}
assert.notEqual(topLevelFailedExit, 0, "Actual acceptance script top-level failure must exit nonzero");

// 8. Disposable SQLite 64-bit Windows FILETIME precision, JSON serialization, and identity checks
{
  const tempDir = mkdtempSync(path.join(tmpdir(), "mvx-sqlite64-"));
  const dbPath = path.join(tempDir, "witness64.sqlite3");
  try {
    const dbW = new DatabaseSync(dbPath);
    dbW.exec(`
      PRAGMA journal_mode = WAL;
      CREATE TABLE build_process_witnesses (
        witness_id INTEGER PRIMARY KEY AUTOINCREMENT,
        build_id TEXT NOT NULL,
        step TEXT NOT NULL,
        root_pid INTEGER NOT NULL,
        creation_time_100ns INTEGER NOT NULL,
        exited_at INTEGER
      );
    `);
    const ins = dbW.prepare(
      "INSERT INTO build_process_witnesses(build_id, step, root_pid, creation_time_100ns, exited_at) VALUES (?, ?, ?, ?, ?)",
    );
    ins.run("b_64", "restore", 10101, 134417609029758115n, 1797221536000n);
    ins.run("b_64", "compile", 20202, 134417609057255208n, null);
    ins.run("b_64_adj", "compile", 20202, 134417609057255209n, null);
    dbW.close();

    const dbR = new DatabaseSync(dbPath, { timeout: 1000 });
    dbR.exec("PRAGMA query_only = ON;");
    const q = dbR.prepare(
      "SELECT witness_id, step, root_pid, creation_time_100ns, exited_at FROM build_process_witnesses WHERE build_id = ? AND step = 'compile'",
    );
    q.setReadBigInts(true);
    const row1 = q.get("b_64");
    const row2 = q.get("b_64_adj");
    dbR.close();

    assert.equal(typeof row1.creation_time_100ns, "bigint");
    assert.equal(row1.creation_time_100ns, 134417609057255208n);
    assert.equal(row2.creation_time_100ns, 134417609057255209n);
    assert.notEqual(row1.creation_time_100ns, row2.creation_time_100ns, "Adjacent 64-bit timestamps must remain distinguishable");

    const checked = assertActiveWitnessForCrash(
      { rootPid: row1.root_pid, creationTime100ns: row1.creation_time_100ns, exitedAt: row1.exited_at },
      () => true,
    );
    assert.equal(checked.rootPid, 20202);
    assert.equal(checked.creationTime100ns, 134417609057255208n);

    // Exact decimal serialization (no rounding or truncation)
    const serialized = jsonStringifyWithBigInt({ row1, row2, restoreTime: 134417609029758115n }, 0);
    assert.ok(serialized.includes('"134417609057255208"'));
    assert.ok(serialized.includes('"134417609057255209"'));
    assert.ok(serialized.includes('"134417609029758115"'));

    // Reject JS Number creation_time_100ns & out-of-range PIDs
    assert.throws(() => parseExactCreationTime(134417609057255208), /never JS Number/);
    assert.throws(() => parseExactPid(0n), /DWORD range/);
    assert.throws(() => parseExactPid(0x1_0000_0000n), /DWORD range/);
  } finally {
    rmSync(tempDir, { recursive: true, force: true });
  }
}

console.log("PASS stage-f1-recovery-acceptance self-test (8/8).");
