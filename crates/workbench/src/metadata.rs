//! Version-selected, provenance-tagged CorelDRAW API metadata (T3-08/T3-09).
//!
//! Under the approved option A no derived dataset is shipped: the operator runs
//! the read-only, non-activating extractor
//! (`tools/compatibility-runner/Export-ApiMetadata.ps1`) against their own
//! qualified installation and the resulting canonical JSON is read from the
//! Studio's local metadata directory (`<app local data dir>/api-metadata`,
//! i.e. `%LOCALAPPDATA%\com.macrovix.studio\api-metadata` for the packaged app,
//! or `%MACROVIX_DATA_DIR%\api-metadata` in debug builds). Nothing here calls
//! COM, registers a type library, or makes a native claim: the store is pure
//! data plus policy, and a machine without a qualified dataset reports
//! `unsupported` while Studio stays fully usable.
//!
//! Determinism is a property of the data, not of the run: types and members are
//! held in a canonical order, serialization is stable, and the content hash
//! excludes the capture time so two extractions of the same installation agree.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Schema version of the local dataset format.
pub const METADATA_SCHEMA_VERSION: u32 = 2;
/// Previous T3-08 dataset schema; loaded through an explicit lossless
/// compatibility migration, with absent descriptors represented as unavailable.
pub const LEGACY_METADATA_SCHEMA_VERSION: u32 = 1;
/// A single dataset file larger than this is refused before parsing.
pub const MAX_DATASET_BYTES: u64 = 8 * 1024 * 1024;
/// Bound on published types per dataset.
pub const MAX_TYPES: usize = 4096;
/// Bound on members per published type.
pub const MAX_MEMBERS_PER_TYPE: usize = 512;
/// Bound on implementation types recorded per coclass.
pub const MAX_IMPLEMENTS: usize = 16;
/// Bound on any published name (type, member, library, interface).
pub const MAX_NAME_CHARS: usize = 255;
/// Bound on recorded type libraries per dataset.
pub const MAX_TYPE_LIBRARIES: usize = 16;
pub const MAX_DATASET_FILES: usize = 32;
/// Maximum nesting depth for pointer/array descriptors.
pub const MAX_DESCRIPTOR_DEPTH: usize = 16;
/// Maximum results from any one API Browser query.
pub const MAX_SEARCH_RESULTS: usize = 100;
/// The only accepted extraction provenance: a read-only type-library read.
pub const EXTRACTION_METHOD: &str = "read-only-typelib";
/// `IUnknown` slots every dual interface reports; never published as API.
pub const IUNKNOWN_MEMBERS: [&str; 7] = [
    "QueryInterface",
    "AddRef",
    "Release",
    "GetTypeInfoCount",
    "GetTypeInfo",
    "GetIDsOfNames",
    "Invoke",
];

/// Failure modes of the metadata store. Every variant is a refusal, never a
/// silent fallback: an unreadable or malformed dataset must not degrade into an
/// authoritative-looking empty API.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MetadataError {
    Io,
    TooLarge,
    Invalid(&'static str),
    UnsupportedSchemaVersion(u64),
}

impl MetadataError {
    /// Stable, path-free description (safe to surface in the UI or diagnostics).
    pub fn as_str(self) -> &'static str {
        match self {
            MetadataError::Io => "the API metadata directory could not be read",
            MetadataError::TooLarge => "the API metadata dataset exceeds the approved size bound",
            MetadataError::Invalid(reason) => reason,
            MetadataError::UnsupportedSchemaVersion(_) => {
                "the API metadata dataset uses an unsupported schema version"
            }
        }
    }
}

/// How a member is invoked, as recorded from the type library.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MemberInvocation {
    Func,
    PropertyGet,
    PropertyPut,
    PropertyPutRef,
}

/// The published kind of a type-library entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ApiTypeKind {
    Coclass,
    DispatchInterface,
    Enum,
    Struct,
    Alias,
}

impl ApiTypeKind {
    fn rank(self) -> u8 {
        match self {
            ApiTypeKind::Coclass => 0,
            ApiTypeKind::DispatchInterface => 1,
            ApiTypeKind::Enum => 2,
            ApiTypeKind::Struct => 3,
            ApiTypeKind::Alias => 4,
        }
    }
}

/// One published member. Documentation strings are never part of this model;
/// the extractor discards them and the parser refuses them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ApiMember {
    pub name: String,
    pub invocation: MemberInvocation,
    pub parameter_count: u32,
    pub vtable_slot: u32,
    /// `available` only when the type-library descriptor was present and
    /// decoded; otherwise the extractor records `unavailable`.
    #[serde(default)]
    pub descriptor_status: DescriptorStatus,
    #[serde(default)]
    pub parameters: Vec<ApiParameter>,
    #[serde(default)]
    pub return_type: TypeDescriptor,
    /// Shared name for the Get/Let/Set accessors of one VBA property.
    #[serde(default)]
    pub accessor_group: Option<String>,
}

/// Explicitly records the absence of type information. Never infer a type from
/// a method name or an interop wrapper.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DescriptorStatus {
    Available,
    #[default]
    Unavailable,
}

/// A COM type descriptor. `Unsupported` preserves information the decoder
/// intentionally does not model; no raw binary descriptor is exposed.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "kebab-case")]
pub enum TypeDescriptor {
    #[default]
    Unavailable,
    Primitive(String),
    UserDefined(String),
    Array(Box<TypeDescriptor>),
    Pointer(Box<TypeDescriptor>),
    Unsupported(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ParameterDirection {
    In,
    Out,
    InOut,
    #[default]
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ApiParameter {
    pub name: Option<String>,
    pub type_descriptor: TypeDescriptor,
    pub direction: ParameterDirection,
    pub optional: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EnumMember {
    pub name: String,
    /// Decimal representation of the original signed/unsigned integral value.
    pub value: Option<String>,
}

/// One published type (coclass, dual interface, enum, struct or alias).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ApiType {
    pub name: String,
    pub kind: ApiTypeKind,
    #[serde(default)]
    pub implements: Vec<String>,
    #[serde(default)]
    pub members: Vec<ApiMember>,
    #[serde(default)]
    pub enum_members: Vec<EnumMember>,
    /// `None` means the type library did not expose a default interface.
    #[serde(default)]
    pub default_interface: Option<String>,
    #[serde(default)]
    pub descriptor_status: DescriptorStatus,
}

/// Identity of one type library the dataset was extracted from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TypeLibraryIdentity {
    pub file_name: String,
    pub name: String,
    pub guid: String,
    pub version: String,
    pub sys_kind: String,
    pub type_count: u32,
    pub content_sha256: String,
}

/// How and when the dataset was captured. `documentation_included` is always
/// `false`; a dataset that claims otherwise is refused.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExtractionProvenance {
    pub method: String,
    pub probe: String,
    pub captured_utc: String,
    pub documentation_included: bool,
}

/// The build the dataset describes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DatasetIdentity {
    pub product_version: String,
    pub architecture: String,
    pub type_libraries: Vec<TypeLibraryIdentity>,
    pub extraction: ExtractionProvenance,
}

/// One canonical dataset.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ApiDataset {
    pub schema_version: u32,
    pub identity: DatasetIdentity,
    pub truncated: bool,
    pub types: Vec<ApiType>,
    /// SHA-256 over canonical serialized `types`, not over a self-referential
    /// whole-file representation. Missing only in legacy T3-08 schema v1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_hash: Option<String>,
}

/// How the returned dataset relates to the requested build.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MetadataSelection {
    /// The dataset was extracted from exactly this build.
    Exact,
    /// The dataset was extracted from another build in the same major/minor
    /// family. Always rendered as a fallback; never presented as exact.
    Fallback { requested_version: String },
}

/// A validated, canonical dataset with its selection provenance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectedMetadata {
    pub dataset: ApiDataset,
    pub selection: MetadataSelection,
    pub content_hash: String,
}

impl SelectedMetadata {
    /// Rendered provenance label, e.g. `recorded-evidence · 23.5.0.506` or
    /// `recorded-evidence · 23.5.0.506 (fallback for 23.5.2.700)`.
    pub fn provenance_label(&self) -> String {
        let qualified = &self.dataset.identity.product_version;
        match &self.selection {
            MetadataSelection::Exact => format!("recorded-evidence · {qualified}"),
            MetadataSelection::Fallback { requested_version } => {
                format!("recorded-evidence · {qualified} (fallback for {requested_version})")
            }
        }
    }
}

/// Result of a version lookup: a qualified dataset, or an explicit refusal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MetadataLookup {
    Selected(Box<SelectedMetadata>),
    Missing {
        requested_version: String,
    },
    /// No qualified dataset covers the requested build. The IDE reports this
    /// with provenance instead of inventing an API surface.
    Unsupported {
        requested_version: String,
    },
}

impl MetadataLookup {
    /// The provenance label for either outcome.
    pub fn provenance_label(&self) -> String {
        match self {
            MetadataLookup::Selected(selected) => selected.provenance_label(),
            MetadataLookup::Missing { requested_version } => {
                format!("missing · no local metadata for {requested_version}")
            }
            MetadataLookup::Unsupported { requested_version } => {
                format!("unsupported · no qualified metadata for {requested_version}")
            }
        }
    }

    pub fn dataset(&self) -> Option<&ApiDataset> {
        match self {
            MetadataLookup::Selected(selected) => Some(&selected.dataset),
            MetadataLookup::Missing { .. } => None,
            MetadataLookup::Unsupported { .. } => None,
        }
    }
}

/// Reads the local metadata directory (one JSON dataset per qualified build).
#[derive(Clone, Debug)]
pub struct MetadataStore {
    directory: PathBuf,
}

impl MetadataStore {
    pub fn new(directory: PathBuf) -> Self {
        Self { directory }
    }

    pub fn directory(&self) -> &Path {
        &self.directory
    }

    /// Load every dataset in the directory, validate it, and return the one that
    /// covers `product_version` exactly or as a same-family fallback.
    ///
    /// A malformed dataset is a hard error even when another dataset would have
    /// matched: a store that silently ignores broken input could present a
    /// stale surface as authoritative.
    pub fn load(&self, product_version: &str) -> Result<MetadataLookup, MetadataError> {
        let requested = parse_version(product_version).ok_or(MetadataError::Invalid(
            "the requested build has no valid version",
        ))?;
        validate_metadata_path(&self.directory)?;
        let entries = match std::fs::read_dir(&self.directory) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(MetadataLookup::Missing {
                    requested_version: product_version.to_string(),
                });
            }
            Err(_) => return Err(MetadataError::Io),
        };
        let directory_metadata =
            std::fs::symlink_metadata(&self.directory).map_err(|_| MetadataError::Io)?;
        if directory_metadata.file_type().is_symlink() || is_reparse_point(&directory_metadata) {
            return Err(MetadataError::Invalid(
                "the metadata directory uses an unsupported link or reparse point",
            ));
        }
        let mut datasets = Vec::new();
        for (index, entry) in entries.enumerate() {
            if index >= MAX_DATASET_FILES {
                return Err(MetadataError::Invalid(
                    "the metadata directory contains too many entries",
                ));
            }
            let entry = entry.map_err(|_| MetadataError::Io)?;
            let path = entry.path();
            let metadata = std::fs::symlink_metadata(&path).map_err(|_| MetadataError::Io)?;
            if metadata.file_type().is_symlink() || is_reparse_point(&metadata) {
                return Err(MetadataError::Invalid(
                    "the metadata directory contains an unsupported link or reparse point",
                ));
            }
            if !metadata.is_file()
                || !path
                    .extension()
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("json"))
            {
                continue;
            }
            let size = metadata.len();
            if size > MAX_DATASET_BYTES {
                return Err(MetadataError::TooLarge);
            }
            let raw = std::fs::read_to_string(&path).map_err(|_| MetadataError::Io)?;
            let mut parsed: ApiDataset = serde_json::from_str(&raw)
                .map_err(|_| MetadataError::Invalid("the dataset is not a valid metadata file"))?;
            parsed.normalize();
            // T3-08 schema v1 carried names/kinds/arities only. Its missing
            // descriptors are explicit `unavailable` defaults; migrate only
            // the version number and never guess missing information.
            if parsed.schema_version == LEGACY_METADATA_SCHEMA_VERSION {
                parsed.schema_version = METADATA_SCHEMA_VERSION;
                parsed.normalize();
                for type_ in &mut parsed.types {
                    for member in &mut type_.members {
                        if matches!(
                            member.invocation,
                            MemberInvocation::PropertyGet
                                | MemberInvocation::PropertyPut
                                | MemberInvocation::PropertyPutRef
                        ) && member.accessor_group.is_none()
                        {
                            member.accessor_group = Some(member.name.clone());
                        }
                    }
                }
                parsed.content_hash = Some(parsed.calculated_content_hash());
            }
            parsed.validate()?;
            datasets.push(parsed);
        }
        if datasets.is_empty() {
            return Ok(MetadataLookup::Missing {
                requested_version: product_version.to_string(),
            });
        }
        datasets.sort_by(|left, right| {
            left.identity
                .product_version
                .cmp(&right.identity.product_version)
                .then_with(|| left.content_hash.cmp(&right.content_hash))
        });
        // The dataset's own identity decides applicability; a file name is
        // never trusted as a version claim.
        let exact = datasets.iter().find(|dataset| {
            parse_version(&dataset.identity.product_version)
                .is_some_and(|version| version == requested)
        });
        if let Some(dataset) = exact {
            return Ok(MetadataLookup::Selected(selected(
                dataset.clone(),
                MetadataSelection::Exact,
            )));
        }
        let family = datasets
            .iter()
            .filter(|dataset| {
                parse_version(&dataset.identity.product_version)
                    .is_some_and(|version| version[0] == requested[0] && version[1] == requested[1])
            })
            .min_by_key(|dataset| {
                (
                    parse_version(&dataset.identity.product_version)
                        .map(|version| version_distance(version, requested))
                        .unwrap_or(u128::MAX),
                    dataset.identity.product_version.clone(),
                    dataset.content_hash.clone(),
                )
            });
        if let Some(dataset) = family {
            return Ok(MetadataLookup::Selected(selected(
                dataset.clone(),
                MetadataSelection::Fallback {
                    requested_version: product_version.to_string(),
                },
            )));
        }
        Ok(MetadataLookup::Unsupported {
            requested_version: product_version.to_string(),
        })
    }
}

fn selected(mut dataset: ApiDataset, selection: MetadataSelection) -> Box<SelectedMetadata> {
    dataset.normalize();
    let content_hash = dataset.content_hash();
    Box::new(SelectedMetadata {
        dataset,
        selection,
        content_hash,
    })
}

impl ApiDataset {
    /// Validate every structural, licensing and resource rule. Refusals are
    /// static strings so they can be rendered without leaking paths.
    pub fn validate(&self) -> Result<(), MetadataError> {
        if self.schema_version != METADATA_SCHEMA_VERSION {
            return Err(MetadataError::UnsupportedSchemaVersion(u64::from(
                self.schema_version,
            )));
        }
        let identity = &self.identity;
        if parse_version(&identity.product_version).is_none() {
            return Err(MetadataError::Invalid(
                "the dataset build version is invalid",
            ));
        }
        if identity.architecture.is_empty() || identity.architecture.len() > 32 {
            return Err(MetadataError::Invalid(
                "the dataset architecture is invalid",
            ));
        }
        if identity.type_libraries.is_empty() || identity.type_libraries.len() > MAX_TYPE_LIBRARIES
        {
            return Err(MetadataError::Invalid(
                "the dataset must record its source type libraries",
            ));
        }
        for library in &identity.type_libraries {
            if !is_published_name(&library.file_name) || !is_published_name(&library.name) {
                return Err(MetadataError::Invalid(
                    "a type-library identity is not a valid name",
                ));
            }
            if library.guid.is_empty()
                || library.guid.len() > 64
                || !library
                    .guid
                    .chars()
                    .all(|character| character.is_ascii_hexdigit() || character == '-')
            {
                return Err(MetadataError::Invalid("a type-library GUID is invalid"));
            }
            if parse_version(&library.version).is_none() {
                return Err(MetadataError::Invalid("a type-library version is invalid"));
            }
            if !is_published_name(&library.sys_kind) {
                return Err(MetadataError::Invalid(
                    "a type-library system kind is invalid",
                ));
            }
            if !is_sha256_hex(&library.content_sha256) {
                return Err(MetadataError::Invalid(
                    "a type-library fingerprint is not a SHA-256 digest",
                ));
            }
        }
        let extraction = &identity.extraction;
        if extraction.method != EXTRACTION_METHOD {
            return Err(MetadataError::Invalid(
                "the dataset provenance is not a read-only type-library extraction",
            ));
        }
        if !is_published_name(&extraction.probe) || extraction.probe.len() > 128 {
            return Err(MetadataError::Invalid(
                "the dataset probe identity is invalid",
            ));
        }
        if extraction.captured_utc.len() > 40 || has_control_characters(&extraction.captured_utc) {
            return Err(MetadataError::Invalid(
                "the dataset capture time is invalid",
            ));
        }
        if extraction.documentation_included {
            return Err(MetadataError::Invalid(
                "documentation strings are never part of the dataset",
            ));
        }
        if self.types.is_empty() {
            return Err(MetadataError::Invalid("the dataset publishes no types"));
        }
        if self.types.len() > MAX_TYPES {
            return Err(MetadataError::Invalid(
                "the dataset publishes more types than the approved bound",
            ));
        }
        if let Some(content_hash) = &self.content_hash {
            if !is_sha256_hex(content_hash) || *content_hash != self.calculated_content_hash() {
                return Err(MetadataError::Invalid(
                    "the dataset content fingerprint does not match its canonical contents",
                ));
            }
        } else if self.schema_version >= METADATA_SCHEMA_VERSION {
            return Err(MetadataError::Invalid(
                "the dataset has no canonical content fingerprint",
            ));
        }
        let mut seen_types: Vec<String> = Vec::with_capacity(self.types.len());
        for type_ in &self.types {
            if !is_published_name(&type_.name) {
                return Err(MetadataError::Invalid("a published type name is invalid"));
            }
            let folded = type_.name.to_ascii_lowercase();
            if seen_types.contains(&folded) {
                return Err(MetadataError::Invalid(
                    "the dataset publishes a duplicate type name",
                ));
            }
            seen_types.push(folded);
            if type_.implements.len() > MAX_IMPLEMENTS {
                return Err(MetadataError::Invalid(
                    "a type records more interfaces than the approved bound",
                ));
            }
            if let Some(default_interface) = &type_.default_interface
                && !is_published_name(default_interface)
            {
                return Err(MetadataError::Invalid(
                    "a default interface name is invalid",
                ));
            }
            for interface in &type_.implements {
                if !is_published_name(interface) {
                    return Err(MetadataError::Invalid(
                        "a published interface name is invalid",
                    ));
                }
            }
            if type_.default_interface.as_ref().is_some_and(|default| {
                !type_
                    .implements
                    .iter()
                    .any(|implemented| implemented.eq_ignore_ascii_case(default))
            }) {
                return Err(MetadataError::Invalid(
                    "a type default interface is absent from its implementation list",
                ));
            }
            if type_.kind == ApiTypeKind::Coclass
                && type_.members.is_empty()
                && type_.implements.is_empty()
            {
                return Err(MetadataError::Invalid(
                    "a coclass must resolve to a default interface",
                ));
            }
            if type_.members.len() > MAX_MEMBERS_PER_TYPE {
                return Err(MetadataError::Invalid(
                    "a type publishes more members than the approved bound",
                ));
            }
            let mut seen_members: Vec<&ApiMember> = Vec::with_capacity(type_.members.len());
            for member in &type_.members {
                if !is_published_name(&member.name) {
                    return Err(MetadataError::Invalid("a published member name is invalid"));
                }
                if IUNKNOWN_MEMBERS.contains(&member.name.as_str()) {
                    return Err(MetadataError::Invalid(
                        "IUnknown slots are never published as API members",
                    ));
                }
                if member.parameter_count > 64 || member.vtable_slot > 4096 {
                    return Err(MetadataError::Invalid(
                        "a published member exceeds the approved bounds",
                    ));
                }
                if member.parameters.len() > 64
                    || (!member.parameters.is_empty()
                        && member.parameters.len() != member.parameter_count as usize)
                {
                    return Err(MetadataError::Invalid(
                        "a member parameter descriptor count is inconsistent",
                    ));
                }
                for parameter in &member.parameters {
                    if parameter
                        .name
                        .as_deref()
                        .is_some_and(|name| !is_published_name(name))
                    {
                        return Err(MetadataError::Invalid("a parameter name is invalid"));
                    }
                    if !valid_type_descriptor(&parameter.type_descriptor, 0) {
                        return Err(MetadataError::Invalid(
                            "a parameter type descriptor exceeds the approved bounds",
                        ));
                    }
                }
                if !valid_type_descriptor(&member.return_type, 0) {
                    return Err(MetadataError::Invalid(
                        "a return type descriptor exceeds the approved bounds",
                    ));
                }
                if member
                    .accessor_group
                    .as_deref()
                    .is_some_and(|name| !is_published_name(name))
                {
                    return Err(MetadataError::Invalid(
                        "a property accessor group name is invalid",
                    ));
                }
                let duplicate = seen_members.iter().any(|previous| {
                    previous.name.eq_ignore_ascii_case(&member.name)
                        && previous.invocation == member.invocation
                        && previous.vtable_slot == member.vtable_slot
                });
                if duplicate {
                    return Err(MetadataError::Invalid(
                        "a type publishes a duplicate member name",
                    ));
                }
                seen_members.push(member);
            }
            for enum_member in &type_.enum_members {
                if !is_published_name(&enum_member.name)
                    || enum_member.value.as_deref().is_some_and(|value| {
                        value.is_empty() || value.len() > 64 || value.parse::<i128>().is_err()
                    })
                {
                    return Err(MetadataError::Invalid(
                        "an enumeration member descriptor is invalid",
                    ));
                }
            }
        }
        Ok(())
    }

    /// Put types and members in their canonical order. Idempotent.
    pub fn normalize(&mut self) {
        self.types.sort_by(|left, right| {
            left.kind
                .rank()
                .cmp(&right.kind.rank())
                .then_with(|| {
                    left.name
                        .to_ascii_uppercase()
                        .cmp(&right.name.to_ascii_uppercase())
                })
                .then_with(|| left.name.cmp(&right.name))
        });
        for type_ in &mut self.types {
            type_.enum_members.sort_by(|left, right| {
                left.name
                    .to_ascii_uppercase()
                    .cmp(&right.name.to_ascii_uppercase())
                    .then_with(|| left.name.cmp(&right.name))
            });
            type_.members.sort_by(|left, right| {
                left.vtable_slot.cmp(&right.vtable_slot).then_with(|| {
                    left.name
                        .to_ascii_uppercase()
                        .cmp(&right.name.to_ascii_uppercase())
                        .then_with(|| left.name.cmp(&right.name))
                })
            });
        }
    }

    /// Stable canonical serialization: pretty JSON, `\n` newlines, one trailing
    /// newline. Field order is the model order, so equal data is equal bytes.
    pub fn canonical_json(&self) -> String {
        let mut text = serde_json::to_string_pretty(self).unwrap_or_default();
        text.push('\n');
        text
    }

    /// SHA-256 over the canonical content with the capture time removed, so two
    /// extractions of the same installation produce the same fingerprint.
    pub fn content_hash(&self) -> String {
        let mut comparable = self.clone();
        comparable.normalize();
        comparable.calculated_content_hash()
    }

    fn calculated_content_hash(&self) -> String {
        let mut comparable = self.clone();
        comparable.content_hash = None;
        crate::sha256_hex(&serde_json::to_vec(&comparable.types).unwrap_or_default())
    }
}

/// Bounded, deterministic search options used by the API Browser.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MetadataSearch {
    pub query: String,
    pub type_kind: Option<ApiTypeKind>,
    pub member_invocation: Option<MemberInvocation>,
}

/// A type/member pair returned by bounded member search.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MetadataMemberHit {
    pub type_name: String,
    pub type_kind: ApiTypeKind,
    pub member: ApiMember,
}

impl ApiDataset {
    /// Search types by case-insensitive substring. Results always follow
    /// canonical dataset order and are capped at `MAX_SEARCH_RESULTS`.
    pub fn search_types(&self, search: &MetadataSearch) -> Vec<&ApiType> {
        let folded = search.query.to_ascii_lowercase();
        self.types
            .iter()
            .filter(|type_| search.type_kind.is_none_or(|kind| kind == type_.kind))
            .filter(|type_| type_.name.to_ascii_lowercase().contains(&folded))
            .take(MAX_SEARCH_RESULTS)
            .collect()
    }

    /// Search members by name and optional kind, in canonical type/member
    /// order. This is static metadata only, never runtime object inspection.
    pub fn search_members(&self, search: &MetadataSearch) -> Vec<MetadataMemberHit> {
        let folded = search.query.to_ascii_lowercase();
        self.types
            .iter()
            .filter(|type_| search.type_kind.is_none_or(|kind| kind == type_.kind))
            .flat_map(|type_| {
                type_
                    .members
                    .iter()
                    .filter(|member| {
                        search
                            .member_invocation
                            .is_none_or(|kind| kind == member.invocation)
                            && member.name.to_ascii_lowercase().contains(&folded)
                    })
                    .map(move |member| MetadataMemberHit {
                        type_name: type_.name.clone(),
                        type_kind: type_.kind,
                        member: member.clone(),
                    })
            })
            .take(MAX_SEARCH_RESULTS)
            .collect()
    }

    /// Resolve one type for the static inspector; refuses ambiguous duplicate
    /// type names through dataset validation and never returns live values.
    pub fn find_type(&self, name: &str) -> Option<&ApiType> {
        self.types
            .iter()
            .find(|type_| type_.name.eq_ignore_ascii_case(name))
    }

    /// Resolve a member in one type. Property accessors remain separate entries
    /// but share their `accessor_group` identity, allowing the inspector to
    /// display Get/Let/Set as one logical static property.
    pub fn find_members(&self, type_name: &str, member_name: &str) -> Vec<&ApiMember> {
        self.find_type(type_name)
            .map(|type_| {
                type_
                    .members
                    .iter()
                    .filter(|member| member.name.eq_ignore_ascii_case(member_name))
                    .collect()
            })
            .unwrap_or_default()
    }
}

/// Static symbol-inspection result. There is deliberately no value field:
/// runtime CorelDRAW objects are neither available nor inspected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StaticSymbolInspection {
    pub symbol_name: String,
    pub declared_type: Option<String>,
    pub resolution: StaticResolution,
    pub api_type: Option<ApiType>,
    pub provenance: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StaticResolution {
    Resolved,
    Ambiguous,
    Unresolved,
    UnsupportedMetadata,
}

/// Resolve a VBA declaration against metadata without overriding the caller's
/// workspace resolution. A local/module/workspace declaration wins; metadata
/// is only consulted when the workspace resolver reports Unresolved.
pub fn inspect_static_type(
    lookup: &MetadataLookup,
    symbol_name: &str,
    declared_type: Option<&str>,
    workspace_resolution: StaticResolution,
) -> StaticSymbolInspection {
    let type_name = declared_type.unwrap_or(symbol_name);
    let (resolution, api_type) = match workspace_resolution {
        StaticResolution::Resolved => (StaticResolution::Resolved, None),
        StaticResolution::Ambiguous => (StaticResolution::Ambiguous, None),
        StaticResolution::Unresolved => match lookup.dataset() {
            Some(dataset) => match dataset.find_type(type_name) {
                Some(type_) => (StaticResolution::Resolved, Some(type_.clone())),
                None => (StaticResolution::Unresolved, None),
            },
            None => (StaticResolution::UnsupportedMetadata, None),
        },
        StaticResolution::UnsupportedMetadata => (StaticResolution::UnsupportedMetadata, None),
    };
    StaticSymbolInspection {
        symbol_name: symbol_name.to_string(),
        declared_type: declared_type.map(ToString::to_string),
        resolution,
        api_type,
        provenance: lookup.provenance_label(),
    }
}

/// Provenance-aware static API assistance. Workspace declarations remain
/// authoritative; callers pass the number of workspace candidates already
/// found by the VBA/index resolver.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MetadataAssistance {
    WorkspacePrecedence,
    AmbiguousWorkspace {
        candidates: usize,
    },
    Metadata {
        source: MetadataSelection,
        provenance: String,
        owner_type: ApiType,
        members: Vec<ApiMember>,
    },
    Unresolved,
    Unsupported {
        provenance: String,
    },
}

/// Resolve a type/member lookup for completion, hover or signature help
/// without changing the existing scope resolver. A workspace hit suppresses
/// metadata augmentation; ambiguity remains ambiguous and is never silently
/// replaced by a metadata declaration.
pub fn metadata_member_assistance(
    lookup: &MetadataLookup,
    type_name: &str,
    member_name: &str,
    workspace_candidates: usize,
) -> MetadataAssistance {
    if workspace_candidates > 1 {
        return MetadataAssistance::AmbiguousWorkspace {
            candidates: workspace_candidates,
        };
    }
    if workspace_candidates == 1 {
        return MetadataAssistance::WorkspacePrecedence;
    }
    match lookup {
        MetadataLookup::Missing { .. } | MetadataLookup::Unsupported { .. } => {
            MetadataAssistance::Unsupported {
                provenance: lookup.provenance_label(),
            }
        }
        MetadataLookup::Selected(selected) => {
            let Some(owner_type) = selected.dataset.find_type(type_name) else {
                return MetadataAssistance::Unresolved;
            };
            let members = selected.dataset.find_members(type_name, member_name);
            if members.is_empty() {
                return MetadataAssistance::Unresolved;
            }
            MetadataAssistance::Metadata {
                source: selected.selection.clone(),
                provenance: selected.provenance_label(),
                owner_type: owner_type.clone(),
                members: members.into_iter().cloned().collect(),
            }
        }
    }
}

/// Parse a `major.minor.patch.build` version; two to four components.
fn parse_version(text: &str) -> Option<[u32; 4]> {
    let mut parts = text.split('.');
    let mut version = [0u32; 4];
    let mut count = 0usize;
    for part in parts.by_ref() {
        if count == 4 || part.is_empty() || !part.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        version[count] = part.parse().ok()?;
        count += 1;
    }
    if count < 2 { None } else { Some(version) }
}

fn version_distance(left: [u32; 4], right: [u32; 4]) -> u128 {
    let base = u128::from(u32::MAX) + 1;
    left.into_iter()
        .zip(right)
        .fold(0u128, |distance, (left, right)| {
            distance
                .saturating_mul(base)
                .saturating_add(u128::from(left.abs_diff(right)))
        })
}

/// A published name: non-empty, bounded, printable, no separators that could be
/// mistaken for a path or markup.
fn is_published_name(value: &str) -> bool {
    !value.is_empty()
        && value.chars().count() <= MAX_NAME_CHARS
        && !has_control_characters(value)
        && !value.contains(['/', '\\', '<', '>'])
}

fn has_control_characters(value: &str) -> bool {
    value.chars().any(char::is_control)
}

fn is_sha256_hex(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn valid_type_descriptor(descriptor: &TypeDescriptor, depth: usize) -> bool {
    if depth > MAX_DESCRIPTOR_DEPTH {
        return false;
    }
    match descriptor {
        TypeDescriptor::Unavailable => true,
        TypeDescriptor::Primitive(name) | TypeDescriptor::UserDefined(name) => {
            is_published_name(name)
        }
        TypeDescriptor::Unsupported(description) => {
            !description.is_empty()
                && description.chars().count() <= 128
                && !has_control_characters(description)
        }
        TypeDescriptor::Array(inner) | TypeDescriptor::Pointer(inner) => {
            valid_type_descriptor(inner, depth + 1)
        }
    }
}

#[cfg(windows)]
fn is_reparse_point(metadata: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    metadata.file_attributes() & 0x0400 != 0
}

/// Refuse links/reparse points at the metadata directory and every existing
/// ancestor before enumeration. This keeps the local store anchored under its
/// app-data root instead of following a redirected parent.
fn validate_metadata_path(directory: &Path) -> Result<(), MetadataError> {
    for ancestor in directory.ancestors() {
        match std::fs::symlink_metadata(ancestor) {
            Ok(metadata) if metadata.file_type().is_symlink() || is_reparse_point(&metadata) => {
                return Err(MetadataError::Invalid(
                    "the metadata path contains an unsupported link or reparse point",
                ));
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Err(MetadataError::Io),
        }
    }
    Ok(())
}

#[cfg(not(windows))]
fn is_reparse_point(_metadata: &std::fs::Metadata) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn library() -> TypeLibraryIdentity {
        TypeLibraryIdentity {
            file_name: "Synthetic.tlb".into(),
            name: "Synthetic".into(),
            guid: "00000000-0000-0000-0000-000000000001".into(),
            version: "23.5".into(),
            sys_kind: "SYS_WIN64".into(),
            type_count: 3,
            content_sha256: "0".repeat(64),
        }
    }

    fn dataset(version: &str) -> ApiDataset {
        let mut dataset = ApiDataset {
            schema_version: METADATA_SCHEMA_VERSION,
            identity: DatasetIdentity {
                product_version: version.into(),
                architecture: "x64".into(),
                type_libraries: vec![library()],
                extraction: ExtractionProvenance {
                    method: EXTRACTION_METHOD.into(),
                    probe: "Export-ApiMetadata.ps1".into(),
                    captured_utc: "2026-12-01T00:00:00Z".into(),
                    documentation_included: false,
                },
            },
            truncated: false,
            content_hash: None,
            types: vec![
                ApiType {
                    name: "Zeta".into(),
                    kind: ApiTypeKind::DispatchInterface,
                    implements: vec![],
                    members: vec![
                        ApiMember {
                            name: "Second".into(),
                            invocation: MemberInvocation::PropertyGet,
                            parameter_count: 0,
                            vtable_slot: 9,
                            descriptor_status: DescriptorStatus::Unavailable,
                            parameters: vec![],
                            return_type: TypeDescriptor::Unavailable,
                            accessor_group: Some("Second".into()),
                        },
                        ApiMember {
                            name: "First".into(),
                            invocation: MemberInvocation::Func,
                            parameter_count: 2,
                            vtable_slot: 7,
                            descriptor_status: DescriptorStatus::Available,
                            parameters: vec![
                                ApiParameter {
                                    name: Some("document".into()),
                                    type_descriptor: TypeDescriptor::UserDefined(
                                        "IVGDocument".into(),
                                    ),
                                    direction: ParameterDirection::In,
                                    optional: Some(false),
                                },
                                ApiParameter {
                                    name: Some("result".into()),
                                    type_descriptor: TypeDescriptor::Array(Box::new(
                                        TypeDescriptor::Primitive("Variant".into()),
                                    )),
                                    direction: ParameterDirection::Out,
                                    optional: Some(true),
                                },
                            ],
                            return_type: TypeDescriptor::Primitive("Boolean".into()),
                            accessor_group: None,
                        },
                    ],
                    enum_members: vec![],
                    default_interface: None,
                    descriptor_status: DescriptorStatus::Available,
                },
                ApiType {
                    name: "Alpha".into(),
                    kind: ApiTypeKind::Coclass,
                    implements: vec!["IZeta".into()],
                    members: vec![],
                    enum_members: vec![],
                    default_interface: Some("IZeta".into()),
                    descriptor_status: DescriptorStatus::Available,
                },
                ApiType {
                    name: "Beta".into(),
                    kind: ApiTypeKind::Enum,
                    implements: vec![],
                    members: vec![],
                    enum_members: vec![
                        EnumMember {
                            name: "cdrUnitMillimeter".into(),
                            value: Some("1".into()),
                        },
                        EnumMember {
                            name: "cdrUnitInch".into(),
                            value: Some("2".into()),
                        },
                    ],
                    default_interface: None,
                    descriptor_status: DescriptorStatus::Available,
                },
            ],
        };
        dataset.normalize();
        dataset.content_hash = Some(dataset.calculated_content_hash());
        dataset
    }

    fn temp_dir(name: &str) -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("macrovix-metadata-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    fn write_dataset(directory: &Path, dataset: &ApiDataset) {
        std::fs::write(
            directory.join(format!("{}.json", dataset.identity.product_version)),
            serde_json::to_string_pretty(dataset).unwrap(),
        )
        .unwrap();
    }

    #[test]
    fn normalization_is_order_independent() {
        let mut forward = dataset("23.5.0.506");
        forward.normalize();
        let mut reversed = forward.clone();
        reversed.types.reverse();
        for type_ in &mut reversed.types {
            type_.members.reverse();
        }
        reversed.normalize();
        assert_eq!(forward, reversed);
        assert_eq!(forward.canonical_json(), reversed.canonical_json());
        assert_eq!(forward.content_hash(), reversed.content_hash());
    }

    #[test]
    fn canonical_serialization_is_byte_stable() {
        let first = dataset("23.5.0.506");
        let second = dataset("23.5.0.506");
        assert_eq!(first.canonical_json(), second.canonical_json());
        assert!(first.canonical_json().ends_with("}\n"));
        assert!(!first.canonical_json().contains("  \n"));
        assert_eq!(first.content_hash().len(), 64);
    }

    #[test]
    fn canonical_types_match_shared_cross_language_golden_bytes() {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Golden {
            types: Vec<ApiType>,
            canonical_types_json: String,
            sha256: String,
        }

        let golden: Golden = serde_json::from_str(include_str!(
            "../../../contracts/api-metadata-canonical-golden.json"
        ))
        .unwrap();
        let mut value = dataset("23.5.0.506");
        value.types = golden.types;
        value.normalize();
        let bytes = serde_json::to_vec(&value.types).unwrap();
        assert_eq!(bytes, golden.canonical_types_json.as_bytes());
        assert_eq!(crate::sha256_hex(&bytes), golden.sha256);
    }

    #[test]
    fn content_hash_ignores_the_capture_time() {
        let first = dataset("23.5.0.506");
        let mut second = dataset("23.5.0.506");
        second.identity.extraction.captured_utc = "2030-01-01T00:00:00Z".into();
        assert_eq!(first.content_hash(), second.content_hash());
        let mut changed = second.clone();
        changed
            .types
            .iter_mut()
            .find(|type_| type_.name == "Zeta")
            .unwrap()
            .members[0]
            .vtable_slot += 1;
        assert_ne!(first.content_hash(), changed.content_hash());
    }

    #[test]
    fn altered_descriptor_is_rejected_by_content_fingerprint() {
        let mut altered = dataset("23.5.0.506");
        altered.types[1].members[0].name.push_str("Changed");
        assert!(matches!(
            altered.validate(),
            Err(MetadataError::Invalid(reason)) if reason.contains("fingerprint")
        ));
    }

    #[test]
    fn documentation_is_never_included() {
        let mut documented = dataset("23.5.0.506");
        documented.identity.extraction.documentation_included = true;
        assert!(matches!(
            documented.validate(),
            Err(MetadataError::Invalid(_))
        ));
        let mut value = serde_json::to_value(dataset("23.5.0.506")).unwrap();
        let zeta = value["types"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|type_| type_["name"] == "Zeta")
            .unwrap();
        zeta["members"][0]["documentation"] = serde_json::json!("help text from the type library");
        let text = serde_json::to_string(&value).unwrap();
        assert!(
            serde_json::from_str::<ApiDataset>(&text).is_err(),
            "documentation fields must be refused by the parser"
        );
    }

    #[test]
    fn unknown_fields_and_bad_identity_are_refused() {
        let mut value = serde_json::to_value(dataset("23.5.0.506")).unwrap();
        value["extra"] = serde_json::json!(1);
        let text = serde_json::to_string(&value).unwrap();
        assert!(serde_json::from_str::<ApiDataset>(&text).is_err());

        let mut no_libraries = dataset("23.5.0.506");
        no_libraries.identity.type_libraries.clear();
        assert!(no_libraries.validate().is_err());

        let mut bad_version = dataset("not-a-version");
        bad_version.identity.product_version = "not-a-version".into();
        assert!(bad_version.validate().is_err());

        let mut bad_fingerprint = dataset("23.5.0.506");
        bad_fingerprint.identity.type_libraries[0].content_sha256 = "xyz".into();
        assert!(bad_fingerprint.validate().is_err());
    }

    #[test]
    fn t308_v1_dataset_migrates_with_descriptors_explicitly_unavailable() {
        let directory = temp_dir("v1-compat");
        let mut legacy = dataset("23.5.0.506");
        legacy.schema_version = LEGACY_METADATA_SCHEMA_VERSION;
        let mut value = serde_json::to_value(legacy).unwrap();
        for type_value in value["types"].as_array_mut().unwrap() {
            let type_object = type_value.as_object_mut().unwrap();
            type_object.remove("enumMembers");
            type_object.remove("defaultInterface");
            type_object.remove("descriptorStatus");
            for member_value in type_object["members"].as_array_mut().unwrap() {
                let member = member_value.as_object_mut().unwrap();
                member.remove("parameters");
                member.remove("returnType");
                member.remove("descriptorStatus");
                member.remove("accessorGroup");
            }
        }
        std::fs::write(
            directory.join("legacy.json"),
            serde_json::to_vec(&value).unwrap(),
        )
        .unwrap();
        let lookup = MetadataStore::new(directory.clone())
            .load("23.5.0.506")
            .unwrap();
        let upgraded = lookup.dataset().unwrap();
        assert_eq!(upgraded.schema_version, METADATA_SCHEMA_VERSION);
        let old_member = upgraded
            .types
            .iter()
            .flat_map(|type_| type_.members.iter())
            .find(|member| member.name == "First")
            .unwrap();
        assert_eq!(old_member.descriptor_status, DescriptorStatus::Unavailable);
        assert_eq!(old_member.return_type, TypeDescriptor::Unavailable);
        assert_eq!(old_member.parameters.len(), 0);
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn descriptor_schema_covers_optional_directions_arrays_properties_and_enums() {
        let mut metadata = dataset("23.5.0.506");
        let interface = metadata
            .types
            .iter_mut()
            .find(|type_| type_.name == "Zeta")
            .unwrap();
        interface.members.extend([
            ApiMember {
                name: "Width".into(),
                invocation: MemberInvocation::PropertyGet,
                parameter_count: 0,
                vtable_slot: 10,
                descriptor_status: DescriptorStatus::Available,
                parameters: vec![],
                return_type: TypeDescriptor::Primitive("Double".into()),
                accessor_group: Some("Width".into()),
            },
            ApiMember {
                name: "Width".into(),
                invocation: MemberInvocation::PropertyPut,
                parameter_count: 1,
                vtable_slot: 11,
                descriptor_status: DescriptorStatus::Available,
                parameters: vec![ApiParameter {
                    name: Some("value".into()),
                    type_descriptor: TypeDescriptor::Primitive("Double".into()),
                    direction: ParameterDirection::In,
                    optional: Some(false),
                }],
                return_type: TypeDescriptor::Unavailable,
                accessor_group: Some("Width".into()),
            },
        ]);
        // Accessor names repeat by design; group them under the property name.
        metadata
            .types
            .iter_mut()
            .find(|type_| type_.name == "Zeta")
            .unwrap()
            .members[0]
            .accessor_group = Some("Width".into());
        metadata.normalize();
        metadata.content_hash = Some(metadata.calculated_content_hash());
        let json = metadata.canonical_json();
        assert!(json.contains("\"direction\": \"out\""));
        assert!(json.contains("\"optional\": true"));
        assert!(json.contains("\"kind\": \"array\""));
        assert!(json.contains("\"enumMembers\""));
        assert!(json.contains("\"defaultInterface\": \"IZeta\""));
        assert!(metadata.validate().is_ok());
    }

    #[test]
    fn unsupported_schema_version_is_safe_error() {
        let mut future = dataset("23.5.0.506");
        future.schema_version = METADATA_SCHEMA_VERSION + 1;
        assert!(matches!(
            future.validate(),
            Err(MetadataError::UnsupportedSchemaVersion(3))
        ));
    }

    #[test]
    fn provenance_must_be_a_read_only_extraction() {
        let mut live = dataset("23.5.0.506");
        live.identity.extraction.method = "live-com".into();
        assert!(matches!(live.validate(), Err(MetadataError::Invalid(_))));
        let label = MetadataLookup::Unsupported {
            requested_version: "23.5.0.506".into(),
        }
        .provenance_label();
        assert!(label.starts_with("unsupported"));
        assert!(!label.contains("live"));
    }

    #[test]
    fn iunknown_boilerplate_is_refused() {
        let mut boilerplate = dataset("23.5.0.506");
        boilerplate
            .types
            .iter_mut()
            .find(|type_| type_.name == "Zeta")
            .unwrap()
            .members
            .push(ApiMember {
                name: "QueryInterface".into(),
                invocation: MemberInvocation::Func,
                parameter_count: 3,
                vtable_slot: 0,
                descriptor_status: DescriptorStatus::Unavailable,
                parameters: vec![],
                return_type: TypeDescriptor::Unavailable,
                accessor_group: None,
            });
        assert!(matches!(
            boilerplate.validate(),
            Err(MetadataError::Invalid(_))
        ));
        // A user-defined member that merely contains the word is retained.
        let mut lookalike = dataset("23.5.0.506");
        lookalike
            .types
            .iter_mut()
            .find(|type_| type_.name == "Zeta")
            .unwrap()
            .members
            .push(ApiMember {
                name: "QueryInterfaceHelper".into(),
                invocation: MemberInvocation::Func,
                parameter_count: 0,
                vtable_slot: 40,
                descriptor_status: DescriptorStatus::Unavailable,
                parameters: vec![],
                return_type: TypeDescriptor::Unavailable,
                accessor_group: None,
            });
        lookalike.normalize();
        lookalike.content_hash = Some(lookalike.calculated_content_hash());
        assert!(lookalike.validate().is_ok());
    }

    #[test]
    fn a_coclass_must_resolve_to_an_interface() {
        let mut orphan = dataset("23.5.0.506");
        let coclass = orphan
            .types
            .iter_mut()
            .find(|type_| type_.kind == ApiTypeKind::Coclass)
            .unwrap();
        coclass.implements.clear();
        assert!(matches!(orphan.validate(), Err(MetadataError::Invalid(_))));
    }

    #[test]
    fn duplicate_names_are_refused_case_insensitively() {
        let mut duplicate_types = dataset("23.5.0.506");
        let mut clone = duplicate_types
            .types
            .iter()
            .find(|type_| type_.name == "Zeta")
            .unwrap()
            .clone();
        clone.name = clone.name.to_ascii_uppercase();
        duplicate_types.types.push(clone);
        assert!(duplicate_types.validate().is_err());

        let mut duplicate_members = dataset("23.5.0.506");
        let zeta = duplicate_members
            .types
            .iter_mut()
            .find(|type_| type_.name == "Zeta")
            .unwrap();
        let mut clone = zeta.members[0].clone();
        clone.name = clone.name.to_ascii_uppercase();
        zeta.members.push(clone);
        assert!(duplicate_members.validate().is_err());
    }

    #[test]
    fn resource_bounds_are_enforced() {
        let mut oversized = dataset("23.5.0.506");
        oversized
            .types
            .iter_mut()
            .find(|type_| type_.name == "Zeta")
            .unwrap()
            .members = (0..=MAX_MEMBERS_PER_TYPE)
            .map(|slot| ApiMember {
                name: format!("Member{slot}"),
                invocation: MemberInvocation::Func,
                parameter_count: 0,
                vtable_slot: u32::try_from(slot).unwrap(),
                descriptor_status: DescriptorStatus::Unavailable,
                parameters: vec![],
                return_type: TypeDescriptor::Unavailable,
                accessor_group: None,
            })
            .collect();
        assert!(matches!(
            oversized.validate(),
            Err(MetadataError::Invalid(_))
        ));

        let mut empty = dataset("23.5.0.506");
        empty.types.clear();
        assert!(empty.validate().is_err());

        let mut wide_name = dataset("23.5.0.506");
        wide_name
            .types
            .iter_mut()
            .find(|type_| type_.name == "Zeta")
            .unwrap()
            .name = "N".repeat(MAX_NAME_CHARS + 1);
        assert!(wide_name.validate().is_err());
    }

    #[test]
    fn version_selection_matrix() {
        let directory = temp_dir("selection");
        let exact = dataset("23.5.0.506");
        let sibling = dataset("23.5.1.700");
        write_dataset(&directory, &exact);
        write_dataset(&directory, &sibling);
        let store = MetadataStore::new(directory.clone());

        let matched = store.load("23.5.0.506").unwrap();
        match &matched {
            MetadataLookup::Selected(selected) => {
                assert_eq!(selected.selection, MetadataSelection::Exact);
                assert_eq!(selected.content_hash.len(), 64);
            }
            other => panic!("expected an exact dataset, got {other:?}"),
        }
        assert_eq!(matched.provenance_label(), "recorded-evidence · 23.5.0.506");

        let fallback = store.load("23.5.2.900").unwrap();
        match &fallback {
            MetadataLookup::Selected(selected) => {
                assert!(matches!(
                    selected.selection,
                    MetadataSelection::Fallback { .. }
                ));
            }
            other => panic!("expected a fallback dataset, got {other:?}"),
        }
        assert_eq!(
            fallback.provenance_label(),
            "recorded-evidence · 23.5.1.700 (fallback for 23.5.2.900)"
        );

        let other_family = store.load("24.1.0.100").unwrap();
        assert!(matches!(other_family, MetadataLookup::Unsupported { .. }));
        let selected = match matched {
            MetadataLookup::Selected(selected) => selected,
            _ => unreachable!(),
        };
        let dataset = &selected.dataset;
        assert_eq!(
            dataset
                .search_types(&MetadataSearch {
                    query: "beta".into(),
                    type_kind: Some(ApiTypeKind::Enum),
                    ..MetadataSearch::default()
                })
                .first()
                .map(|type_| type_.name.as_str()),
            Some("Beta")
        );
        assert_eq!(
            dataset
                .search_members(&MetadataSearch {
                    query: "first".into(),
                    member_invocation: Some(MemberInvocation::Func),
                    ..MetadataSearch::default()
                })
                .len(),
            1
        );
        assert_eq!(
            dataset
                .search_members(&MetadataSearch {
                    query: "".into(),
                    ..MetadataSearch::default()
                })
                .len(),
            2,
            "member search is bounded and the synthetic type has only two members"
        );
        let inspected = inspect_static_type(
            &MetadataLookup::Selected(selected.clone()),
            "candidate",
            Some("Zeta"),
            StaticResolution::Unresolved,
        );
        assert_eq!(inspected.resolution, StaticResolution::Resolved);
        assert_eq!(
            inspected.api_type.as_ref().map(|type_| type_.name.as_str()),
            Some("Zeta")
        );
        assert!(inspected.provenance.contains("recorded-evidence"));
        assert!(
            inspect_static_type(
                &MetadataLookup::Selected(selected.clone()),
                "Zeta",
                None,
                StaticResolution::Resolved
            )
            .api_type
            .is_none(),
            "workspace-resolved names are never replaced by API metadata"
        );
        assert_eq!(
            inspect_static_type(
                &MetadataLookup::Unsupported {
                    requested_version: "24.1.0.100".into()
                },
                "Unknown",
                None,
                StaticResolution::Unresolved
            )
            .resolution,
            StaticResolution::UnsupportedMetadata
        );
        let assistance = metadata_member_assistance(&fallback, "Zeta", "First", 0);
        assert!(matches!(
            assistance,
            MetadataAssistance::Metadata {
                source: MetadataSelection::Fallback { .. },
                ..
            }
        ));
        assert!(matches!(
            metadata_member_assistance(&fallback, "Zeta", "First", 1),
            MetadataAssistance::WorkspacePrecedence
        ));
        assert!(matches!(
            metadata_member_assistance(&fallback, "Zeta", "First", 2),
            MetadataAssistance::AmbiguousWorkspace { candidates: 2 }
        ));
        assert!(matches!(
            metadata_member_assistance(&other_family, "Zeta", "First", 0),
            MetadataAssistance::Unsupported { .. }
        ));
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn an_empty_store_reports_missing() {
        let directory = temp_dir("empty");
        let store = MetadataStore::new(directory.clone());
        let lookup = store.load("23.5.0.506").unwrap();
        assert!(lookup.dataset().is_none());
        assert_eq!(
            lookup.provenance_label(),
            "missing · no local metadata for 23.5.0.506"
        );
        let _ = std::fs::remove_dir_all(&directory);

        // A directory that does not exist yet is the same missing outcome.
        let missing = MetadataStore::new(directory.join("absent"));
        assert!(matches!(
            missing.load("23.5.0.506").unwrap(),
            MetadataLookup::Missing { .. }
        ));
    }

    #[test]
    fn broken_datasets_fail_closed() {
        let directory = temp_dir("broken");
        write_dataset(&directory, &dataset("23.5.0.506"));
        std::fs::write(directory.join("broken.json"), "{ not json").unwrap();
        let store = MetadataStore::new(directory.clone());
        assert!(matches!(
            store.load("23.5.0.506"),
            Err(MetadataError::Invalid(_))
        ));
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[cfg(windows)]
    #[test]
    fn metadata_directory_junction_is_refused() {
        use std::process::Command;

        let root = temp_dir("metadata-junction");
        let target = root.join("actual");
        let link = root.join("api-metadata");
        std::fs::create_dir_all(&target).unwrap();
        write_dataset(&target, &dataset("23.5.0.506"));
        let status = Command::new("cmd.exe")
            .args([
                "/C",
                "mklink",
                "/J",
                link.to_str().unwrap(),
                target.to_str().unwrap(),
            ])
            .status()
            .expect("Windows cmd.exe is available for the junction fixture");
        assert!(status.success(), "junction fixture creation must succeed");
        let result = MetadataStore::new(link).load("23.5.0.506");
        assert!(
            matches!(result, Err(MetadataError::Invalid(reason)) if reason.contains("link or reparse"))
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn an_invalid_build_request_is_refused() {
        let directory = temp_dir("bad-request");
        let store = MetadataStore::new(directory.clone());
        assert!(matches!(
            store.load("twenty-three"),
            Err(MetadataError::Invalid(_))
        ));
        let _ = std::fs::remove_dir_all(&directory);
    }

    /// Operator-run end-to-end check of a locally generated dataset (option A).
    /// Ignored by default so verification never depends on a Corel installation:
    /// generate one with `tools/compatibility-runner/Export-ApiMetadata.ps1` and
    /// set `MACROVIX_API_METADATA_DIR` (plus optionally
    /// `MACROVIX_API_METADATA_VERSION`), then run
    /// `cargo test -p macrovix-workbench -- --ignored loads_the_locally_generated_dataset`.
    #[test]
    #[ignore = "requires a locally generated dataset (MACROVIX_API_METADATA_DIR)"]
    fn loads_the_locally_generated_dataset() {
        let directory = std::env::var("MACROVIX_API_METADATA_DIR")
            .expect("set MACROVIX_API_METADATA_DIR to the local dataset directory");
        let version = std::env::var("MACROVIX_API_METADATA_VERSION")
            .unwrap_or_else(|_| "23.5.0.506".to_string());
        let store = MetadataStore::new(PathBuf::from(directory));
        let lookup = store.load(&version).expect("the dataset must be readable");
        assert!(
            lookup.provenance_label().starts_with("recorded-evidence"),
            "unexpected provenance: {}",
            lookup.provenance_label()
        );
        // Passing proves this retained file is structurally/hash-valid and
        // loadable by the offline store; it does not qualify API completeness
        // or production extraction correctness.
        let dataset = lookup.dataset().expect("a loadable dataset");
        dataset.validate().expect("the dataset must validate");
        assert!(!dataset.types.is_empty());
        assert!(!dataset.identity.extraction.documentation_included);
        assert!(
            dataset
                .types
                .iter()
                .flat_map(|type_| type_.members.iter())
                .all(|member| !IUNKNOWN_MEMBERS.contains(&member.name.as_str()))
        );
        // Canonical order is reproducible from the same data.
        let mut shuffled = dataset.clone();
        shuffled.types.reverse();
        for type_ in &mut shuffled.types {
            type_.members.reverse();
        }
        shuffled.normalize();
        assert_eq!(shuffled.content_hash(), dataset.content_hash());
    }
}
