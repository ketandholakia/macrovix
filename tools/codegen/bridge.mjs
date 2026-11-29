import { mkdir, readFile, writeFile } from "node:fs/promises";

const root = new URL("../../", import.meta.url);
const schema = JSON.parse(await readFile(new URL("contracts/bridge-methods.schema.json", root), "utf8"));
const defs = schema.$defs;
const methods = schema["x-methods"];
const { major, minor } = schema["x-protocol"];
const banner = "// Generated from contracts/bridge-methods.schema.json; run pnpm generate:bridge.\n";
const INT_MAX = 4294967295;

const refName = (ref) => {
  if (typeof ref !== "string" || !ref.startsWith("#/$defs/")) throw new Error(`Unsupported $ref ${ref}`);
  return ref.slice("#/$defs/".length);
};
const kind = (name) => {
  const def = defs[name];
  if (!def) throw new Error(`Unknown definition ${name}`);
  if (def.enum) return "enum";
  if (["object", "array", "string", "integer", "boolean"].includes(def.type)) return def.type;
  throw new Error(`Unsupported definition ${name}`);
};
const range = (prop) => ({ min: prop.minimum ?? 0, max: prop.maximum ?? INT_MAX });
const strRange = (prop) => ({ min: prop.minLength ?? 0, max: prop.maxLength ?? Number.POSITIVE_INFINITY });
const required = (def, key) => (def.required ?? []).includes(key);
const snake = (name) => name.replace(/[A-Z]/g, (letter) => `_${letter.toLowerCase()}`);
const snakeType = (name) => snake(name).replace(/^_/, "");
const pascal = (name) => name[0].toUpperCase() + name.slice(1);
const camel = (name) => name[0].toLowerCase() + name.slice(1);
const parseFn = (name) => kind(name) === "array" ? "array" : "object";
const variant = (value) => value === value.toUpperCase()
  ? value[0].toUpperCase() + value.slice(1).toLowerCase()
  : pascal(value);

function needsBounds(name, seen = new Set()) {
  if (seen.has(name)) return false;
  seen.add(name);
  if (kind(name) === "object") {
    return Object.values(defs[name].properties).some((prop) => {
      if (prop.type === "integer") {
        const { min, max } = range(prop);
        return min > 0 || max < INT_MAX;
      }
      if (prop.type === "string") {
        const { min, max } = strRange(prop);
        return min > 0 || max !== Number.POSITIVE_INFINITY;
      }
      if (prop.$ref) return needsBounds(refName(prop.$ref), new Set(seen));
      if (prop.type === "array" && prop.items.$ref) return needsBounds(refName(prop.items.$ref), new Set(seen));
      return false;
    });
  }
  if (kind(name) === "array" && defs[name].items.$ref) return needsBounds(refName(defs[name].items.$ref), seen);
  return false;
}

for (const method of methods) {
  if (typeof method.name !== "string" || typeof method.mockOnly !== "boolean" || !defs[method.params] || !defs[method.result])
    throw new Error(`Invalid method entry ${JSON.stringify(method)}`);
}

// ---------------------------------------------------------------- TypeScript

function tsType(prop) {
  if (prop.$ref) return refName(prop.$ref);
  if (prop.type === "string") return "string";
  if (prop.type === "integer") return "number";
  if (prop.type === "boolean") return "boolean";
  if (prop.type === "array") return `readonly ${tsType(prop.items)}[]`;
  throw new Error(`Unsupported property ${JSON.stringify(prop)}`);
}

function tsCheck(prop, access) {
  if (prop.$ref) return `is${refName(prop.$ref)}(${access})`;
  if (prop.type === "string") {
    const { min, max } = strRange(prop);
    return `isStringLength(${access}, ${min}, ${max})`;
  }
  if (prop.type === "integer") {
    const { min, max } = range(prop);
    return `isIntegerIn(${access}, ${min}, ${max})`;
  }
  if (prop.type === "boolean") return `typeof ${access} === "boolean"`;
  if (prop.type === "array") return `Array.isArray(${access}) && ${access}.every(is${refName(prop.items.$ref)})`;
  throw new Error(`Unsupported property ${JSON.stringify(prop)}`);
}

function ts() {
  const out = [banner, `export const BRIDGE_PROTOCOL = { major: ${major}, minor: ${minor} } as const;\n`];
  for (const name of Object.keys(defs)) {
    const def = defs[name];
    const k = kind(name);
    if (k === "enum") {
      out.push(`export type ${name} = ${def.enum.map((value) => JSON.stringify(value)).join(" | ")};`);
      out.push(`export function is${name}(value: unknown): value is ${name} {`);
      out.push(`  return ${def.enum.map((value) => `value === ${JSON.stringify(value)}`).join(" || ")};`);
      out.push("}\n");
    } else if (k === "object") {
      out.push(`export interface ${name} {`);
      for (const [key, prop] of Object.entries(def.properties))
        out.push(`  readonly ${key}${required(def, key) ? "" : "?"}: ${tsType(prop)};`);
      out.push("}");
      out.push(`export function is${name}(value: unknown): value is ${name} {`);
      out.push("  if (!isRecord(value)) return false;");
      const keys = Object.keys(def.properties);
      if (keys.length === 0) out.push("  return Object.keys(value).length === 0;");
      else {
        out.push(`  if (!Object.keys(value).every((key) => ${JSON.stringify(keys)}.includes(key))) return false;`);
        for (const [key, prop] of Object.entries(def.properties)) {
          const access = `value.${key}`;
          if (required(def, key)) out.push(`  if (!(${tsCheck(prop, access)})) return false;`);
          else out.push(`  if (${access} !== undefined && !(${tsCheck(prop, access)})) return false;`);
        }
        out.push("  return true;");
      }
      out.push("}\n");
    } else if (k === "array") {
      out.push(`export type ${name} = readonly ${tsType(def.items)}[];`);
      out.push(`export function is${name}(value: unknown): value is ${name} {`);
      out.push(`  return Array.isArray(value) && value.every(is${refName(def.items.$ref)});`);
      out.push("}\n");
    } else {
      throw new Error(`Unsupported top-level definition ${name}`);
    }
  }
  out.push(`export const BRIDGE_METHODS = {`);
  for (const method of methods)
    out.push(`  ${JSON.stringify(method.name)}: { mockOnly: ${method.mockOnly}, params: "${method.params}", result: "${method.result}" },`);
  out.push("} as const;\n");
  out.push(`export type BridgeMethod = keyof typeof BRIDGE_METHODS;

export function isKnownMethod(method: string): method is BridgeMethod {
  return Object.hasOwn(BRIDGE_METHODS, method);
}

export function isMockOnlyMethod(method: string): boolean {
  return isKnownMethod(method) && BRIDGE_METHODS[method].mockOnly;
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function isStringLength(value: unknown, minimum: number, maximum: number): boolean {
  if (typeof value !== "string") return false;
  // JSON Schema lengths count code points, not UTF-16 units.
  const length = [...value].length;
  return length >= minimum && length <= maximum;
}

function isIntegerIn(value: unknown, minimum: number, maximum: number): boolean {
  return typeof value === "number" && Number.isInteger(value) && value >= minimum && value <= maximum;
}

export function checkParams(method: string, value: unknown, allowMockOnly = false): boolean {
  if (!isKnownMethod(method)) return false;
  if (BRIDGE_METHODS[method].mockOnly && !allowMockOnly) return false;
  switch (method) {`);
  for (const method of methods) out.push(`    case ${JSON.stringify(method.name)}: return is${method.params}(value);`);
  out.push(`    default: return false;
  }
}

export function checkResult(method: string, value: unknown): boolean {
  switch (method) {`);
  for (const method of methods) out.push(`    case ${JSON.stringify(method.name)}: return is${method.result}(value);`);
  out.push(`    default: return false;
  }
}`);
  return `${out.join("\n")}\n`;
}

// ---------------------------------------------------------------------- Rust

function rustType(prop) {
  if (prop.$ref) return refName(prop.$ref);
  if (prop.type === "string") return "String";
  if (prop.type === "integer") return "u32";
  if (prop.type === "boolean") return "bool";
  if (prop.type === "array") return `Vec<${rustType(prop.items)}>`;
  throw new Error(`Unsupported property ${JSON.stringify(prop)}`);
}

function rust() {
  const out = [banner, "use serde::{Deserialize, Serialize};\n"];
  out.push(`pub const BRIDGE_PROTOCOL_MAJOR: u16 = ${major};`);
  out.push(`pub const BRIDGE_PROTOCOL_MINOR: u16 = ${minor};\n`);
  for (const name of Object.keys(defs)) {
    const def = defs[name];
    const k = kind(name);
    if (k === "enum") {
      out.push("#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]");
      out.push(`pub enum ${name} {`);
      for (const value of def.enum) out.push(`    #[serde(rename = ${JSON.stringify(value)})]\n    ${variant(value)},`);
      out.push("}\n");
    } else if (k === "object") {
      out.push("#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]");
      out.push('#[serde(rename_all = "camelCase", deny_unknown_fields)]');
      if (Object.keys(def.properties).length === 0) {
        out.push(`pub struct ${name} {}\n`);
      } else {
        out.push(`pub struct ${name} {`);
        for (const [key, prop] of Object.entries(def.properties)) {
          if (!required(def, key)) out.push('    #[serde(default, skip_serializing_if = "Option::is_none")]');
          const type = required(def, key) ? rustType(prop) : `Option<${rustType(prop)}>`;
          out.push(`    pub ${snake(key)}: ${type},`);
        }
        out.push("}\n");
      }
    } else if (k === "array") {
      out.push(`pub type ${name} = Vec<${rustType(def.items)}>;\n`);
    } else {
      throw new Error(`Unsupported top-level definition ${name}`);
    }
  }

  out.push("pub const BRIDGE_METHODS: &[(&str, bool)] = &[");
  for (const method of methods) out.push(`    (${JSON.stringify(method.name)}, ${method.mockOnly}),`);
  out.push("];\n");
  out.push(`pub fn is_known_method(method: &str) -> bool {
    BRIDGE_METHODS.iter().any(|(name, _)| *name == method)
}

pub fn is_mock_only_method(method: &str) -> bool {
    BRIDGE_METHODS
        .iter()
        .any(|(name, mock)| *name == method && *mock)
}

pub fn check_params(
    method: &str,
    value: &serde_json::Value,
    allow_mock_only: bool,
) -> Result<(), &'static str> {
    if !is_known_method(method) {
        return Err("unknown method");
    }
    if is_mock_only_method(method) && !allow_mock_only {
        return Err("mock-only method");
    }
    match method {`);
  for (const method of methods) {
    if (!needsBounds(method.params)) {
      out.push(`        ${JSON.stringify(method.name)} => ${parseFn(method.params)}::<${method.params}>(value).map(drop),`);
      continue;
    }
    out.push(`        ${JSON.stringify(method.name)} => {`);
    out.push(`            let parsed = ${parseFn(method.params)}::<${method.params}>(value)?;`);
    out.push(`            bounds_${snakeType(method.params)}(&parsed)`);
    out.push("        }");
  }
  out.push(`        _ => Err("unknown method"),
    }
}

pub fn check_result(method: &str, value: &serde_json::Value) -> Result<(), &'static str> {
    match method {`);
  for (const method of methods) {
    if (!needsBounds(method.result)) {
      out.push(`        ${JSON.stringify(method.name)} => ${parseFn(method.result)}::<${method.result}>(value).map(drop),`);
      continue;
    }
    out.push(`        ${JSON.stringify(method.name)} => {`);
    out.push(`            let parsed = ${parseFn(method.result)}::<${method.result}>(value)?;`);
    out.push(`            bounds_${snakeType(method.result)}(&parsed)`);
    out.push("        }");
  }
  out.push(`        _ => Err("unknown method"),
    }
}

fn parse<T: serde::de::DeserializeOwned>(value: &serde_json::Value) -> Result<T, &'static str> {
    serde_json::from_value(value.clone()).map_err(|_| "contract violation")
}

fn object<T: serde::de::DeserializeOwned>(value: &serde_json::Value) -> Result<T, &'static str> {
    if !value.is_object() {
        return Err("contract violation");
    }
    parse(value)
}

fn array<T: serde::de::DeserializeOwned>(value: &serde_json::Value) -> Result<T, &'static str> {
    if !value.is_array() {
        return Err("contract violation");
    }
    parse(value)
}

fn bounded(value: &str, minimum: usize, maximum: usize) -> Result<(), &'static str> {
    // JSON Schema string lengths count code points, not UTF-16 units.
    let length = value.chars().count();
    if length < minimum || length > maximum {
        return Err("contract violation");
    }
    Ok(())
}

fn bounded_u32(value: u32, minimum: u32, maximum: u32) -> Result<(), &'static str> {
    if value < minimum || value > maximum {
        return Err("contract violation");
    }
    Ok(())
}`);

  for (const name of Object.keys(defs)) {
    if (!needsBounds(name)) continue;
    if (kind(name) === "array") {
      out.push(`\nfn bounds_${snakeType(name)}(value: &${name}) -> Result<(), &'static str> {`);
      out.push(`    for item in value {`);
      out.push(`        bounds_${snakeType(refName(defs[name].items.$ref))}(item)?;`);
      out.push("    }");
      out.push("    Ok(())\n}");
      continue;
    }
    if (kind(name) !== "object") continue;
    out.push(`\nfn bounds_${snakeType(name)}(value: &${name}) -> Result<(), &'static str> {`);
    for (const [key, prop] of Object.entries(defs[name].properties)) {
      const field = snake(key);
      const optional = !required(defs[name], key);
      if (prop.type === "string") {
        const { min, max } = strRange(prop);
        if (min === 0 && max === Number.POSITIVE_INFINITY) continue;
        const maxLiteral = max === Number.POSITIVE_INFINITY ? "usize::MAX" : max;
        if (optional) {
          out.push(`    if let Some(item) = &value.${field} {`);
          out.push(`        bounded(item, ${min}, ${maxLiteral})?;`);
          out.push("    }");
        } else {
          out.push(`    bounded(&value.${field}, ${min}, ${maxLiteral})?;`);
        }
      } else if (prop.type === "integer") {
        const { min, max } = range(prop);
        if (min === 0 && max === INT_MAX) continue;
        if (optional) {
          out.push(`    if let Some(item) = value.${field} {`);
          out.push(`        bounded_u32(item, ${min}, ${max})?;`);
          out.push("    }");
        } else {
          out.push(`    bounded_u32(value.${field}, ${min}, ${max})?;`);
        }
      } else if (prop.$ref && needsBounds(refName(prop.$ref))) {
        if (optional) {
          out.push(`    if let Some(item) = &value.${field} {`);
          out.push(`        bounds_${snakeType(refName(prop.$ref))}(item)?;`);
          out.push("    }");
        } else {
          out.push(`    bounds_${snakeType(refName(prop.$ref))}(&value.${field})?;`);
        }
      } else if (prop.type === "array" && prop.items.$ref && needsBounds(refName(prop.items.$ref))) {
        out.push(`    for item in &value.${field} {`);
        out.push(`        bounds_${snakeType(refName(prop.items.$ref))}(item)?;`);
        out.push("    }");
      }
    }
    out.push("    Ok(())\n}");
  }
  return `${out.join("\n")}\n`;
}

// ------------------------------------------------------------------------ C#

function csType(prop) {
  if (prop.$ref) return refName(prop.$ref);
  if (prop.type === "string") return "string";
  if (prop.type === "integer") return "uint";
  if (prop.type === "boolean") return "bool";
  if (prop.type === "array") return `IReadOnlyList<${csType(prop.items)}>`;
  throw new Error(`Unsupported property ${JSON.stringify(prop)}`);
}

function csBounds(name) {
  const def = defs[name];
  const parts = [];
  for (const [key, prop] of Object.entries(def.properties)) {
    const field = `value.${pascal(key)}`;
    const optional = !required(def, key);
    if (prop.type === "integer") {
      const { min, max } = range(prop);
      if (min > 0 && max < INT_MAX) parts.push(optional ? `${field} is null or (>= ${min} and <= ${max})` : `${field} >= ${min} && ${field} <= ${max}`);
      else if (min > 0) parts.push(optional ? `${field} is null or >= ${min}` : `${field} >= ${min}`);
      else if (max < INT_MAX) parts.push(optional ? `${field} is null or <= ${max}` : `${field} <= ${max}`);
    } else if (prop.type === "string") {
      const { min, max } = strRange(prop);
      const checks = [];
      if (min > 0) checks.push(`${field}.EnumerateRunes().Count() >= ${min}`);
      if (max !== Number.POSITIVE_INFINITY) checks.push(`${field}.EnumerateRunes().Count() <= ${max}`);
      if (checks.length === 0) continue;
      const check = checks.join(" && ");
      parts.push(optional ? `${field} is null || (${check})` : check);
    } else if (prop.$ref && needsBounds(refName(prop.$ref))) {
      parts.push(optional ? `${field} is null || Bounds${refName(prop.$ref)}(${field})` : `Bounds${refName(prop.$ref)}(${field})`);
    } else if (prop.type === "array" && prop.items.$ref && needsBounds(refName(prop.items.$ref))) {
      parts.push(`${field}.All(Bounds${refName(prop.items.$ref)})`);
    }
  }
  return parts.map((part) => `(${part})`).join(" && ");
}

function cs() {
  const out = [banner, "// <auto-generated/>", "#nullable enable", "using System.Text.Json;", "using System.Text.Json.Serialization;\n", "namespace MacroVix.Protocol;\n"];
  out.push(`public static class BridgeProtocol\n{\n    public const ushort Major = ${major};\n    public const ushort Minor = ${minor};\n}\n`);
  for (const name of Object.keys(defs)) {
    const def = defs[name];
    const k = kind(name);
    if (k === "enum") {
      out.push(`[JsonConverter(typeof(JsonStringEnumConverter<${name}>))]`);
      out.push(`public enum ${name}`);
      out.push("{");
      def.enum.forEach((value, index) => {
        out.push(`    [JsonStringEnumMemberName(${JSON.stringify(value)})]`);
        out.push(`    ${variant(value)}${index === def.enum.length - 1 ? "" : ","}`);
      });
      out.push("}\n");
    } else if (k === "object") {
      out.push("[JsonUnmappedMemberHandling(JsonUnmappedMemberHandling.Disallow)]");
      out.push(`public sealed record ${name}`);
      out.push("{");
      Object.entries(def.properties).forEach(([key, prop], index, all) => {
        const type = required(def, key) ? csType(prop) : `${csType(prop)}?`;
        out.push(`    [JsonPropertyName(${JSON.stringify(key)})]`);
        out.push(`    public ${required(def, key) ? "required " : ""}${type} ${pascal(key)} { get; init; }${index === all.length - 1 ? "" : "\n"}`);
      });
      out.push("}\n");
    } else if (k === "array") {
      out.push(`public sealed class ${name} : List<${csType(def.items)}>\n{\n}\n`);
    } else {
      throw new Error(`Unsupported top-level definition ${name}`);
    }
  }

  out.push(`public static class BridgeMethods
{
    private static readonly JsonSerializerOptions Json = new(JsonSerializerDefaults.Web)
    {
        UnmappedMemberHandling = JsonUnmappedMemberHandling.Disallow
    };

    public static bool IsKnown(string method) =>
        method is ${methods.map((method) => JSON.stringify(method.name)).join(" or ")};`);
  const mockOnly = methods.filter((method) => method.mockOnly);
  out.push(`    public static bool IsMockOnly(string method) =>
        method is ${mockOnly.map((method) => JSON.stringify(method.name)).join(" or ")};`);
  out.push(`\n    public static bool CheckParams(string method, JsonElement value, bool allowMockOnly = false)
    {
        if (!IsKnown(method) || (IsMockOnly(method) && !allowMockOnly)) return false;
        return method switch
        {`);
  for (const method of methods) {
    const bounds = needsBounds(method.params) ? `, Bounds${method.params}` : "";
    out.push(`            ${JSON.stringify(method.name)} => Try<${method.params}>(value${bounds}),`);
  }
  out.push(`            _ => false
        };
    }

    public static bool CheckResult(string method, JsonElement value)
    {
        return method switch
        {`);
  for (const method of methods) {
    const bounds = needsBounds(method.result) ? `, Bounds${method.result}` : "";
    out.push(`            ${JSON.stringify(method.name)} => Try<${method.result}>(value${bounds}),`);
  }
  out.push(`            _ => false
        };
    }

    private static bool Try<T>(JsonElement value, Func<T, bool>? bounds = null) where T : class
    {
        try
        {
            T? parsed = value.Deserialize<T>(Json);
            return parsed is not null && (bounds is null || bounds(parsed));
        }
        catch (JsonException)
        {
            return false;
        }
    }`);

  for (const name of Object.keys(defs)) {
    if (!needsBounds(name)) continue;
    if (kind(name) === "array") {
      out.push(`\n    private static bool Bounds${name}(${name} value) => value.All(Bounds${refName(defs[name].items.$ref)});`);
      continue;
    }
    if (kind(name) !== "object") continue;
    out.push(`\n    private static bool Bounds${name}(${name} value) => ${csBounds(name)};`);
  }
  out.push("}");
  return `${out.join("\n")}\n`;
}

const outputs = {
  "packages/protocol/src/bridge.generated.ts": ts(),
  "crates/protocol/src/bridge_generated.rs": rust(),
  "native/src/MacroVix.Protocol/BridgeMethods.Generated.cs": cs(),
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
