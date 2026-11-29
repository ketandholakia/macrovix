import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";
import { checkParams, checkResult, isKnownMethod, isMockOnlyMethod } from "../src/index.ts";

const fixtures = JSON.parse(await readFile(
  new URL("../../../tests/contract/fixtures/bridge-methods.json", import.meta.url),
  "utf8",
));

test("bridge method params fixtures match the TypeScript validator", () => {
  for (const fixture of fixtures.params) {
    const accepted = checkParams(fixture.method, fixture.value, fixture.allowMockOnly === true);
    assert.equal(accepted, fixture.accept, JSON.stringify(fixture));
  }
});

test("bridge method result fixtures match the TypeScript validator", () => {
  for (const fixture of fixtures.results) {
    const accepted = checkResult(fixture.method, fixture.value);
    assert.equal(accepted, fixture.accept, JSON.stringify(fixture));
  }
});

test("mock-only methods are separated from production methods", () => {
  assert.equal(isKnownMethod("corel.connect"), true);
  assert.equal(isMockOnlyMethod("corel.connect"), false);
  assert.equal(isMockOnlyMethod("mock.fault.crash"), true);
  assert.equal(isKnownMethod("mock.fault.unknown"), false);
  assert.equal(checkParams("mock.fault.crash", {}, false), false);
  assert.equal(checkParams("mock.fault.crash", {}, true), true);
});
