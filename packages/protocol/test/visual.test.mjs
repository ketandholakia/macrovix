import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";
import { visual } from "../src/index.ts";

const fixtures = JSON.parse(await readFile(
  new URL("../../../tests/contract/fixtures/visual.json", import.meta.url),
  "utf8",
));

for (const group of ["types", "objects", "unknown"]) {
  test(`visual ${group} fixtures match the TypeScript validator`, () => {
    for (const fixture of fixtures[group]) {
      const accepted = visual.checkVisualValue(fixture.type, fixture.value);
      assert.equal(accepted, fixture.accept, JSON.stringify(fixture));
    }
  });
}

test("visual type registry separates known and unknown types", () => {
  assert.equal(visual.isKnownVisualType("FormValidateRequest"), true);
  assert.equal(visual.isKnownVisualType("WorkflowSimulateResult"), true);
  assert.equal(visual.isKnownVisualType("UnknownVisualType"), false);
});
