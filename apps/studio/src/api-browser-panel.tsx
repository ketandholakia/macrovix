import { useState } from "react";
import {
  formatTypeDescriptor,
  type ApiType,
  type ApiTypeKind,
  type MetadataState,
  type MemberInvocation,
} from "./api-browser";
import {
  DEFAULT_METADATA_PRODUCT_VERSION,
  queryLocalMetadata,
  setMetadataProductVersion,
  type ApiMemberHit,
  type MetadataQueryResult,
} from "./metadata-api";

const TYPE_KINDS: ApiTypeKind[] = ["coclass", "dispatch-interface", "enum", "struct", "alias"];
const MEMBER_KINDS: MemberInvocation[] = ["func", "property-get", "property-put", "property-put-ref"];
export function ApiBrowserPanel({ state }: { state: MetadataState }) {
  const [version, setVersion] = useState(DEFAULT_METADATA_PRODUCT_VERSION);
  const [query, setQuery] = useState("");
  const [typeKind, setTypeKind] = useState("");
  const [memberKind, setMemberKind] = useState("");
  const [types, setTypes] = useState<ApiType[]>([]);
  const [members, setMembers] = useState<ApiMemberHit[]>([]);
  const [selected, setSelected] = useState<ApiType>();
  const [metadata, setMetadata] = useState<MetadataQueryResult>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  async function search() {
    setBusy(true);
    setError("");
    setSelected(undefined);
    try {
      const [typeResult, memberResult] = await Promise.all([
        queryLocalMetadata({
          productVersion: version,
          query,
          view: "types",
          ...(typeKind ? { typeKind: typeKind as ApiTypeKind } : {}),
        }),
        queryLocalMetadata({
          productVersion: version,
          query,
          view: "members",
          ...(typeKind ? { typeKind: typeKind as ApiTypeKind } : {}),
          ...(memberKind ? { memberKind: memberKind as MemberInvocation } : {}),
        }),
      ]);
      setMetadata(typeResult);
      setTypes(typeResult.types);
      setMembers(memberResult.members);
    } catch {
      setError("The local metadata query failed. No dataset path or native operation was used.");
      setTypes([]);
      setMembers([]);
    } finally {
      setBusy(false);
    }
  }

  async function inspect(typeName: string) {
    setError("");
    try {
      const result = await queryLocalMetadata({
        productVersion: version,
        query: "",
        view: "type-detail",
        selectedType: typeName,
      });
      setMetadata(result);
      setSelected(result.selectedType ?? undefined);
      if (!result.selectedType && result.status === "available") {
        setError("That type is not present in the selected local dataset.");
      }
    } catch {
      setError("Static type inspection could not be completed.");
    }
  }

  const status = metadata?.status ?? state.status;
  const provenance = metadata?.provenance ?? (state.status === "available" ? state.provenance : "");

  return (
    <section className="sidebar-section api-browser" aria-label="API Browser">
      <h3>API Browser</h3>
      <label>Target product version
        <input
          aria-label="API target version"
          value={version}
          maxLength={32}
          onChange={(event) => {
            const next = event.currentTarget.value;
            setVersion(next);
            setMetadataProductVersion(next);
          }}
        />
      </label>
      <div className="explorer-actions">
        <input
          aria-label="API search"
          value={query}
          maxLength={128}
          onChange={(event) => setQuery(event.currentTarget.value)}
          onKeyDown={(event) => { if (event.key === "Enter") void search(); }}
          placeholder="Search types and members"
        />
        <button onClick={() => void search()} disabled={busy || !version.trim()}>
          {busy ? "Searching…" : "Search local metadata"}
        </button>
      </div>
      <label>Type kind
        <select aria-label="API type kind" value={typeKind} onChange={(event) => setTypeKind(event.currentTarget.value)}>
          <option value="">All type kinds</option>
          {TYPE_KINDS.map((kind) => <option key={kind} value={kind}>{kind}</option>)}
        </select>
      </label>
      <label>Member kind
        <select aria-label="API member kind" value={memberKind} onChange={(event) => setMemberKind(event.currentTarget.value)}>
          <option value="">All member kinds</option>
          {MEMBER_KINDS.map((kind) => <option key={kind} value={kind}>{kind}</option>)}
        </select>
      </label>
      {busy && <p role="status">Searching the bounded local metadata store…</p>}
      {error && <p role="alert">{error}</p>}
      {status === "missing" && (
        <div role="status" className="metadata-state">
          <strong>Local API metadata not generated.</strong>
          <p>{metadata?.message ?? (state.status === "missing" ? state.instructions : "Generate a local dataset explicitly.")}</p>
          <p>The extractor is never launched by this command. Static browsing only; no live CorelDRAW access.</p>
        </div>
      )}
      {status === "invalid" && (
        <div role="alert" className="metadata-state">
          <strong>Local API metadata is invalid.</strong>
          <p>{metadata?.message ?? (state.status === "invalid" ? state.message : "Regenerate the local dataset explicitly.")}</p>
        </div>
      )}
      {status === "unsupported" && (
        <div role="status" className="metadata-state">
          <strong>Unsupported API version or schema: {version}</strong>
          <p>{provenance}</p>
          <p>No compatible members are inferred. Regenerate local metadata if its schema is unsupported.</p>
        </div>
      )}
      {status === "available" && metadata && (
        <>
          <p className="metadata-provenance" aria-label="Metadata provenance">
            {metadata.match === "fallback" ? "Same-family fallback · " : "Exact build · "}
            {metadata.provenance}
          </p>
          <p>{version} · schema {metadata.schemaVersion ?? "unknown"} · SHA-256 {metadata.contentHash?.slice(0, 12) ?? "unavailable"}…</p>
          <p>Static type-library metadata only. Not evidence of runtime qualification.</p>
          <h4>Types (max 100)</h4>
          <ul aria-label="API types">
            {types.map((type) => (
              <li key={`${type.kind}:${type.name}`}>
                <button className="tree-file" onClick={() => void inspect(type.name)}>
                  {type.kind} {type.name}
                </button>
              </li>
            ))}
            {types.length === 0 && <li>No matching types.</li>}
          </ul>
          <h4>Members (max 100)</h4>
          <ul aria-label="API members">
            {members.map(({ typeName, typeKind: kind, member }) => (
              <li key={`${typeName}:${member.name}:${member.invocation}:${member.vtableSlot}`}>
                <button className="tree-file" onClick={() => void inspect(typeName)}>
                  {typeName}.{member.name} — {member.invocation} · {kind}
                </button>
              </li>
            ))}
            {members.length === 0 && <li>No matching members.</li>}
          </ul>
          {selected && (
            <StaticTypeInspector
              type={selected}
              version={version}
              provenance={provenance}
              onInspect={(typeName) => void inspect(typeName)}
            />
          )}
        </>
      )}
    </section>
  );
}

export function StaticTypeInspector({
  type,
  version,
  provenance,
  onInspect,
}: {
  type: ApiType;
  version: string;
  provenance: string;
  onInspect: (typeName: string) => void;
}) {
  return (
    <section aria-label="Static Object Inspector" className="static-inspector">
      <h4>Static Object Inspector</h4>
      <p><strong>{type.name}</strong> · {type.kind}</p>
      <p>Symbol identity: {type.name}; declared/resolved type: {type.name}; resolution: resolved from static metadata.</p>
      <p>Static type metadata only — no runtime values, documents, shapes, layers, getters, or COM calls are inspected.</p>
      <p>Metadata version: {version}; resolution provenance: {provenance}.</p>
      <p>Type descriptor status: {type.descriptorStatus}</p>
      {(type.descriptorStatus === "unavailable"
        || type.members.some((member) => member.descriptorStatus === "unavailable")) && (
        <p>Some descriptor data was not extracted (as in legacy schema v1). Regenerate the local dataset with the current extractor for available descriptor details; no signatures are inferred.</p>
      )}
      {type.defaultInterface && (
        <p>Default interface: <button className="tree-file" onClick={() => onInspect(type.defaultInterface!)}>{type.defaultInterface}</button></p>
      )}
      {type.implements.length > 0 && (
        <p>Interfaces: {type.implements.map((name) => (
          <button key={name} className="tree-file" onClick={() => onInspect(name)}>{name}</button>
        ))}</p>
      )}
      {type.kind === "enum" && (
        <ul aria-label="API enumeration members">
          {type.enumMembers.map((entry) => (
            <li key={entry.name}>{entry.name} = {entry.value ?? "value unavailable"}</li>
          ))}
        </ul>
      )}
      {type.members.map((member) => (
        <article key={`${member.name}:${member.invocation}:${member.vtableSlot}`} className="api-member-group">
          <strong>{member.accessorGroup ?? member.name}</strong>
          <div>{member.invocation} · {member.descriptorStatus === "available" ? "descriptor available" : "descriptor unavailable"}</div>
          <div>Returns: {formatTypeDescriptor(member.returnType)}</div>
          <ul>
            {member.parameters.map((parameter, index) => (
              <li key={`${member.vtableSlot}:${index}`}>
                {parameter.name ?? `parameter ${index + 1}`} · {formatTypeDescriptor(parameter.typeDescriptor)}
                {" · "}{parameter.direction}
                {parameter.optional === true ? " · optional" : parameter.optional === false ? " · required" : " · optionality unavailable"}
              </li>
            ))}
            {member.parameters.length === 0 && member.parameterCount > 0 && (
              <li>Parameters unavailable ({member.parameterCount} reported)</li>
            )}
          </ul>
        </article>
      ))}
    </section>
  );
}
