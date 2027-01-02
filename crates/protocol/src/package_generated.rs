// Generated from contracts/package.schema.json; run pnpm generate:package.

use serde::{Deserialize, Serialize};

pub const PACKAGE_PROTOCOL_MAJOR: u16 = 1;
pub const PACKAGE_PROTOCOL_MINOR: u16 = 0;

pub type PackageIdentifier = String;

pub type PackageVersion = String;

pub type VersionRange = String;

pub type ContentDigest = String;

pub type PackagePath = String;

pub type ContributionTitle = String;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PackageKind {
    #[serde(rename = "macro")]
    Macro,
    #[serde(rename = "library")]
    Library,
    #[serde(rename = "template")]
    Template,
    #[serde(rename = "extension")]
    Extension,
    #[serde(rename = "workflow")]
    Workflow,
    #[serde(rename = "theme")]
    Theme,
    #[serde(rename = "metadata")]
    Metadata,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PackagePermission {
    #[serde(rename = "workspace.read")]
    WorkspaceRead,
    #[serde(rename = "workspace.write")]
    WorkspaceWrite,
    #[serde(rename = "document.read")]
    DocumentRead,
    #[serde(rename = "document.write")]
    DocumentWrite,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PackageDependency {
    pub id: String,
    pub range: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PackageManifest {
    pub schema_version: u32,
    pub id: String,
    pub version: String,
    pub kind: PackageKind,
    pub engine: String,
    pub dependencies: Vec<PackageDependency>,
    pub permissions: Vec<PackagePermission>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PackageFile {
    pub path: String,
    pub sha256: String,
    pub size: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PackageChecksums {
    pub schema_version: u32,
    pub files: Vec<PackageFile>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LockedPackage {
    pub id: String,
    pub version: String,
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PackageLockfile {
    pub schema_version: u32,
    pub packages: Vec<LockedPackage>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExtensionEngines {
    pub macrovix: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExtensionContribution {
    pub id: String,
    pub title: String,
    pub path: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExtensionContributions {
    pub templates: Vec<ExtensionContribution>,
    pub snippets: Vec<ExtensionContribution>,
    pub themes: Vec<ExtensionContribution>,
    pub workflows: Vec<ExtensionContribution>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExtensionManifest {
    pub schema_version: u32,
    pub id: String,
    pub version: String,
    pub engines: ExtensionEngines,
    pub permissions: Vec<PackagePermission>,
    pub contributes: ExtensionContributions,
}

pub type PublicKeyHex = String;

pub type SignatureHex = String;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SignatureAlgorithm {
    #[serde(rename = "ed25519")]
    Ed25519,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PackageSignature {
    pub schema_version: u32,
    pub algorithm: SignatureAlgorithm,
    pub public_key: String,
    pub signature: String,
}

pub const PACKAGE_TYPES: &[&str] = &[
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
];

pub fn is_known_package_type(type_: &str) -> bool {
    PACKAGE_TYPES.contains(&type_)
}

pub fn check_package_value(type_: &str, value: &serde_json::Value) -> Result<(), &'static str> {
    match type_ {
        "PackageIdentifier" => parse::<String>(value)
            .and_then(|parsed| shaped(&parsed, 1, 64, "", "abcdefghijklmnopqrstuvwxyz0123456789.-"))
            .map(drop),
        "PackageVersion" => parse::<String>(value)
            .and_then(|parsed| {
                shaped(
                    &parsed,
                    5,
                    64,
                    "",
                    "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789.-+",
                )
            })
            .map(drop),
        "VersionRange" => parse::<String>(value)
            .and_then(|parsed| {
                shaped(
                    &parsed,
                    5,
                    128,
                    "",
                    "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789.-+<>=^~ ",
                )
            })
            .map(drop),
        "ContentDigest" => parse::<String>(value)
            .and_then(|parsed| shaped(&parsed, 64, 64, "", "0123456789abcdef"))
            .map(drop),
        "PackagePath" => parse::<String>(value)
            .and_then(|parsed| shaped(&parsed, 1, 240, "", ""))
            .map(drop),
        "ContributionTitle" => parse::<String>(value)
            .and_then(|parsed| shaped(&parsed, 1, 128, "", ""))
            .map(drop),
        "PackageKind" => parse::<PackageKind>(value).map(drop),
        "PackagePermission" => parse::<PackagePermission>(value).map(drop),
        "PackageDependency" => {
            let parsed = object::<PackageDependency>(value)?;
            bounds_package_dependency(&parsed)
        }
        "PackageManifest" => {
            let parsed = object::<PackageManifest>(value)?;
            bounds_package_manifest(&parsed)
        }
        "PackageFile" => {
            let parsed = object::<PackageFile>(value)?;
            bounds_package_file(&parsed)
        }
        "PackageChecksums" => {
            let parsed = object::<PackageChecksums>(value)?;
            bounds_package_checksums(&parsed)
        }
        "LockedPackage" => {
            let parsed = object::<LockedPackage>(value)?;
            bounds_locked_package(&parsed)
        }
        "PackageLockfile" => {
            let parsed = object::<PackageLockfile>(value)?;
            bounds_package_lockfile(&parsed)
        }
        "ExtensionEngines" => {
            let parsed = object::<ExtensionEngines>(value)?;
            bounds_extension_engines(&parsed)
        }
        "ExtensionContribution" => {
            let parsed = object::<ExtensionContribution>(value)?;
            bounds_extension_contribution(&parsed)
        }
        "ExtensionContributions" => {
            let parsed = object::<ExtensionContributions>(value)?;
            bounds_extension_contributions(&parsed)
        }
        "ExtensionManifest" => {
            let parsed = object::<ExtensionManifest>(value)?;
            bounds_extension_manifest(&parsed)
        }
        "PublicKeyHex" => parse::<String>(value)
            .and_then(|parsed| shaped(&parsed, 64, 64, "", "0123456789abcdef"))
            .map(drop),
        "SignatureHex" => parse::<String>(value)
            .and_then(|parsed| shaped(&parsed, 128, 128, "", "0123456789abcdef"))
            .map(drop),
        "SignatureAlgorithm" => parse::<SignatureAlgorithm>(value).map(drop),
        "PackageSignature" => {
            let parsed = object::<PackageSignature>(value)?;
            bounds_package_signature(&parsed)
        }
        _ => Err("unknown workbench type"),
    }
}

fn parse<T: serde::de::DeserializeOwned>(value: &serde_json::Value) -> Result<T, &'static str> {
    serde_json::from_value(value.clone()).map_err(|_| "contract violation")
}

fn object<T: serde::de::DeserializeOwned + Serialize>(
    value: &serde_json::Value,
) -> Result<T, &'static str> {
    let parsed: T = parse(value)?;
    if serde_json::to_value(&parsed).ok().as_ref() != Some(value) {
        return Err("contract violation");
    }
    Ok(parsed)
}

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
}

fn counted(length: usize, minimum: usize, maximum: usize) -> Result<(), &'static str> {
    if length < minimum || length > maximum {
        return Err("contract violation");
    }
    Ok(())
}

fn bounds_package_dependency(value: &PackageDependency) -> Result<(), &'static str> {
    shaped(
        &value.id,
        1,
        64,
        "",
        "abcdefghijklmnopqrstuvwxyz0123456789.-",
    )?;
    shaped(
        &value.range,
        5,
        128,
        "",
        "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789.-+<>=^~ ",
    )?;
    Ok(())
}

fn bounds_package_manifest(value: &PackageManifest) -> Result<(), &'static str> {
    bounded_u32(value.schema_version, 1, 1)?;
    shaped(
        &value.id,
        1,
        64,
        "",
        "abcdefghijklmnopqrstuvwxyz0123456789.-",
    )?;
    shaped(
        &value.version,
        5,
        64,
        "",
        "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789.-+",
    )?;
    shaped(
        &value.engine,
        5,
        128,
        "",
        "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789.-+<>=^~ ",
    )?;
    counted(value.dependencies.len(), 0, 64)?;
    for item in &value.dependencies {
        bounds_package_dependency(item)?;
    }
    counted(value.permissions.len(), 0, 4)?;
    Ok(())
}

fn bounds_package_file(value: &PackageFile) -> Result<(), &'static str> {
    bounded(&value.path, 1, 240)?;
    shaped(&value.sha256, 64, 64, "", "0123456789abcdef")?;
    bounded_u32(value.size, 0, 67108864)?;
    Ok(())
}

fn bounds_package_checksums(value: &PackageChecksums) -> Result<(), &'static str> {
    bounded_u32(value.schema_version, 1, 1)?;
    counted(value.files.len(), 1, 2000)?;
    for item in &value.files {
        bounds_package_file(item)?;
    }
    Ok(())
}

fn bounds_locked_package(value: &LockedPackage) -> Result<(), &'static str> {
    shaped(
        &value.id,
        1,
        64,
        "",
        "abcdefghijklmnopqrstuvwxyz0123456789.-",
    )?;
    shaped(
        &value.version,
        5,
        64,
        "",
        "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789.-+",
    )?;
    shaped(&value.sha256, 64, 64, "", "0123456789abcdef")?;
    Ok(())
}

fn bounds_package_lockfile(value: &PackageLockfile) -> Result<(), &'static str> {
    bounded_u32(value.schema_version, 1, 1)?;
    counted(value.packages.len(), 0, 256)?;
    for item in &value.packages {
        bounds_locked_package(item)?;
    }
    Ok(())
}

fn bounds_extension_engines(value: &ExtensionEngines) -> Result<(), &'static str> {
    shaped(
        &value.macrovix,
        5,
        128,
        "",
        "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789.-+<>=^~ ",
    )?;
    Ok(())
}

fn bounds_extension_contribution(value: &ExtensionContribution) -> Result<(), &'static str> {
    shaped(
        &value.id,
        1,
        64,
        "",
        "abcdefghijklmnopqrstuvwxyz0123456789.-",
    )?;
    bounded(&value.title, 1, 128)?;
    bounded(&value.path, 1, 240)?;
    Ok(())
}

fn bounds_extension_contributions(value: &ExtensionContributions) -> Result<(), &'static str> {
    counted(value.templates.len(), 0, 64)?;
    for item in &value.templates {
        bounds_extension_contribution(item)?;
    }
    counted(value.snippets.len(), 0, 64)?;
    for item in &value.snippets {
        bounds_extension_contribution(item)?;
    }
    counted(value.themes.len(), 0, 64)?;
    for item in &value.themes {
        bounds_extension_contribution(item)?;
    }
    counted(value.workflows.len(), 0, 64)?;
    for item in &value.workflows {
        bounds_extension_contribution(item)?;
    }
    Ok(())
}

fn bounds_extension_manifest(value: &ExtensionManifest) -> Result<(), &'static str> {
    bounded_u32(value.schema_version, 1, 1)?;
    shaped(
        &value.id,
        1,
        64,
        "",
        "abcdefghijklmnopqrstuvwxyz0123456789.-",
    )?;
    shaped(
        &value.version,
        5,
        64,
        "",
        "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789.-+",
    )?;
    bounds_extension_engines(&value.engines)?;
    counted(value.permissions.len(), 0, 4)?;
    bounds_extension_contributions(&value.contributes)?;
    Ok(())
}

fn bounds_package_signature(value: &PackageSignature) -> Result<(), &'static str> {
    bounded_u32(value.schema_version, 1, 1)?;
    shaped(&value.public_key, 64, 64, "", "0123456789abcdef")?;
    shaped(&value.signature, 128, 128, "", "0123456789abcdef")?;
    Ok(())
}
