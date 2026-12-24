// Pure-JS async crash-window tracker, 64-bit witness validation, and exit-code helper
// for stage-f1-recovery-acceptance.mjs.

export function isExpectedBrowserCloseError(err) {
  const msg = String(err?.message ?? err ?? "");
  return (
    msg.includes("Target page, context or browser has been closed") ||
    msg.includes("Target closed") ||
    msg.includes("Execution context was destroyed") ||
    msg.includes("Browser has been closed")
  );
}

export function parseExactPid(rawPid) {
  let pidBig;
  if (typeof rawPid === "bigint") {
    pidBig = rawPid;
  } else if (typeof rawPid === "number" && Number.isInteger(rawPid)) {
    pidBig = BigInt(rawPid);
  } else {
    throw new Error(`Invalid witness root_pid type: ${typeof rawPid}`);
  }
  if (pidBig <= 0n || pidBig > 0xffff_ffffn) {
    throw new Error(`Witness root_pid out of Windows DWORD range: ${pidBig.toString()}`);
  }
  return Number(pidBig);
}

export function parseExactCreationTime(rawTime) {
  if (typeof rawTime === "bigint") {
    if (rawTime <= 0n) {
      throw new Error(`Witness creation_time_100ns must be positive: ${rawTime.toString()}`);
    }
    return rawTime;
  }
  if (typeof rawTime === "string" && /^[1-9][0-9]*$/.test(rawTime)) {
    return BigInt(rawTime);
  }
  throw new Error(
    `Witness creation_time_100ns must be BigInt or exact decimal string (never JS Number): ${typeof rawTime}`,
  );
}

export function jsonStringifyWithBigInt(value, space = 2) {
  return JSON.stringify(
    value,
    (_key, v) => (typeof v === "bigint" ? v.toString() : v),
    space,
  );
}

export function createInFlightBuildTracker(buildPromise) {
  const state = {
    intentionalTerminationInFlight: false,
    interruptedByIntentionalCrash: false,
    prematureCompletion: false,
    unexpectedError: null,
    settled: null,
  };

  state.settled = Promise.resolve(buildPromise).then(
    (value) => {
      if (!state.intentionalTerminationInFlight) {
        state.prematureCompletion = true;
        const err = new Error(`In-flight build completed prematurely before intentional crash: ${JSON.stringify(value)}`);
        state.unexpectedError = err;
        throw err;
      }
      return { interruptedByIntentionalCrash: false, value };
    },
    (err) => {
      if (state.intentionalTerminationInFlight && isExpectedBrowserCloseError(err)) {
        state.interruptedByIntentionalCrash = true;
        return { interruptedByIntentionalCrash: true, errorMessage: String(err?.message ?? err) };
      }
      const wrapped = err instanceof Error ? err : new Error(String(err));
      state.unexpectedError = wrapped;
      throw wrapped;
    },
  );

  // Prevent Node's global unhandledRejection from firing before caller inspects `state.settled` / `state.unexpectedError`.
  state.settled.catch(() => {});
  return state;
}

export function assertActiveWitnessForCrash(witness, isPidAliveFn) {
  if (!witness) {
    throw new Error("Missing durable process witness before crash.");
  }
  const rootPid = parseExactPid(witness.rootPid);
  const creationTime100ns = parseExactCreationTime(witness.creationTime100ns);
  if (witness.exitedAt !== null && witness.exitedAt !== undefined) {
    throw new Error(`Durable witness ${rootPid} already recorded exited_at=${String(witness.exitedAt)} before crash window.`);
  }
  if (!isPidAliveFn(rootPid)) {
    throw new Error(`Dispatched worker PID ${rootPid} already exited before crash window.`);
  }
  return {
    ...witness,
    rootPid,
    creationTime100ns,
  };
}

export async function runWithStrictExitCode(fn, expectedMinChecks = 1) {
  let exitCode = 0;
  let passedCount = 0;
  const onUnhandled = (reason) => {
    console.error("FATAL unhandledRejection in recovery acceptance:", reason);
    exitCode = 1;
    process.exitCode = 1;
  };
  process.on("unhandledRejection", onUnhandled);
  try {
    passedCount = await fn();
    if (typeof passedCount !== "number" || passedCount < expectedMinChecks) {
      throw new Error(`Incomplete acceptance run: passed=${passedCount}, expected>=${expectedMinChecks}`);
    }
  } catch (err) {
    console.error("RECOVERY ACCEPTANCE FAILED:", err);
    exitCode = 1;
    process.exitCode = 1;
  } finally {
    process.off("unhandledRejection", onUnhandled);
  }
  return { exitCode, passedCount };
}
