import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";
import { ai } from "../src/index.ts";

const fixtures = JSON.parse(await readFile(
  new URL("../../../tests/contract/fixtures/ai.json", import.meta.url),
  "utf8",
));

for (const group of ["types", "objects", "unknown"]) {
  test(`ai ${group} fixtures match the TypeScript validator`, () => {
    for (const fixture of fixtures[group]) {
      const accepted = ai.checkAiValue(fixture.type, fixture.value);
      assert.equal(accepted, fixture.accept, JSON.stringify(fixture));
    }
  });
}

test("ai type registry separates known and unknown types", () => {
  assert.equal(ai.isKnownAiType("AiDiffProposal"), true);
  assert.equal(ai.isKnownAiType("UnknownAiType"), false);
});

test("ai revision token is the full workbench token", () => {
  assert.equal(ai.checkAiValue("RevisionToken", `mvxrev-${"0".repeat(64)}`), true);
  assert.equal(ai.checkAiValue("RevisionToken", `mvxrev-${"0".repeat(63)}`), false);
  assert.equal(ai.checkAiValue("RevisionToken", 1), false);
  assert.equal(ai.checkAiValue("RevisionToken", `mvxrev-${"A".repeat(64)}`), false);
});
