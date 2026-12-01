/** Pure frontend metadata views; all inputs come from the authorized Rust
 * metadata service, never from a path selected by the WebView. */
export type ApiTypeKind =
  | "coclass"
  | "dispatch-interface"
  | "enum"
  | "struct"
  | "alias";
export type MemberInvocation =
  | "func"
  | "property-get"
  | "property-put"
  | "property-put-ref";
export type DescriptorStatus = "available" | "unavailable";
export type TypeDescriptor =
  | { kind: "unavailable" }
  | { kind: "primitive" | "user-defined" | "unsupported"; value: string }
  | { kind: "array" | "pointer"; value: TypeDescriptor };
export interface ApiParameter {
  name: string | null;
  typeDescriptor: TypeDescriptor;
  direction: "in" | "out" | "in-out" | "unknown";
  optional: boolean | null;
}
export interface ApiMember {
  name: string;
  invocation: MemberInvocation;
  parameterCount: number;
  vtableSlot: number;
  descriptorStatus: DescriptorStatus;
  parameters: ApiParameter[];
  returnType: TypeDescriptor;
  accessorGroup: string | null;
}
export interface ApiEnumMember {
  name: string;
  value: string | null;
}
export interface ApiType {
  name: string;
  kind: ApiTypeKind;
  implements: string[];
  members: ApiMember[];
  enumMembers: ApiEnumMember[];
  defaultInterface: string | null;
  descriptorStatus: DescriptorStatus;
}
export interface ApiDataset {
  schemaVersion: number;
  identity: {
    productVersion: string;
    architecture: string;
    extraction: { method: string; documentationIncluded: false };
    typeLibraries: { guid: string; contentSha256: string }[];
  };
  truncated: boolean;
  types: ApiType[];
}
export type MetadataState =
  | { status: "available"; dataset: ApiDataset; match: "exact" | "fallback"; provenance: string }
  | { status: "missing"; instructions: string }
  | { status: "invalid"; message: string }
  | { status: "unsupported"; requestedVersion: string; provenance: string };

export const MAX_API_RESULTS = 100;

export function searchApiTypes(
  dataset: ApiDataset,
  query: string,
  kind?: ApiTypeKind,
): ApiType[] {
  const needle = query.trim().toLocaleLowerCase("en-US");
  return dataset.types
    .filter((type) => (!kind || type.kind === kind) && type.name.toLocaleLowerCase("en-US").includes(needle))
    .slice(0, MAX_API_RESULTS);
}

export function searchApiMembers(
  dataset: ApiDataset,
  query: string,
  invocation?: MemberInvocation,
  typeKind?: ApiTypeKind,
): { type: ApiType; member: ApiMember }[] {
  const needle = query.trim().toLocaleLowerCase("en-US");
  const results: { type: ApiType; member: ApiMember }[] = [];
  for (const type of dataset.types) {
    if (typeKind && type.kind !== typeKind) continue;
    for (const member of type.members) {
      if (invocation && invocation !== member.invocation) continue;
      if (!member.name.toLocaleLowerCase("en-US").includes(needle)) continue;
      results.push({ type, member });
      if (results.length === MAX_API_RESULTS) return results;
    }
  }
  return results;
}

export function formatTypeDescriptor(type: TypeDescriptor): string {
  switch (type.kind) {
    case "unavailable": return "Type information unavailable";
    case "array": return `${formatTypeDescriptor(type.value)}[]`;
    case "pointer": return `Pointer to ${formatTypeDescriptor(type.value)}`;
    case "unsupported": return `Unsupported descriptor (${type.value})`;
    default: return type.value;
  }
}

export function propertyAccessorGroups(members: ApiMember[]) {
  const groups = new Map<string, ApiMember[]>();
  for (const member of members) {
    const key = member.accessorGroup ?? `${member.name}:${member.invocation}`;
    groups.set(key, [...(groups.get(key) ?? []), member]);
  }
  return [...groups.entries()].sort(([left], [right]) => left.localeCompare(right, "en-US"));
}

/** Static inspection has no runtime-value member by design. */
export function staticInspection(
  type: ApiType | undefined,
  symbolName: string,
  declaredType: string | undefined,
  provenance: string,
  workspaceResolution: "resolved" | "ambiguous" | "unresolved",
) {
  if (workspaceResolution === "resolved" || workspaceResolution === "ambiguous") {
    return {
      symbolName,
      declaredType,
      resolution: workspaceResolution,
      type: undefined,
      provenance,
      runtimeInspection: false as const,
    };
  }
  return {
    symbolName,
    declaredType,
    resolution: type ? "resolved" as const : "unresolved" as const,
    type,
    provenance,
    runtimeInspection: false as const,
  };
}
