/**
 * Monaco language-provider integration (T3-07): diagnostics, completion,
 * hover and signature help over the authorized language commands.
 *
 * Design constraints honored here:
 * * the existing document model registry remains the single authority over
 *   document models — this module never creates source models; analysis input
 *   is the live unsaved buffer text of the registered model;
 * * documents displayed in multiple editor groups share one model and one
 *   marker owner, so there is no duplicate diagnostic ownership and no
 *   inconsistent analysis versions (markers are keyed by model URI and owner);
 * * every provider result is version-gated: a result produced for a buffer
 *   version older than the current model version is dropped;
 * * hover text is rendered as sanitized plain text — no HTML, no markdown
 *   structure from source files or metadata;
 * * providers are registered once per attached project and disposed on
 *   detach, following the existing editor lifecycle;
 * * language intelligence is fully offline: it never touches CorelDRAW.
 */
import * as monaco from "monaco-editor";
import { LanguageAdapter, ANALYZE_DEBOUNCE_MS } from "./language-api";
import {
  declaredTypeOf,
  getMetadataProductVersion,
  memberAccessAt,
  queryLocalMetadata,
} from "./metadata-api";
import { formatTypeDescriptor } from "./api-browser";
import type { DocumentModel } from "./editor";
import type { ModelRegistry } from "./editor";
import type { AnalyzeResult, Diagnostic, CompletionItem } from "../../../packages/protocol/src/language.generated";

/** Debounce exactly the approved value (re-exported for tests). */
export { ANALYZE_DEBOUNCE_MS };

/** Escape analysis text for plain-text hover presentation. */
export function sanitizeForHover(text: string): string {
  return text
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/[`*_~[\]#|]/g, " ");
}

function monacoSeverity(severity: string): monaco.MarkerSeverity {
  switch (severity) {
    case "error":
      return monaco.MarkerSeverity.Error;
    case "warning":
      return monaco.MarkerSeverity.Warning;
    case "information":
      return monaco.MarkerSeverity.Info;
    default:
      return monaco.MarkerSeverity.Hint;
  }
}

function monacoCompletionKind(kind: string): monaco.languages.CompletionItemKind {
  switch (kind) {
    case "procedure":
      return monaco.languages.CompletionItemKind.Function;
    case "variable":
    case "parameter":
      return monaco.languages.CompletionItemKind.Variable;
    case "constant":
      return monaco.languages.CompletionItemKind.Constant;
    case "property":
      return monaco.languages.CompletionItemKind.Property;
    case "type":
      return monaco.languages.CompletionItemKind.Class;
    case "event":
      return monaco.languages.CompletionItemKind.Event;
    case "module":
      return monaco.languages.CompletionItemKind.Module;
    default:
      return monaco.languages.CompletionItemKind.Keyword;
  }
}

function markersFrom(result: AnalyzeResult): monaco.editor.IMarkerData[] {
  return result.diagnostics.map((diagnostic: Diagnostic) => ({
    severity: monacoSeverity(diagnostic.severity),
    message: diagnostic.message,
    startLineNumber: diagnostic.span.startLine,
    // Contract columns are 0-based UTF-16; Monaco markers are 1-based.
    startColumn: diagnostic.span.startColumn + 1,
    endLineNumber: diagnostic.span.endLine,
    endColumn: diagnostic.span.endColumn + 1,
    source: "macrovix-vba",
  }));
}

async function staticMemberAt(
  model: monaco.editor.ITextModel,
  lineNumber: number,
  column: number,
) {
  const text = model.getValue();
  const access = memberAccessAt(text, lineNumber, column);
  if (!access) return undefined;
  const declaredType = declaredTypeOf(text, access.receiver);
  if (!declaredType) return undefined;
  const response = await queryLocalMetadata({
    productVersion: getMetadataProductVersion(),
    query: "",
    view: "type-detail",
    selectedType: declaredType,
  });
  if (response.status !== "available" || !response.selectedType) return undefined;
  const members = response.selectedType.members.filter(
    (member) => member.name.toLocaleLowerCase("en-US") === access.member.toLocaleLowerCase("en-US"),
  );
  return {
    type: response.selectedType,
    access,
    members,
    provenance: response.provenance,
    match: response.match,
  };
}

function metadataProvenanceLabel(match: "exact" | "fallback" | null): string {
  return match === "fallback" ? "same-family fallback static metadata" : "exact static metadata";
}

export class LanguageProviders {
  private readonly registry: ModelRegistry;
  private adapter?: LanguageAdapter | undefined;
  private registrations: monaco.IDisposable[] = [];
  private readonly markerOwner = "vba-language";
  /** Last scheduled buffer text per document: identical content is never
   * rescheduled, so multiple editor groups sharing a model do not queue
   * duplicate analysis requests. */
  private lastScheduled = new Map<string, string>();

  constructor(registry: ModelRegistry) {
    this.registry = registry;
  }

  /** Attach language intelligence to one project (workspace switch). */
  attachProject(projectId: string): void {
    this.detachProject();
    this.adapter = new LanguageAdapter(projectId);
    const adapter = this.adapter;
    this.registrations.push(
      monaco.languages.registerCompletionItemProvider("vba", {
        provideCompletionItems: async (model, position) => {
          const documentKey = this.documentKeyOf(model);
          if (!documentKey) return { suggestions: [] };
          const captured = model.getVersionId();
          const result = await adapter.complete(documentKey, {
            documentKey,
            bufferVersion: captured,
            line: position.lineNumber,
            column: position.column - 1,
            text: model.getValue(),
          }).catch(() => null);
          if (!result || model.isDisposed() || model.getVersionId() !== captured) {
            return { suggestions: [] };
          }
          const word = model.getWordUntilPosition(position);
          const range = {
            startLineNumber: position.lineNumber,
            endLineNumber: position.lineNumber,
            startColumn: word.startColumn,
            endColumn: word.endColumn,
          };
          let suggestions = result.items.map((item: CompletionItem) => ({
              label: item.label,
              kind: monacoCompletionKind(item.kind),
              ...(item.detail ? { detail: item.detail } : {}),
              insertText: item.insertText,
              range,
          }));
          const access = memberAccessAt(model.getValue(), position.lineNumber, position.column - 1);
          if (access && !access.member) {
            const inferredType = declaredTypeOf(model.getValue(), access.receiver);
            if (inferredType) {
              const metadata = await queryLocalMetadata({
                productVersion: getMetadataProductVersion(),
                query: "",
                view: "type-detail",
                selectedType: inferredType,
              }).catch(() => null);
              if (!model.isDisposed() && model.getVersionId() === captured
                && metadata?.status === "available" && metadata.selectedType) {
                const existing = new Set(suggestions.map((item) => String(item.label).toLocaleLowerCase("en-US")));
                suggestions = [
                  ...suggestions,
                  ...metadata.selectedType.members
                    .filter((member) => !existing.has(member.name.toLocaleLowerCase("en-US")))
                    .map((member) => ({
                      label: member.name,
                      kind: member.invocation.startsWith("property")
                        ? monaco.languages.CompletionItemKind.Property
                        : monaco.languages.CompletionItemKind.Method,
                      detail: `${member.invocation} · ${metadataProvenanceLabel(metadata.match)}`,
                      insertText: member.name,
                      range,
                    })),
                ];
              }
            }
          }
          return { suggestions };
        },
      }),
      monaco.languages.registerHoverProvider("vba", {
        provideHover: async (model, position) => {
          const documentKey = this.documentKeyOf(model);
          if (!documentKey) return null;
          const captured = model.getVersionId();
          const result = await adapter.hover(documentKey, {
            documentKey,
            bufferVersion: captured,
            line: position.lineNumber,
            column: position.column - 1,
            text: model.getValue(),
          }).catch(() => null);
          if (!result || model.isDisposed() || model.getVersionId() !== captured) {
            return null;
          }
          if (result.contents === "") {
            const metadata = await staticMemberAt(model, position.lineNumber, position.column - 1).catch(() => undefined);
            if (!metadata || model.isDisposed() || model.getVersionId() !== captured) return null;
            const member = metadata.members[0];
            if (!member) return null;
            const signature = `${metadata.type.name}.${member.name}(${member.parameters.map((parameter) =>
              `${parameter.optional ? "Optional " : ""}${parameter.name ?? "parameter"} As ${formatTypeDescriptor(parameter.typeDescriptor)}`,
            ).join(", ")}) As ${formatTypeDescriptor(member.returnType)}`;
            return {
              contents: [{
                value: sanitizeForHover(
                  `${signature}\n${metadataProvenanceLabel(metadata.match)}`,
                ),
              }],
            };
          }
          if (model.getVersionId() !== captured) return null;
          // Plain-text presentation only; source content can never inject HTML.
          return { contents: [{ value: sanitizeForHover(result.contents) }] };
        },
      }),
      monaco.languages.registerSignatureHelpProvider("vba", {
        signatureHelpTriggerCharacters: ["(", ","],
        provideSignatureHelp: async (model, position) => {
          const documentKey = this.documentKeyOf(model);
          if (!documentKey) return null;
          const captured = model.getVersionId();
          const result = await adapter.signature(documentKey, {
            documentKey,
            bufferVersion: captured,
            line: position.lineNumber,
            column: position.column - 1,
            text: model.getValue(),
          }).catch(() => null);
          if (!result || model.isDisposed() || model.getVersionId() !== captured) {
            return null;
          }
          if (result.signatures.length === 0) {
            const metadata = await staticMemberAt(model, position.lineNumber, position.column - 1).catch(() => undefined);
            if (!metadata || model.isDisposed() || model.getVersionId() !== captured || !metadata.members.length) return null;
            return {
              value: {
                activeSignature: 0,
                activeParameter: 0,
                signatures: metadata.members.map((member) => {
                  const parameters = member.parameters.map((parameter) => ({
                    label: `${parameter.optional ? "Optional " : ""}${parameter.name ?? "parameter"} As ${formatTypeDescriptor(parameter.typeDescriptor)}`,
                  }));
                  return {
                    label: `${metadata.type.name}.${member.name}(${parameters.map((parameter) => parameter.label).join(", ")}) As ${formatTypeDescriptor(member.returnType)} — ${metadataProvenanceLabel(metadata.match)}`,
                    parameters,
                  };
                }),
              },
              dispose: () => undefined,
            };
          }
          return {
            value: {
              activeSignature: result.activeSignature,
              activeParameter: result.activeParameter,
              signatures: result.signatures.map((signature) => ({
                label: signature.label,
                parameters: signature.parameters.map((parameter: { label: string }) => ({
                  label: parameter.label,
                })),
              })),
            },
            dispose: () => undefined,
          };
        },
      }),
    );
  }

  /** Detach from the current project: providers disposed, markers cleared,
   * adapter state forgotten (workspace switching can never leak symbols or
   * diagnostics between projects). */
  detachProject(): void {
    this.clearAllMarkers();
    for (const registration of this.registrations) registration.dispose();
    this.registrations = [];
    this.adapter?.forgetAll();
    this.adapter = undefined;
    this.lastScheduled.clear();
  }
  get isAttached(): boolean {
    return this.adapter !== undefined;
  }

  /**
   * Schedule a debounced analysis for a document's unsaved buffer. Identical
   * content is never rescheduled; markers are applied only when the result's
   * buffer version matches the model's current version at apply time.
   */
  scheduleAnalysis(docModel: DocumentModel): void {
    const adapter = this.adapter;
    if (!adapter) return;
    const text = docModel.model.getValue();
    if (this.lastScheduled.get(docModel.documentKey) === text) return;
    this.lastScheduled.set(docModel.documentKey, text);
    const scheduledVersion = docModel.model.getVersionId();
    adapter.scheduleAnalyze({
      documentKey: docModel.documentKey,
      bufferVersion: scheduledVersion,
      text,
    }, (result) => {
      const current = this.registry.get(docModel.documentKey);
      if (!current || current.model.isDisposed()) return;
      // Stale-result rejection: the result must match the model version that
      // was scheduled, otherwise a newer request owns the markers.
      if (current.model.getVersionId() !== scheduledVersion
        || result.bufferVersion !== scheduledVersion) {
        return;
      }
      monaco.editor.setModelMarkers(
        current.model,
        this.markerOwner,
        markersFrom(result),
      );
    });
  }

  /** Clear a document's markers and forget its language state (closure). */
  clearDocument(docModel: DocumentModel): void {
    if (!docModel.model.isDisposed()) {
      monaco.editor.setModelMarkers(docModel.model, this.markerOwner, []);
    }
    this.lastScheduled.delete(docModel.documentKey);
    this.adapter?.forget(docModel.documentKey);
  }

  /** Workspace symbol search through the project index. */
  async workspaceSymbols(query: string) {
    return this.adapter?.workspaceSymbols(query) ?? null;
  }

  async renameImpact(request: {
    relativePath: string;
    symbolName: string;
    declarationLine: number;
    declarationColumn: number;
    indexGeneration: number;
  }) {
    return this.adapter?.renameImpact(request) ?? null;
  }

  private clearAllMarkers(): void {
    for (const entry of this.registry.all()) {
      if (!entry.model.isDisposed()) {
        monaco.editor.setModelMarkers(entry.model, this.markerOwner, []);
      }
    }
  }

  private documentKeyOf(model: monaco.editor.ITextModel): string | undefined {
    for (const entry of this.registry.all()) {
      if (entry.model === model) return entry.documentKey;
    }
    return undefined;
  }
}
