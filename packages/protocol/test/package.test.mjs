import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";
import { packaging } from "../src/index.ts";

const fixtures = JSON.parse(await readFile(
  new URL("../../../tests/contract/fixtures/package.json", import.meta.url),
  "utf8",
));

for (const group of ["types", "objects", "unknown"]) {
  test(`package ${group} fixtures match the TypeScript validator`, () => {
    for (const fixture of fixtures[group]) {
      assert.equal(packaging.checkPackageValue(fixture.type, fixture.value), fixture.accept, JSON.stringify(fixture));
    }
  });
}
