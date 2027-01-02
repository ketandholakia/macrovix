export * from "./version.generated.ts";
export * from "./bridge.generated.ts";
export * from "./workbench.generated.ts";
export * as visual from "./visual.generated.ts";
export * as execution from "./execution.generated.ts";
export * as ai from "./ai.generated.ts";
export * as packaging from "./package.generated.ts";

import type { ProtocolVersion } from "./version.generated.ts";

export function negotiate(local: ProtocolVersion, peer: ProtocolVersion): ProtocolVersion | undefined {
  if (local.major !== peer.major) return undefined;
  return { major: local.major, minor: Math.min(local.minor, peer.minor) };
}
