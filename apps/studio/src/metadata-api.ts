import { invoke } from "@tauri-apps/api/core";
import type { ApiMember, ApiType, ApiTypeKind, MemberInvocation } from "./api-browser";

export const DEFAULT_METADATA_PRODUCT_VERSION = "23.5.0.506";
let selectedProductVersion = DEFAULT_METADATA_PRODUCT_VERSION;

export function setMetadataProductVersion(version: string): void {
  if (/^\d+(?:\.\d+){1,3}$/.test(version) && version.length <= 32) {
    selectedProductVersion = version;
  }
}

export function getMetadataProductVersion(): string {
  return selectedProductVersion;
}
export type MetadataView = "types" | "members" | "type-detail";
export interface MetadataQueryRequest {
  productVersion: string;
  query: string;
  view: MetadataView;
  typeKind?: ApiTypeKind;
  memberKind?: MemberInvocation;
  selectedType?: string;
}
export interface ApiMemberHit {
  typeName: string;
  typeKind: ApiTypeKind;
  member: ApiMember;
}
export interface MetadataQueryResult {
  status: "available" | "missing" | "invalid" | "unsupported";
  match: "exact" | "fallback" | null;
  provenance: string;
  schemaVersion: number | null;
  contentHash: string | null;
  types: ApiType[];
  members: ApiMemberHit[];
  selectedType: ApiType | null;
  message: string | null;
}

/** The only production path to local API metadata; request has no path field. */
export function queryLocalMetadata(args: MetadataQueryRequest): Promise<MetadataQueryResult> {
  return invoke<MetadataQueryResult>("metadata_query", { args });
}

/** Conservative source-only inference for `object.Member`; never evaluates VBA. */
export function memberAccessAt(text: string, lineNumber: number, column: number): { receiver: string; member: string } | undefined {
  const line = text.split(/\r\n|\r|\n/)[lineNumber - 1] ?? "";
  const prefix = line.slice(0, column);
  const after = line.slice(column);
  const partial = /([A-Za-z_][A-Za-z0-9_]*)\s*\.\s*([A-Za-z_][A-Za-z0-9_]*)?$/.exec(prefix);
  if (partial?.[1]) {
    const remainder = /^[A-Za-z0-9_]*/.exec(after)?.[0] ?? "";
    return { receiver: partial[1], member: `${partial[2] ?? ""}${remainder}` };
  }
  const call = /([A-Za-z_][A-Za-z0-9_]*)\s*\.\s*([A-Za-z_][A-Za-z0-9_]*)\s*\([^()]*\s*$/.exec(prefix);
  return call?.[1] && call[2] ? { receiver: call[1], member: call[2] } : undefined;
}

/** Resolve only explicit `As Type` declarations from the current VBA buffer. */
export function declaredTypeOf(text: string, identifier: string): string | undefined {
  const escaped = identifier.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const declaration = new RegExp(
    `^\\s*(?:(?:Public|Private|Friend|Global|Dim|Static)\\s+)+(?:WithEvents\\s+)?(?:[^'\\r\\n]*?,\\s*)?${escaped}(?:\\s*\\([^)]*\\))?\\s+As\\s+([A-Za-z_][A-Za-z0-9_.]*)`,
    "i",
  );
  for (const sourceLine of text.split(/\r\n|\r|\n/)) {
    const line = sourceLine.replace(/'.*$/, "");
    const match = declaration.exec(line);
    if (match?.[1]) return match[1].split(".").at(-1);
  }
  return undefined;
}
