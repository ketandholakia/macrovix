import { mkdir, readFile, writeFile } from "node:fs/promises";

// One generator for the contracts below: `node tools/codegen/contract.mjs <name> [--check]`.
const CONTRACTS = {
  ai: { pascal: "Ai", strict: false },
  // `strict` makes Rust and C# check array limits and enum fields inside objects,
  // as TypeScript does. Turning it on for "ai" would change what they accept.
  package: { pascal: "Package", strict: true },
};
const contract = process.argv[2];
if (!Object.hasOwn(CONTRACTS, contract)) throw new Error(`Unknown contract ${contract}`);
const { pascal: Name, strict } = CONTRACTS[contract];
const UPPER = contract.toUpperCase();

const root = new URL("../../", import.meta.url);
const schema = JSON.parse(await readFile(new URL(`contracts/${contract}.schema.json`, root), "utf8"));
const defs = schema.$defs;
const types = schema["x-types"];
const { major, minor } = schema["x-protocol"];
const banner = `// Generated from contracts/${contract}.schema.json; run pnpm generate:${contract}.\n`;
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
const typedEnum = (def) => strict && def.enum !== undefined;
const limited = (prop) => strict && prop.type === "array" && (prop.minItems !== undefined || prop.maxItems !== undefined);
const items = (prop) => ({ min: prop.minItems ?? 0, max: prop.maxItems ?? INT_MAX });
const required = (def, key) => (def.required ?? []).includes(key);
const snake = (name) => name.replace(/[A-Z]/g, (letter) => `_${letter.toLowerCase()}`);
const snakeType = (name) => snake(name).replace(/^_/, "");
const pascal = (name) => name[0].toUpperCase() + name.slice(1);
const variant = (value) => value === value.toUpperCase()
  ? value[0].toUpperCase() + value.slice(1).toLowerCase()
  : pascal(value);
// Enum members may contain hyphens/dots; sanitize to a valid identifier in both
// languages while the serde/JsonStringEnumMemberName attributes keep the wire value.
const identifier = (value) => value
  .split(/[^A-Za-z0-9]+/)
  .filter((part) => part.length > 0)
  .map((part) => part[0].toUpperCase() + part.slice(1))
  .join("");
const parseFn = (name) => kind(name) === "array" ? "array" : "object";

for (const name of types) {
  const def = defs[name];
  if (!def) throw new Error(`x-types references missing definition ${name}`);
  // `tailCharset` is not a JSON Schema keyword, so a strict contract also states
  // it as a `pattern` for schema validators; the bindings use the charset.
  if (!strict && kind(name) === "string" && def.pattern) throw new Error("Regex validation is not portable; use length bounds and the portable prefix/tailCharset shape keywords only");
}

// Portable string-shape primitive: a fixed prefix plus a fixed allowed charset
// for the remainder. Both are plain loops in every generated language — no
// regex, no locale-dependent behavior.
const shapeOf = (s) => (s.prefix !== undefined || s.tailCharset !== undefined)
  ? { prefix: s.prefix ?? "", tailCharset: s.tailCharset ?? "" }
  : null;
const needsShape = (s) => shapeOf(s) !== null;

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
        return min > 0 || max !== Number.POSITIVE_INFINITY || needsShape(prop);
      }
      if (prop.$ref) {
        const refDef = defs[refName(prop.$ref)];
        if (refDef.type === "string") {
          const { min, max } = strRange(refDef);
          return min > 0 || max !== Number.POSITIVE_INFINITY || needsShape(refDef);
        }
        return needsBounds(refName(prop.$ref), new Set(seen));
      }
      if (limited(prop)) return true;
      if (prop.type === "array" && prop.items.$ref) return needsBounds(refName(prop.items.$ref), new Set(seen));
      return false;
    });
  }
  if (kind(name) === "array" && defs[name].items.$ref) return needsBounds(refName(defs[name].items.$ref), seen);
  if (kind(name) === "string") {
    const { min, max } = strRange(defs[name]);
    return min > 0 || max !== Number.POSITIVE_INFINITY || needsShape(defs[name]);
  }
  if (kind(name) === "integer") {
    // u64-backed defs (max beyond u32) must enforce the JSON Schema maximum because
    // TypeScript can only represent integers up to 2^53-1.
    const { min, max } = range(defs[name]);
    return min > 0 || max < Number.MAX_SAFE_INTEGER;
  }
  return false;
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
    const shape = shapeOf(prop);
    if (shape) {
      return `isShapedString(${access}, ${min}, ${max}, ${JSON.stringify(shape.prefix)}, ${JSON.stringify(shape.tailCharset)})`;
    }
    return `isStringLength(${access}, ${min}, ${max})`;
  }
  if (prop.type === "integer") {
    const { min, max } = range(prop);
    return `isIntegerIn(${access}, ${min}, ${max})`;
  }
  if (prop.type === "boolean") return `typeof ${access} === "boolean"`;
  if (prop.type === "array") {
    const { min, max } = items(prop);
    const count = limited(prop) ? ` && ${access}.length >= ${min} && ${access}.length <= ${max}` : "";
    return `Array.isArray(${access})${count} && ${access}.every(is${refName(prop.items.$ref)})`;
  }
  throw new Error(`Unsupported property ${JSON.stringify(prop)}`);
}

function ts() {
  const out = [banner, `export const ${UPPER}_PROTOCOL = { major: ${major}, minor: ${minor} } as const;\n`];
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
    } else if (k === "string") {
      const { min, max } = strRange(def);
      out.push(`export type ${name} = string;`);
      out.push(`export function is${name}(value: unknown): value is ${name} {`);
      out.push("  if (typeof value !== \"string\") return false;");
      out.push("  // JSON Schema string lengths count code points, not UTF-16 units.");
      out.push("  const length = [...value].length;");
      const shape = shapeOf(def);
      if (shape) {
        out.push(`  if (length < ${min} || length > ${max}) return false;`);
        out.push(`  if (!value.startsWith(${JSON.stringify(shape.prefix)})) return false;`);
        out.push(`  return [...value.slice(${JSON.stringify(shape.prefix)}.length)].every((character) => ${JSON.stringify(shape.tailCharset)}.includes(character));`);
      } else {
        out.push(`  return length >= ${min} && length <= ${max};`);
      }
      out.push("}\n");
    } else if (k === "integer") {
      const { min, max } = range(def);
      out.push(`export type ${name} = number;`);
      out.push(`export function is${name}(value: unknown): value is ${name} {`);
      out.push(`  return typeof value === "number" && Number.isInteger(value) && value >= ${min} && value <= ${max};`);
      out.push("}\n");
    } else {
      throw new Error(`Unsupported top-level definition ${name}`);
    }
  }
  out.push(`export const ${UPPER}_TYPES = [`);
  for (const name of types) out.push(`  ${JSON.stringify(name)},`);
  out.push(`] as const;

export type ${Name}Type = (typeof ${UPPER}_TYPES)[number];

export function isKnown${Name}Type(type: string): type is ${Name}Type {
  return (${UPPER}_TYPES as readonly string[]).includes(type);
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function isStringLength(value: unknown, minimum: number, maximum: number): value is string {
  if (typeof value !== "string") return false;
  // JSON Schema string lengths count code points, not UTF-16 units.
  const length = [...value].length;
  return length >= minimum && length <= maximum;
}

function isShapedString(
  value: unknown,
  minimum: number,
  maximum: number,
  prefix: string,
  tailCharset: string,
): boolean {
  if (!isStringLength(value, minimum, maximum)) return false;
  if (!value.startsWith(prefix)) return false;
  return [...value.slice(prefix.length)].every((character) => tailCharset.includes(character));
}

function isIntegerIn(value: unknown, minimum: number, maximum: number): boolean {
  return typeof value === "number" && Number.isInteger(value) && value >= minimum && value <= maximum;
}

export function check${Name}Value(type: ${Name}Type, value: unknown): boolean {
  switch (type) {`);
  for (const name of types) out.push(`    case ${JSON.stringify(name)}: return is${name}(value);`);
  out.push(`    default: return false;
  }
}`);
  return `${out.join("\n")}\n`;
}

// ---------------------------------------------------------------------- Rust

function rustType(prop) {
  if (prop.$ref) {
    const def = defs[refName(prop.$ref)];
    if (typedEnum(def)) return refName(prop.$ref);
    if (def.type === "string") return "String";
    if (def.type === "integer") return rustType(def);
    return refName(prop.$ref);
  }
  if (prop.type === "string") return "String";
  if (prop.type === "integer") {
    const { min, max } = range(prop);
    if (min >= 0 && max <= INT_MAX) return "u32";
    if (min >= 0) return "u64";
    return "i64";
  }
  if (prop.type === "boolean") return "bool";
  if (prop.type === "array") return `Vec<${rustType(prop.items)}>`;
  throw new Error(`Unsupported property ${JSON.stringify(prop)}`);
}

function rust() {
  const out = [banner, "use serde::{Deserialize, Serialize};\n"];
  out.push(`pub const ${UPPER}_PROTOCOL_MAJOR: u16 = ${major};`);
  out.push(`pub const ${UPPER}_PROTOCOL_MINOR: u16 = ${minor};\n`);
  for (const name of Object.keys(defs)) {
    const def = defs[name];
    const k = kind(name);
    if (k === "enum") {
      out.push("#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]");
      out.push(`pub enum ${name} {`);
      for (const value of def.enum) out.push(`    #[serde(rename = ${JSON.stringify(value)})]\n    ${identifier(value)},`);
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
    } else if (k === "string") {
      out.push(`pub type ${name} = String;\n`);
    } else if (k === "integer") {
      out.push(`pub type ${name} = ${rustType(def)};\n`);
    } else {
      throw new Error(`Unsupported top-level definition ${name}`);
    }
  }

  out.push(`pub const ${UPPER}_TYPES: &[&str] = &[`);
  for (const name of types) out.push(`    ${JSON.stringify(name)},`);
  out.push("];\n");
  out.push(`pub fn is_known_${contract}_type(type_: &str) -> bool {
    ${UPPER}_TYPES.contains(&type_)
}

pub fn check_${contract}_value(type_: &str, value: &serde_json::Value) -> Result<(), &'static str> {
    match type_ {`);
  for (const name of types) {
    if (kind(name) === "string") {
      const { min, max } = strRange(defs[name]);
      const maxLiteral = max === Number.POSITIVE_INFINITY ? "usize::MAX" : max;
      const shape = shapeOf(defs[name]) ?? { prefix: "", tailCharset: "" };
      out.push(`        ${JSON.stringify(name)} => parse::<String>(value)`);
      const args = [min, maxLiteral, JSON.stringify(shape.prefix), JSON.stringify(shape.tailCharset)];
      const call = `            .and_then(|parsed| shaped(&parsed, ${args.join(", ")}))`;
      // Wrap as rustfmt would, or `cargo fmt` makes the file drift.
      out.push(call.length > 100
        ? `            .and_then(|parsed| {\n                shaped(\n                    &parsed,\n${args.map((arg) => `                    ${arg},\n`).join("")}                )\n            })`
        : call);
      out.push("            .map(drop),");
      continue;
    }
    if (kind(name) === "integer") {
      const { min, max } = range(defs[name]);
      const fn = max <= INT_MAX && min >= 0 ? "bounded_u32" : "bounded_u64";
      const type = max <= INT_MAX && min >= 0 ? "u32" : "u64";
      out.push(`        ${JSON.stringify(name)} => parse::<${type}>(value)`);
      out.push(`            .and_then(|parsed| ${fn}(parsed, ${min}, ${max}))`);
      out.push("            .map(drop),");
      continue;
    }    if (!needsBounds(name) || kind(name) === "enum") {
      const parseKind = kind(name) === "enum" || kind(name) === "array" ? "parse" : "object";
      out.push(`        ${JSON.stringify(name)} => ${parseKind}::<${name}>(value).map(drop),`);
      continue;
    }
    out.push(`        ${JSON.stringify(name)} => {`);
    out.push(`            let parsed = ${parseFn(name)}::<${name}>(value)?;`);
    out.push(`            bounds_${snakeType(name)}(&parsed)`);
    out.push("        }");
  }
  // serde also reads a struct from an array, which the schema does not allow.
  const objectFn = strict
    ? `fn object<T: serde::de::DeserializeOwned + Serialize>(
    value: &serde_json::Value,
) -> Result<T, &'static str> {
    let parsed: T = parse(value)?;
    if serde_json::to_value(&parsed).ok().as_ref() != Some(value) {
        return Err("contract violation");
    }
    Ok(parsed)
}`
    : `fn object<T: serde::de::DeserializeOwned>(value: &serde_json::Value) -> Result<T, &'static str> {
    if !value.is_object() {
        return Err("contract violation");
    }
    parse(value)
}`;
  out.push(`        _ => Err("unknown workbench type"),
    }
}

fn parse<T: serde::de::DeserializeOwned>(value: &serde_json::Value) -> Result<T, &'static str> {
    serde_json::from_value(value.clone()).map_err(|_| "contract violation")
}

${objectFn}

fn bounded(value: &str, minimum: usize, maximum: usize) -> Result<(), &'static str> {
    // JSON Schema string lengths count code points, not UTF-16 units.
    let length = value.chars().count();
    if length < minimum || length > maximum {
        return Err("contract violation");
    }
    Ok(())
}

fn shaped(
    value: &str,
    minimum: usize,
    maximum: usize,
    prefix: &str,
    tail_charset: &str,
) -> Result<(), &'static str> {
    bounded(value, minimum, maximum)?;
    if !value.starts_with(prefix) {
        return Err("contract violation");
    }
    // An empty charset means "no constraint" (only used by unshaped strings).
    if !tail_charset.is_empty()
        && !value[prefix.len()..]
            .chars()
            .all(|character| tail_charset.contains(character))
    {
        return Err("contract violation");
    }
    Ok(())
}

#[allow(dead_code)]
fn bounded_u64(value: u64, minimum: u64, maximum: u64) -> Result<(), &'static str> {
    if value < minimum || value > maximum {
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

  if (Object.values(defs).some((def) => Object.values(def.properties ?? {}).some(limited))) {
    out.push(`
fn counted(length: usize, minimum: usize, maximum: usize) -> Result<(), &'static str> {
    if length < minimum || length > maximum {
        return Err("contract violation");
    }
    Ok(())
}`);
  }

  for (const name of Object.keys(defs)) {
    if (!needsBounds(name)) continue;
    if (kind(name) === "array") {
      const sig = `fn bounds_${snakeType(name)}(value: &${name}) -> Result<(), &'static str> {`;
    out.push(
      sig.length > 100
        ? `\nfn bounds_${snakeType(name)}(\n    value: &${name},\n) -> Result<(), &'static str> {`
        : `\n${sig}`,
    );
      out.push(`    for item in value {`);
      out.push(`        bounds_${snakeType(refName(defs[name].items.$ref))}(item)?;`);
      out.push("    }");
      out.push("    Ok(())\n}");
      continue;
    }
    if (kind(name) !== "object") continue;
    const sig = `fn bounds_${snakeType(name)}(value: &${name}) -> Result<(), &'static str> {`;
    out.push(
      sig.length > 100
        ? `\nfn bounds_${snakeType(name)}(\n    value: &${name},\n) -> Result<(), &'static str> {`
        : `\n${sig}`,
    );
    for (const [key, prop] of Object.entries(defs[name].properties)) {
      const field = snake(key);
      const optional = !required(defs[name], key);
      if (prop.type === "string") {
        const { min, max } = strRange(prop);
        if (min === 0 && max === Number.POSITIVE_INFINITY && !needsShape(prop)) continue;
        const maxLiteral = max === Number.POSITIVE_INFINITY ? "usize::MAX" : max;
        const shape = shapeOf(prop);
        const call = shape
          ? `shaped(&value.${field}, ${min}, ${maxLiteral}, ${JSON.stringify(shape.prefix)}, ${JSON.stringify(shape.tailCharset)})?;`
          : `bounded(&value.${field}, ${min}, ${maxLiteral})?;`;
        if (optional) {
          out.push("    if let Some(item) = &value." + field + " {");
          out.push("        " + call.replace("&value." + field, "item"));
          out.push("    }");
        } else {
          out.push("    " + call);
        }
      } else if (prop.type === "integer") {
        const { min, max } = range(prop);
        if (min === 0 && max === INT_MAX) continue;
        const fn = max <= INT_MAX && min >= 0 ? "bounded_u32" : "bounded_u64";
        if (optional) {
          out.push(`    if let Some(item) = value.${field} {`);
          out.push(`        ${fn}(item, ${min}, ${max})?;`);
          out.push("    }");
        } else {
          out.push(`    ${fn}(value.${field}, ${min}, ${max})?;`);
        }
      } else if (prop.$ref) {
        const refDef = defs[refName(prop.$ref)];
        if (refDef.type === "string") {
          const { min, max } = strRange(refDef);
          if (min === 0 && max === Number.POSITIVE_INFINITY && !needsShape(refDef)) continue;
          const maxLiteral = max === Number.POSITIVE_INFINITY ? "usize::MAX" : max;
          const shape = shapeOf(refDef);
          const call = shape
            ? `shaped(item, ${min}, ${maxLiteral}, ${JSON.stringify(shape.prefix)}, ${JSON.stringify(shape.tailCharset)})?;`
            : `bounded(item, ${min}, ${maxLiteral})?;`;
          if (optional) {
            out.push(`    if let Some(item) = &value.${field} {`);
            out.push(`        ${call}`);
            out.push("    }");
          } else {
            const line = `    ${call.replace("item", `&value.${field}`)}`;
            // Wrap as rustfmt would, or `cargo fmt` makes the file drift.
            // rustfmt breaks a call whose arguments exceed 60 columns.
            out.push(shape && line.trim().length - "shaped()?;".length > 60
              ? `    shaped(\n        &value.${field},\n        ${min},\n        ${maxLiteral},\n        ${JSON.stringify(shape.prefix)},\n        ${JSON.stringify(shape.tailCharset)},\n    )?;`
              : line);
          }
        } else if (refDef.type === "integer") {
          const { min, max } = range(refDef);
          // A declared maximum of 2^53-1 is a real bound (u64/ulong hold more),
          // so it must be enforced, never treated as unbounded.
          const fn = max <= INT_MAX && min >= 0 ? "bounded_u32" : "bounded_u64";
          if (optional) {
            out.push(`    if let Some(item) = value.${field} {`);
            out.push(`        ${fn}(item, ${min}, ${max})?;`);
            out.push("    }");
          } else {
            out.push(`    ${fn}(value.${field}, ${min}, ${max})?;`);
          }
        } else if (needsBounds(refName(prop.$ref))) {
          if (optional) {
            out.push(`    if let Some(item) = &value.${field} {`);
            out.push(`        bounds_${snakeType(refName(prop.$ref))}(item)?;`);
            out.push("    }");
          } else {
            out.push(`    bounds_${snakeType(refName(prop.$ref))}(&value.${field})?;`);
          }
        }
      } else if (prop.type === "array" && prop.items.$ref && (limited(prop) || needsBounds(refName(prop.items.$ref)))) {
        if (limited(prop)) {
          if (optional) throw new Error(`Bounded arrays must be required: ${name}.${key}`);
          const { min, max } = items(prop);
          out.push(`    counted(value.${field}.len(), ${min}, ${max})?;`);
          if (!needsBounds(refName(prop.items.$ref))) continue;
        }
        if (!required(defs[name], key)) {
          out.push(`    if let Some(items) = &value.${field} {`);
          out.push(`        for item in items {`);
          out.push(`            bounds_${snakeType(refName(prop.items.$ref))}(item)?;`);
          out.push("        }");
          out.push("    }");
        } else {
          out.push(`    for item in &value.${field} {`);
          out.push(`        bounds_${snakeType(refName(prop.items.$ref))}(item)?;`);
          out.push("    }");
        }
      }
    }
    out.push("    Ok(())\n}");
  }
  return `${out.join("\n")}\n`;
}

// ------------------------------------------------------------------------ C#

function csIntegerType(def) {
  const { min, max } = range(def);
  if (min >= 0 && max <= INT_MAX) return "uint";
  if (min >= 0) return "ulong";
  return "long";
}

function csType(prop) {
  if (prop.$ref) {
    const def = defs[refName(prop.$ref)];
    if (typedEnum(def)) return refName(prop.$ref);
    if (def.type === "string") return "string";
    if (def.type === "integer") return csIntegerType(def);
    return refName(prop.$ref);
  }
  if (prop.type === "string") return "string";
  if (prop.type === "integer") return csIntegerType(prop);
  if (prop.type === "boolean") return "bool";
  if (prop.type === "array") return `IReadOnlyList<${csType(prop.items)}>`;
  throw new Error(`Unsupported property ${JSON.stringify(prop)}`);
}

function csShapeHelper(prop, refDef, field, optional) {
  const s = shapeOf(refDef);
  if (!s) return null;
  const { min, max } = strRange(refDef);
  const maxLiteral = max === Number.POSITIVE_INFINITY ? "int.MaxValue" : max;
  const shapeCheck =
    `${field}.StartsWith(${JSON.stringify(s.prefix)}, System.StringComparison.Ordinal)` +
    ` && ${field}.Substring(${JSON.stringify(s.prefix)}.Length).All(character => ${JSON.stringify(s.tailCharset)}.Contains(character))`;
  const lengthCheck =
    `${field}.EnumerateRunes().Count() >= ${min}` +
    (max !== Number.POSITIVE_INFINITY ? ` && ${field}.EnumerateRunes().Count() <= ${maxLiteral}` : "");
  const check = `${lengthCheck} && ${shapeCheck}`;
  return optional ? `${field} is null || (${check})` : check;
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
      const shape = shapeOf(prop);
      if (shape) {
        checks.push(
          `${field}.StartsWith(${JSON.stringify(shape.prefix)}, System.StringComparison.Ordinal)` +
          ` && ${field}.Substring(${JSON.stringify(shape.prefix)}.Length).All(character => ${JSON.stringify(shape.tailCharset)}.Contains(character))`,
        );
      }
      if (checks.length === 0) continue;
      const check = checks.join(" && ");
      parts.push(optional ? `${field} is null || (${check})` : check);
    } else if (prop.$ref) {
      const refDef = defs[refName(prop.$ref)];
      if (refDef.type === "string") {
        const shapeCheck = csShapeHelper(prop, refDef, field, optional);
        if (shapeCheck !== null) {
          parts.push(shapeCheck);
          continue;
        }
        const { min, max } = strRange(refDef);
        const checks = [];
        if (min > 0) checks.push(`${field}.EnumerateRunes().Count() >= ${min}`);
        if (max !== Number.POSITIVE_INFINITY) checks.push(`${field}.EnumerateRunes().Count() <= ${max}`);
        if (checks.length === 0) continue;
        const check = checks.join(" && ");
        parts.push(optional ? `${field} is null || (${check})` : check);
      } else if (refDef.type === "integer") {
        const { min, max } = range(refDef);
        // A declared maximum of 2^53-1 is a real bound (ulong holds more), so
        // the upper bound is always emitted; min > 0 additionally pins the floor.
        if (min > 0) parts.push(optional ? `${field} is null or (>= ${min} and <= ${max})` : `${field} >= ${min} && ${field} <= ${max}`);
        else parts.push(optional ? `${field} is null or <= ${max}` : `${field} <= ${max}`);
      } else if (needsBounds(refName(prop.$ref))) {
        parts.push(optional ? `${field} is null || Bounds${refName(prop.$ref)}(${field})` : `Bounds${refName(prop.$ref)}(${field})`);
      }
    } else if (limited(prop)) {
      const { min, max } = items(prop);
      parts.push(`${field}.Count >= ${min} && ${field}.Count <= ${max}`);
      if (needsBounds(refName(prop.items.$ref))) parts.push(`${field}.All(Bounds${refName(prop.items.$ref)})`);
    } else if (prop.type === "array" && prop.items.$ref && needsBounds(refName(prop.items.$ref))) {
      const all = `${field}.All(Bounds${refName(prop.items.$ref)})`;
      parts.push(optional ? `${field} is null || ${all}` : all);
    }
  }
  return parts.map((part) => `(${part})`).join(" && ");
}

// The built-in string enum converter ignores case and accepts numbers.
function csExactEnum(name, values) {
  const read = values.map((value) => `        ${JSON.stringify(value)} => ${name}.${identifier(value)},`).join("\n");
  const write = values.map((value) => `        ${name}.${identifier(value)} => ${JSON.stringify(value)},`).join("\n");
  return `public sealed class ${name}Converter : JsonConverter<${name}>
{
    public override ${name} Read(ref Utf8JsonReader reader, Type type, JsonSerializerOptions options) =>
        (reader.TokenType == JsonTokenType.String ? reader.GetString() : null) switch
        {
${read.replace(/^/gm, "    ")}
            _ => throw new JsonException()
        };

    public override void Write(Utf8JsonWriter writer, ${name} value, JsonSerializerOptions options) =>
        writer.WriteStringValue(value switch
        {
${write.replace(/^/gm, "    ")}
            _ => throw new JsonException()
        });
}
`;
}

function cs() {
  const out = [banner, "// <auto-generated/>", "#nullable enable", "using System.Text.Json;", "using System.Text.Json.Serialization;\n", "namespace MacroVix.Protocol;\n"];
  out.push(`public static class ${Name}Protocol\n{\n    public const ushort Major = ${major};\n    public const ushort Minor = ${minor};\n}\n`);
  for (const name of Object.keys(defs)) {
    const def = defs[name];
    const k = kind(name);
    if (k === "enum") {
      out.push(`[JsonConverter(typeof(${strict ? `${name}Converter` : `JsonStringEnumConverter<${name}>`}))]`);
      out.push(`public enum ${name}`);
      out.push("{");
      def.enum.forEach((value, index) => {
        out.push(`    [JsonStringEnumMemberName(${JSON.stringify(value)})]`);
        out.push(`    ${identifier(value)}${index === def.enum.length - 1 ? "" : ","}`);
      });
      out.push("}\n");
      if (strict) out.push(csExactEnum(name, def.enum));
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
    } else if (k === "string") {
      // C# type alias for strings is a using directive; the tests use string directly.
    } else if (k === "integer") {
      // Integer type aliases are consumed through their bounds check in Check().
    } else {
      throw new Error(`Unsupported top-level definition ${name}`);
    }
  }

  out.push(`public static class ${Name}Types
{
    public static readonly string[] TypeNames = new[]
    {`);
  for (const name of types) out.push(`        ${JSON.stringify(name)},`);
  out.push(`    };

    public static bool IsKnown(string type) => TypeNames.Contains(type);

    public static bool Check(string type, JsonElement value)
    {
        return type switch
        {`);
  for (const name of types) {
    if (kind(name) === "string") {
      // string-typed defs (RelativePath etc.) have no C# record; check via bounds helper on a string.
      out.push(`            ${JSON.stringify(name)} => Check${name}(ref value),`);
      continue;
    }
    if (kind(name) === "integer") {
      // integer-typed defs have no C# record; check via a dedicated numeric helper.
      out.push(`            ${JSON.stringify(name)} => Check${name}(value),`);
      continue;
    }
    if (kind(name) === "enum") {
      // enum-typed defs check through their own attributed string conversion.
      out.push(`            ${JSON.stringify(name)} => Check${name}(value),`);
      continue;
    }
    const bounds = needsBounds(name) ? `, Bounds${name}` : "";
    out.push(`            ${JSON.stringify(name)} => Try<${name}>(value${bounds}),`);
  }
  out.push(`            _ => false
        };
    }

    private static readonly JsonSerializerOptions Json = new(JsonSerializerDefaults.Web)
    {
        UnmappedMemberHandling = System.Text.Json.Serialization.JsonUnmappedMemberHandling.Disallow
    };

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
    if (kind(name) !== "enum") continue;
    out.push(`\n    private static bool Check${name}(JsonElement value)
    {
        try
        {
            _ = value.Deserialize<${name}>();
            return true;
        }
        catch (JsonException)
        {
            return false;
        }
    }`);
  }

  for (const name of Object.keys(defs)) {
    if (kind(name) !== "string") continue;
    const { min, max } = strRange(defs[name]);
    const maxLiteral = max === Number.POSITIVE_INFINITY ? "int.MaxValue" : max;
    const shape = shapeOf(defs[name]);
    out.push(`\n    private static bool Check${name}(ref JsonElement value)
    {
        if (value.ValueKind != JsonValueKind.String) return false;
        var text = value.GetString()!;
        var length = text.EnumerateRunes().Count();
        if (length < ${min} || length > ${maxLiteral}) return false;`);
    if (shape) {
      out.push(`        if (!text.StartsWith(${JSON.stringify(shape.prefix)}, System.StringComparison.Ordinal)) return false;
        return text.Substring(${JSON.stringify(shape.prefix)}.Length).All(character => ${JSON.stringify(shape.tailCharset)}.Contains(character));`);
    } else {
      out.push("        return true;");
    }
    out.push("    }");
  }

  for (const name of Object.keys(defs)) {
    if (kind(name) !== "integer") continue;
    const { min, max } = range(defs[name]);
    const type = csIntegerType(defs[name]);
    const getter = type === "uint" ? "UInt32" : "UInt64";
    out.push(`\n    private static bool Check${name}(JsonElement value)
    {
        if (value.ValueKind != JsonValueKind.Number || !value.TryGet${getter}(out var number)) return false;
        return number >= ${min} && number <= ${max};
    }`);
  }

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
  [`packages/protocol/src/${contract}.generated.ts`]: ts(),
  [`crates/protocol/src/${contract}_generated.rs`]: rust(),
  [`native/src/MacroVix.Protocol/${Name}.Generated.cs`]: cs(),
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
