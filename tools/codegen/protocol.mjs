import { mkdir, readFile, writeFile } from "node:fs/promises";

const root = new URL("../../", import.meta.url);
const schema = JSON.parse(await readFile(new URL("contracts/protocol-version.schema.json", root), "utf8"));
const fields = Object.entries(schema.properties);
const banner = "// Generated from contracts/protocol-version.schema.json; run pnpm generate:protocol.\n";

if (schema.type !== "object" || schema.additionalProperties !== false ||
    fields.some(([name, field]) => !/^[a-z]+$/.test(name) || !schema.required.includes(name) ||
      field.type !== "integer" || field.minimum !== 0 || field.maximum !== 65535)) {
  throw new Error("Unsupported protocol version schema shape");
}

const outputs = {
  "packages/protocol/src/version.generated.ts": `${banner}
export interface ProtocolVersion {
${fields.map(([name]) => `  readonly ${name}: number;`).join("\n")}
}

export function isProtocolVersion(input: unknown): input is ProtocolVersion {
  if (input === null || typeof input !== "object" || Array.isArray(input)) return false;
  const record = input as Record<string, unknown>;
  const keys = ${JSON.stringify(fields.map(([name]) => name))};
  return Object.keys(record).length === keys.length && keys.every((key) => {
    const value = record[key];
    return Object.hasOwn(record, key) && typeof value === "number" &&
      Number.isInteger(value) && value >= 0 && value <= 65535;
  });
}
`,
  "crates/protocol/src/version_generated.rs": `${banner}
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProtocolVersion {
${fields.map(([name]) => `    pub ${name}: u16,`).join("\n")}
}
`,
  "native/src/MacroVix.Protocol/ProtocolVersion.Generated.cs": `${banner}
using System.Text.Json.Serialization;

namespace MacroVix.Protocol;

[JsonUnmappedMemberHandling(JsonUnmappedMemberHandling.Disallow)]
public sealed record ProtocolVersion
{
${fields.map(([name]) => `    [JsonPropertyName("${name}")]
    public required ushort ${name[0].toUpperCase()}${name.slice(1)} { get; init; }`).join("\n\n")}
}
`,
};

for (const [path, text] of Object.entries(outputs)) {
  const target = new URL(path, root);
  if (process.argv.includes("--check")) {
    const existing = await readFile(target, "utf8");
    if (existing.replaceAll("\r\n", "\n") !== text) throw new Error(`Generated file drift: ${path}`);
  } else {
    await mkdir(new URL("./", target), { recursive: true });
    await writeFile(target, text);
  }
}
