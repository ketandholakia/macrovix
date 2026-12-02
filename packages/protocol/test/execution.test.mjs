import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";
import { execution } from "../src/index.ts";

const fixtures = JSON.parse(await readFile(
  new URL("../../../tests/contract/fixtures/execution.json", import.meta.url),
  "utf8",
));

for (const group of ["types", "objects", "unknown"]) {
  test(`execution ${group} fixtures match the TypeScript validator`, () => {
    for (const fixture of fixtures[group]) {
      const accepted = execution.checkExecutionValue(fixture.type, fixture.value);
      assert.equal(accepted, fixture.accept, JSON.stringify(fixture));
    }
  });
}

test("execution type registry separates known and unknown types", () => {
  assert.equal(execution.isKnownExecutionType("ExecutionRequest"), true);
  assert.equal(execution.isKnownExecutionType("DebugSessionStatus"), true);
  assert.equal(execution.isKnownExecutionType("UnknownExecutionType"), false);
});
