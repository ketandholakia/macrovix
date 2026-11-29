// Generated from contracts/protocol-version.schema.json; run pnpm generate:protocol.

export interface ProtocolVersion {
  readonly major: number;
  readonly minor: number;
}

export function isProtocolVersion(input: unknown): input is ProtocolVersion {
  if (input === null || typeof input !== "object" || Array.isArray(input)) return false;
  const record = input as Record<string, unknown>;
  const keys = ["major","minor"];
  return Object.keys(record).length === keys.length && keys.every((key) => {
    const value = record[key];
    return Object.hasOwn(record, key) && typeof value === "number" &&
      Number.isInteger(value) && value >= 0 && value <= 65535;
  });
}
