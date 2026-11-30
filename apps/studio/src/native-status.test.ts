import { describe, expect, test } from "vitest";
import { RECORDED_NATIVE_BASELINE, nativeStatus } from "./native-status";

test("the recorded baseline never presents itself as a live connection", () => {
  expect(nativeStatus(false, undefined).state).toBe("disconnected");
  expect(nativeStatus(false, undefined).detail).toMatch(/unavailable/);
  expect(nativeStatus(false, { generation: 1 }).state).toBe("mock-connected");
  expect(nativeStatus(false, { generation: 3 }).detail).toMatch(/Simulated/);
  expect(nativeStatus(true, undefined).state).toBe("native-connected");
});

test("the qualified capability set matches the approved production scope", () => {
  const operations = RECORDED_NATIVE_BASELINE.capabilities.map((capability) => capability.operation);
  expect(operations).toEqual([
    "installationDiscovery",
    "readOnlyAttach",
    "applicationMetadata",
    "documentEnumeration",
    "page.layer.geometry",
    "vba.execution",
  ]);
  const verified = RECORDED_NATIVE_BASELINE.capabilities.filter((capability) => capability.status === "verified");
  expect(verified.map((capability) => capability.operation)).toEqual([
    "installationDiscovery",
    "readOnlyAttach",
    "applicationMetadata",
    "documentEnumeration",
  ]);
  expect(RECORDED_NATIVE_BASELINE.capabilities.find((capability) => capability.operation === "vba.execution")?.status)
    .toBe("unsupported");
  expect(RECORDED_NATIVE_BASELINE.installation).toContain("23.5.0.506");
});
