import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";
import { checkWorkbenchValue, isKnownWorkbenchType } from "../src/index.ts";

const fixtures = JSON.parse(await readFile(
  new URL("../../../tests/contract/fixtures/workbench.json", import.meta.url),
  "utf8",
));

for (const group of ["types", "objects", "unknown"]) {
  test(`workbench ${group} fixtures match the TypeScript validator`, () => {
    for (const fixture of fixtures[group]) {
      const accepted = checkWorkbenchValue(fixture.type, fixture.value);
      assert.equal(accepted, fixture.accept, JSON.stringify(fixture));
    }
  });
}

test("workbench type registry separates known and unknown types", () => {
  assert.equal(isKnownWorkbenchType("RelativePath"), true);
  assert.equal(isKnownWorkbenchType("UnknownType"), false);
});
