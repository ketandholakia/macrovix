// Generated from contracts/package.schema.json; run pnpm generate:package.

export const PACKAGE_PROTOCOL = { major: 1, minor: 0 } as const;

export type PackageIdentifier = string;
export function isPackageIdentifier(value: unknown): value is PackageIdentifier {
  if (typeof value !== "string") return false;
  // JSON Schema string lengths count code points, not UTF-16 units.
  const length = [...value].length;
  if (length < 1 || length > 64) return false;
  if (!value.startsWith("")) return false;
  return [...value.slice("".length)].every((character) => "abcdefghijklmnopqrstuvwxyz0123456789.-".includes(character));
}

export type PackageVersion = string;
export function isPackageVersion(value: unknown): value is PackageVersion {
  if (typeof value !== "string") return false;
  // JSON Schema string lengths count code points, not UTF-16 units.
  const length = [...value].length;
  if (length < 5 || length > 64) return false;
  if (!value.startsWith("")) return false;
  return [...value.slice("".length)].every((character) => "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789.-+".includes(character));
}

export type VersionRange = string;
export function isVersionRange(value: unknown): value is VersionRange {
  if (typeof value !== "string") return false;
  // JSON Schema string lengths count code points, not UTF-16 units.
  const length = [...value].length;
  if (length < 5 || length > 128) return false;
  if (!value.startsWith("")) return false;
  return [...value.slice("".length)].every((character) => "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789.-+<>=^~ ".includes(character));
}

export type ContentDigest = string;
export function isContentDigest(value: unknown): value is ContentDigest {
  if (typeof value !== "string") return false;
  // JSON Schema string lengths count code points, not UTF-16 units.
  const length = [...value].length;
  if (length < 64 || length > 64) return false;
  if (!value.startsWith("")) return false;
  return [...value.slice("".length)].every((character) => "0123456789abcdef".includes(character));
}

export type PackagePath = string;
export function isPackagePath(value: unknown): value is PackagePath {
  if (typeof value !== "string") return false;
  // JSON Schema string lengths count code points, not UTF-16 units.
  const length = [...value].length;
  return length >= 1 && length <= 240;
}

export type ContributionTitle = string;
export function isContributionTitle(value: unknown): value is ContributionTitle {
  if (typeof value !== "string") return false;
  // JSON Schema string lengths count code points, not UTF-16 units.
  const length = [...value].length;
  return length >= 1 && length <= 128;
}

export type PackageKind = "macro" | "library" | "template" | "extension" | "workflow" | "theme" | "metadata";
export function isPackageKind(value: unknown): value is PackageKind {
  return value === "macro" || value === "library" || value === "template" || value === "extension" || value === "workflow" || value === "theme" || value === "metadata";
}

export type PackagePermission = "workspace.read" | "workspace.write" | "document.read" | "document.write";
export function isPackagePermission(value: unknown): value is PackagePermission {
  return value === "workspace.read" || value === "workspace.write" || value === "document.read" || value === "document.write";
}

export interface PackageDependency {
  readonly id: PackageIdentifier;
  readonly range: VersionRange;
}
export function isPackageDependency(value: unknown): value is PackageDependency {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["id","range"].includes(key))) return false;
  if (!(isPackageIdentifier(value.id))) return false;
  if (!(isVersionRange(value.range))) return false;
  return true;
}

export interface PackageManifest {
  readonly schemaVersion: number;
  readonly id: PackageIdentifier;
  readonly version: PackageVersion;
  readonly kind: PackageKind;
  readonly engine: VersionRange;
  readonly dependencies: readonly PackageDependency[];
  readonly permissions: readonly PackagePermission[];
}
export function isPackageManifest(value: unknown): value is PackageManifest {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["schemaVersion","id","version","kind","engine","dependencies","permissions"].includes(key))) return false;
  if (!(isIntegerIn(value.schemaVersion, 1, 1))) return false;
  if (!(isPackageIdentifier(value.id))) return false;
  if (!(isPackageVersion(value.version))) return false;
  if (!(isPackageKind(value.kind))) return false;
  if (!(isVersionRange(value.engine))) return false;
  if (!(Array.isArray(value.dependencies) && value.dependencies.length >= 0 && value.dependencies.length <= 64 && value.dependencies.every(isPackageDependency))) return false;
  if (!(Array.isArray(value.permissions) && value.permissions.length >= 0 && value.permissions.length <= 4 && value.permissions.every(isPackagePermission))) return false;
  return true;
}

export interface PackageFile {
  readonly path: PackagePath;
  readonly sha256: ContentDigest;
  readonly size: number;
}
export function isPackageFile(value: unknown): value is PackageFile {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["path","sha256","size"].includes(key))) return false;
  if (!(isPackagePath(value.path))) return false;
  if (!(isContentDigest(value.sha256))) return false;
  if (!(isIntegerIn(value.size, 0, 67108864))) return false;
  return true;
}

export interface PackageChecksums {
  readonly schemaVersion: number;
  readonly files: readonly PackageFile[];
}
export function isPackageChecksums(value: unknown): value is PackageChecksums {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["schemaVersion","files"].includes(key))) return false;
  if (!(isIntegerIn(value.schemaVersion, 1, 1))) return false;
  if (!(Array.isArray(value.files) && value.files.length >= 1 && value.files.length <= 2000 && value.files.every(isPackageFile))) return false;
  return true;
}

export interface LockedPackage {
  readonly id: PackageIdentifier;
  readonly version: PackageVersion;
  readonly sha256: ContentDigest;
}
export function isLockedPackage(value: unknown): value is LockedPackage {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["id","version","sha256"].includes(key))) return false;
  if (!(isPackageIdentifier(value.id))) return false;
  if (!(isPackageVersion(value.version))) return false;
  if (!(isContentDigest(value.sha256))) return false;
  return true;
}

export interface PackageLockfile {
  readonly schemaVersion: number;
  readonly packages: readonly LockedPackage[];
}
export function isPackageLockfile(value: unknown): value is PackageLockfile {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["schemaVersion","packages"].includes(key))) return false;
  if (!(isIntegerIn(value.schemaVersion, 1, 1))) return false;
  if (!(Array.isArray(value.packages) && value.packages.length >= 0 && value.packages.length <= 256 && value.packages.every(isLockedPackage))) return false;
  return true;
}

export interface ExtensionEngines {
  readonly macrovix: VersionRange;
}
export function isExtensionEngines(value: unknown): value is ExtensionEngines {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["macrovix"].includes(key))) return false;
  if (!(isVersionRange(value.macrovix))) return false;
  return true;
}

export interface ExtensionContribution {
  readonly id: PackageIdentifier;
  readonly title: ContributionTitle;
  readonly path: PackagePath;
}
export function isExtensionContribution(value: unknown): value is ExtensionContribution {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["id","title","path"].includes(key))) return false;
  if (!(isPackageIdentifier(value.id))) return false;
  if (!(isContributionTitle(value.title))) return false;
  if (!(isPackagePath(value.path))) return false;
  return true;
}

export interface ExtensionContributions {
  readonly templates: readonly ExtensionContribution[];
  readonly snippets: readonly ExtensionContribution[];
  readonly themes: readonly ExtensionContribution[];
  readonly workflows: readonly ExtensionContribution[];
}
export function isExtensionContributions(value: unknown): value is ExtensionContributions {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["templates","snippets","themes","workflows"].includes(key))) return false;
  if (!(Array.isArray(value.templates) && value.templates.length >= 0 && value.templates.length <= 64 && value.templates.every(isExtensionContribution))) return false;
  if (!(Array.isArray(value.snippets) && value.snippets.length >= 0 && value.snippets.length <= 64 && value.snippets.every(isExtensionContribution))) return false;
  if (!(Array.isArray(value.themes) && value.themes.length >= 0 && value.themes.length <= 64 && value.themes.every(isExtensionContribution))) return false;
  if (!(Array.isArray(value.workflows) && value.workflows.length >= 0 && value.workflows.length <= 64 && value.workflows.every(isExtensionContribution))) return false;
  return true;
}

export interface ExtensionManifest {
  readonly schemaVersion: number;
  readonly id: PackageIdentifier;
  readonly version: PackageVersion;
  readonly engines: ExtensionEngines;
  readonly permissions: readonly PackagePermission[];
  readonly contributes: ExtensionContributions;
}
export function isExtensionManifest(value: unknown): value is ExtensionManifest {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["schemaVersion","id","version","engines","permissions","contributes"].includes(key))) return false;
  if (!(isIntegerIn(value.schemaVersion, 1, 1))) return false;
  if (!(isPackageIdentifier(value.id))) return false;
  if (!(isPackageVersion(value.version))) return false;
  if (!(isExtensionEngines(value.engines))) return false;
  if (!(Array.isArray(value.permissions) && value.permissions.length >= 0 && value.permissions.length <= 4 && value.permissions.every(isPackagePermission))) return false;
  if (!(isExtensionContributions(value.contributes))) return false;
  return true;
}

export type PublicKeyHex = string;
export function isPublicKeyHex(value: unknown): value is PublicKeyHex {
  if (typeof value !== "string") return false;
  // JSON Schema string lengths count code points, not UTF-16 units.
  const length = [...value].length;
  if (length < 64 || length > 64) return false;
  if (!value.startsWith("")) return false;
  return [...value.slice("".length)].every((character) => "0123456789abcdef".includes(character));
}

export type SignatureHex = string;
export function isSignatureHex(value: unknown): value is SignatureHex {
  if (typeof value !== "string") return false;
  // JSON Schema string lengths count code points, not UTF-16 units.
  const length = [...value].length;
  if (length < 128 || length > 128) return false;
  if (!value.startsWith("")) return false;
  return [...value.slice("".length)].every((character) => "0123456789abcdef".includes(character));
}

export type SignatureAlgorithm = "ed25519";
export function isSignatureAlgorithm(value: unknown): value is SignatureAlgorithm {
  return value === "ed25519";
}

export interface PackageSignature {
  readonly schemaVersion: number;
  readonly algorithm: SignatureAlgorithm;
  readonly publicKey: PublicKeyHex;
  readonly signature: SignatureHex;
}
export function isPackageSignature(value: unknown): value is PackageSignature {
  if (!isRecord(value)) return false;
  if (!Object.keys(value).every((key) => ["schemaVersion","algorithm","publicKey","signature"].includes(key))) return false;
  if (!(isIntegerIn(value.schemaVersion, 1, 1))) return false;
  if (!(isSignatureAlgorithm(value.algorithm))) return false;
  if (!(isPublicKeyHex(value.publicKey))) return false;
  if (!(isSignatureHex(value.signature))) return false;
  return true;
}

export const PACKAGE_TYPES = [
  "PackageIdentifier",
  "PackageVersion",
  "VersionRange",
  "ContentDigest",
  "PackagePath",
  "ContributionTitle",
  "PackageKind",
  "PackagePermission",
  "PackageDependency",
  "PackageManifest",
  "PackageFile",
  "PackageChecksums",
  "LockedPackage",
  "PackageLockfile",
  "ExtensionEngines",
  "ExtensionContribution",
  "ExtensionContributions",
  "ExtensionManifest",
  "PublicKeyHex",
  "SignatureHex",
  "SignatureAlgorithm",
  "PackageSignature",
] as const;

export type PackageType = (typeof PACKAGE_TYPES)[number];

export function isKnownPackageType(type: string): type is PackageType {
  return (PACKAGE_TYPES as readonly string[]).includes(type);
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

export function checkPackageValue(type: PackageType, value: unknown): boolean {
  switch (type) {
    case "PackageIdentifier": return isPackageIdentifier(value);
    case "PackageVersion": return isPackageVersion(value);
    case "VersionRange": return isVersionRange(value);
    case "ContentDigest": return isContentDigest(value);
    case "PackagePath": return isPackagePath(value);
    case "ContributionTitle": return isContributionTitle(value);
    case "PackageKind": return isPackageKind(value);
    case "PackagePermission": return isPackagePermission(value);
    case "PackageDependency": return isPackageDependency(value);
    case "PackageManifest": return isPackageManifest(value);
    case "PackageFile": return isPackageFile(value);
    case "PackageChecksums": return isPackageChecksums(value);
    case "LockedPackage": return isLockedPackage(value);
    case "PackageLockfile": return isPackageLockfile(value);
    case "ExtensionEngines": return isExtensionEngines(value);
    case "ExtensionContribution": return isExtensionContribution(value);
    case "ExtensionContributions": return isExtensionContributions(value);
    case "ExtensionManifest": return isExtensionManifest(value);
    case "PublicKeyHex": return isPublicKeyHex(value);
    case "SignatureHex": return isSignatureHex(value);
    case "SignatureAlgorithm": return isSignatureAlgorithm(value);
    case "PackageSignature": return isPackageSignature(value);
    default: return false;
  }
}
