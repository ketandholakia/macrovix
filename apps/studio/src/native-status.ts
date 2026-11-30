/**
 * Native status representation. Distinct connection states are rendered from
 * typed facts only; recorded qualification evidence is NEVER presented as a
 * live connection. The qualified production baseline is CorelDRAW 2021.5 x64
 * build 23.5.0.506 with exactly four verified read-only capabilities
 * ([ADR-033]; page/layer/rectangle stay unknown, VBA execution stays
 * unsupported). No native activation happens from this module.
 */

export type NativeConnectionState =
  | "disconnected"
  | "mock-connected"
  | "native-unavailable"
  | "native-connected";

export interface RecordedCapability {
  readonly operation: string;
  readonly status: "verified" | "unknown" | "unsupported";
  readonly provenance: string;
}

/** The qualified production capability set (recorded evidence, not a session). */
export const RECORDED_NATIVE_BASELINE = {
  installation: "CorelDRAW 2021.5 x64 build 23.5.0.506",
  evidence: "ADR-033 qualified read-only handshake (recorded 2026-11-29)",
  capabilities: [
    { operation: "installationDiscovery", status: "verified", provenance: "recorded evidence" },
    { operation: "readOnlyAttach", status: "verified", provenance: "recorded evidence" },
    { operation: "applicationMetadata", status: "verified", provenance: "recorded evidence" },
    { operation: "documentEnumeration", status: "verified", provenance: "recorded evidence" },
    { operation: "page.layer.geometry", status: "unknown", provenance: "not qualified in production" },
    { operation: "vba.execution", status: "unsupported", provenance: "excluded from production claims" },
  ] as const satisfies readonly RecordedCapability[],
} as const;

/** A mock session's capability report (simulated provenance). */
export interface MockReportedCapability {
  readonly name: string;
  readonly status: string;
  readonly evidence: string;
}

export interface NativeStatus {
  readonly state: NativeConnectionState;
  readonly detail: string;
  readonly reportedCapabilities?: readonly MockReportedCapability[];
}

/** Derive the status line from the session/mock state; never claims a live
 * native connection from recorded evidence. */
export function nativeStatus(
  nativeModeEnabled: boolean,
  mockSession: { generation: number } | undefined,
): NativeStatus {
  if (mockSession) {
    return {
      state: "mock-connected",
      detail: `Simulated session · generation ${mockSession.generation} (no native code reached)`,
    };
  }
  if (nativeModeEnabled) {
    // Native mode requires a qualified live handshake; the UI itself never
    // establishes one — it only represents an already-gated state.
    return { state: "native-connected", detail: "Native connection active (qualified read-only scope)" };
  }
  return {
    state: "disconnected",
    detail: "Offline · native connection unavailable in this build",
  };
}
