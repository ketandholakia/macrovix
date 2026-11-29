import { expect, test } from "vitest";
import { bridgeLabel } from "./bridge";

test("bridge status keeps simulated and offline states distinct", () => {
  expect(bridgeLabel(undefined)).toBe("Offline");
  expect(bridgeLabel({ mode: "mock", session: { id: "test", generation: 2 }, capabilities: [] }))
    .toBe("Mock · generation 2");
});
