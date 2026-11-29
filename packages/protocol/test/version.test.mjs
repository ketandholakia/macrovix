import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";
import { isProtocolVersion, negotiate } from "../src/index.ts";

const fixtures = JSON.parse(await readFile(
  new URL("../../../tests/contract/fixtures/protocol-version.json", import.meta.url),
  "utf8",
));

test("shared schema fixtures match the TypeScript validator", () => {
  for (const fixture of fixtures.valid) assert.equal(isProtocolVersion(fixture), true);
  for (const fixture of fixtures.invalid) assert.equal(isProtocolVersion(fixture), false);
});

test("negotiates the lower minor only for an equal major", () => {
  assert.deepEqual(negotiate({ major: 1, minor: 3 }, { major: 1, minor: 2 }), { major: 1, minor: 2 });
  assert.equal(negotiate({ major: 1, minor: 3 }, { major: 2, minor: 0 }), undefined);
});
