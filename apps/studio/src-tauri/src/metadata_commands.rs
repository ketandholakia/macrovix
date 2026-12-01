//! T3-09 bounded, read-only local metadata query command.

use crate::{Studio, workbench_commands::authorize_workbench};
use macrovix_workbench::metadata::{
    ApiType, ApiTypeKind, MAX_SEARCH_RESULTS, MemberInvocation, MetadataError, MetadataLookup,
    MetadataSearch, MetadataStore,
};
use serde::{Deserialize, Serialize};
use std::path::Path;
use tauri::State;

const MAX_VERSION_CHARS: usize = 32;
const MAX_QUERY_CHARS: usize = 128;
const MAX_TYPE_NAME_CHARS: usize = 255;

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum MetadataView {
    Types,
    Members,
    TypeDetail,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct MetadataQueryArgs {
    pub product_version: String,
    pub query: String,
    pub view: MetadataView,
    pub type_kind: Option<ApiTypeKind>,
    pub member_kind: Option<MemberInvocation>,
    pub selected_type: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ApiMemberHit {
    pub type_name: String,
    pub type_kind: ApiTypeKind,
    pub member: macrovix_workbench::metadata::ApiMember,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum MetadataQueryStatus {
    Available,
    Missing,
    Invalid,
    Unsupported,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MetadataQueryResult {
    pub status: MetadataQueryStatus,
    #[serde(rename = "match")]
    pub match_kind: Option<&'static str>,
    pub provenance: String,
    pub schema_version: Option<u32>,
    pub content_hash: Option<String>,
    pub types: Vec<ApiType>,
    pub members: Vec<ApiMemberHit>,
    pub selected_type: Option<ApiType>,
    pub message: Option<&'static str>,
}

#[tauri::command]
pub(crate) async fn metadata_query(
    studio: State<'_, Studio>,
    args: MetadataQueryArgs,
) -> Result<MetadataQueryResult, &'static str> {
    metadata_query_inner(&studio, args).await
}

/// Framework-independent core for authorization/contract tests and the
/// approved command wrapper. No caller path is accepted.
pub(crate) async fn metadata_query_inner(
    studio: &Studio,
    args: MetadataQueryArgs,
) -> Result<MetadataQueryResult, &'static str> {
    authorize_workbench(studio, false).await?;
    validate_query_args(&args)?;
    query_metadata_at(&studio.data_directory.join("api-metadata"), args)
}

fn validate_query_args(args: &MetadataQueryArgs) -> Result<(), &'static str> {
    if args.product_version.is_empty()
        || args.product_version.len() > MAX_VERSION_CHARS
        || args.query.chars().count() > MAX_QUERY_CHARS
        || args
            .selected_type
            .as_ref()
            .is_some_and(|name| name.is_empty() || name.chars().count() > MAX_TYPE_NAME_CHARS)
    {
        return Err("The metadata query is outside the accepted bounds.");
    }
    Ok(())
}

fn query_metadata_at(
    directory: &Path,
    args: MetadataQueryArgs,
) -> Result<MetadataQueryResult, &'static str> {
    let store = MetadataStore::new(directory.to_path_buf());
    let lookup = match store.load(&args.product_version) {
        Ok(lookup) => lookup,
        Err(MetadataError::UnsupportedSchemaVersion(_)) => {
            return Ok(empty_result(
                MetadataQueryStatus::Unsupported,
                "unsupported · regenerate the local metadata dataset",
                Some("The local metadata schema version is unsupported; regenerate it explicitly."),
            ));
        }
        Err(_) => {
            return Ok(empty_result(
                MetadataQueryStatus::Invalid,
                "invalid · local metadata failed validation",
                Some("The local metadata dataset is invalid; regenerate it explicitly."),
            ));
        }
    };

    if !directory.exists() {
        return Ok(empty_result(
            MetadataQueryStatus::Missing,
            "missing · no local metadata dataset",
            Some("Generate a local dataset explicitly; MacroVix will not launch the extractor."),
        ));
    }
    match lookup {
        MetadataLookup::Missing { .. } => Ok(empty_result(
            MetadataQueryStatus::Missing,
            &lookup.provenance_label(),
            Some("Generate a local dataset explicitly; MacroVix will not launch the extractor."),
        )),
        MetadataLookup::Unsupported { .. } => Ok(empty_result(
            MetadataQueryStatus::Unsupported,
            &lookup.provenance_label(),
            Some("No exact or same-family dataset is available for this version."),
        )),
        MetadataLookup::Selected(selected) => {
            let dataset = &selected.dataset;
            let mut result = empty_result(
                MetadataQueryStatus::Available,
                &selected.provenance_label(),
                None,
            );
            result.match_kind = Some(match selected.selection {
                macrovix_workbench::metadata::MetadataSelection::Exact => "exact",
                macrovix_workbench::metadata::MetadataSelection::Fallback { .. } => "fallback",
            });
            result.schema_version = Some(dataset.schema_version);
            result.content_hash = Some(selected.content_hash.clone());
            let search = MetadataSearch {
                query: args.query,
                type_kind: args.type_kind,
                member_invocation: args.member_kind,
            };
            match args.view {
                MetadataView::Types => {
                    result.types = dataset
                        .search_types(&search)
                        .into_iter()
                        .cloned()
                        .collect::<Vec<_>>()
                        .into_iter()
                        .take(MAX_SEARCH_RESULTS)
                        .collect();
                }
                MetadataView::Members => {
                    result.members = dataset
                        .search_members(&search)
                        .into_iter()
                        .map(|hit| ApiMemberHit {
                            type_name: hit.type_name,
                            type_kind: hit.type_kind,
                            member: hit.member,
                        })
                        .take(MAX_SEARCH_RESULTS)
                        .collect();
                }
                MetadataView::TypeDetail => {
                    result.selected_type = args
                        .selected_type
                        .as_deref()
                        .and_then(|name| dataset.find_type(name))
                        .cloned();
                    if let Some(type_) = result.selected_type.as_mut() {
                        let omitted = type_.members.len() > MAX_SEARCH_RESULTS
                            || type_.enum_members.len() > MAX_SEARCH_RESULTS;
                        type_.members.truncate(MAX_SEARCH_RESULTS);
                        type_.enum_members.truncate(MAX_SEARCH_RESULTS);
                        if omitted {
                            result.message = Some(
                                "Type detail is bounded to the first 100 members and enum values.",
                            );
                        }
                    }
                    if result.selected_type.is_none() {
                        result.message = Some("The requested type is not present in this dataset.");
                    }
                }
            }
            Ok(result)
        }
    }
}

fn empty_result(
    status: MetadataQueryStatus,
    provenance: &str,
    message: Option<&'static str>,
) -> MetadataQueryResult {
    MetadataQueryResult {
        status,
        match_kind: None,
        provenance: provenance.to_string(),
        schema_version: None,
        content_hash: None,
        types: Vec::new(),
        members: Vec::new(),
        selected_type: None,
        message,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use macrovix_workbench::metadata::{
        ApiDataset, ApiMember, ApiParameter, DatasetIdentity, DescriptorStatus,
        ExtractionProvenance, ParameterDirection, TypeDescriptor, TypeLibraryIdentity,
    };

    fn write_fixture(directory: &Path, version: &str) {
        let mut dataset = ApiDataset {
            schema_version: 2,
            identity: DatasetIdentity {
                product_version: version.into(),
                architecture: "x64".into(),
                type_libraries: vec![TypeLibraryIdentity {
                    file_name: "synthetic.tlb".into(),
                    name: "Synthetic".into(),
                    guid: "11111111-1111-4111-8111-111111111111".into(),
                    version: "1.0".into(),
                    sys_kind: "SYS_WIN64".into(),
                    type_count: 1,
                    content_sha256: "a".repeat(64),
                }],
                extraction: ExtractionProvenance {
                    method: "read-only-typelib".into(),
                    probe: "synthetic".into(),
                    captured_utc: "2026-12-01T00:00:00Z".into(),
                    documentation_included: false,
                },
            },
            truncated: false,
            types: vec![ApiType {
                name: "IExampleDocument".into(),
                kind: ApiTypeKind::DispatchInterface,
                implements: vec![],
                members: vec![ApiMember {
                    name: "CollectExamples".into(),
                    invocation: MemberInvocation::Func,
                    parameter_count: 1,
                    vtable_slot: 7,
                    descriptor_status: DescriptorStatus::Available,
                    parameters: vec![ApiParameter {
                        name: Some("filter".into()),
                        type_descriptor: TypeDescriptor::Primitive("Long".into()),
                        direction: ParameterDirection::In,
                        optional: Some(true),
                    }],
                    return_type: TypeDescriptor::Primitive("Boolean".into()),
                    accessor_group: None,
                }],
                enum_members: vec![],
                default_interface: None,
                descriptor_status: DescriptorStatus::Available,
            }],
            content_hash: None,
        };
        dataset.normalize();
        dataset.content_hash = Some(macrovix_workbench::sha256_hex(
            &serde_json::to_vec(&dataset.types).unwrap(),
        ));
        std::fs::create_dir_all(directory).unwrap();
        std::fs::write(directory.join("synthetic.json"), dataset.canonical_json()).unwrap();
    }

    #[test]
    fn proposed_request_is_typed_and_rejects_frontend_paths() {
        let valid = serde_json::json!({
            "productVersion": "23.5.0.506",
            "query": "Shape",
            "view": "members",
            "typeKind": "dispatch-interface",
            "memberKind": "func",
            "selectedType": null
        });
        assert!(serde_json::from_value::<MetadataQueryArgs>(valid).is_ok());
        let with_path = serde_json::json!({
            "productVersion": "23.5.0.506",
            "query": "Shape",
            "view": "members",
            "path": "C:/anything.json"
        });
        assert!(serde_json::from_value::<MetadataQueryArgs>(with_path).is_err());
        let bad_view = serde_json::json!({
            "productVersion": "23.5.0.506",
            "query": "",
            "view": "live-inspection"
        });
        assert!(serde_json::from_value::<MetadataQueryArgs>(bad_view).is_err());
    }

    #[test]
    fn query_contract_is_bounded_and_strict() {
        let too_long = serde_json::json!({
            "productVersion": "23.5.0.506",
            "query": "x".repeat(MAX_QUERY_CHARS + 1),
            "view": "types"
        });
        let args = serde_json::from_value::<MetadataQueryArgs>(too_long).unwrap();
        assert!(matches!(
            validate_query_args(&args),
            Err("The metadata query is outside the accepted bounds.")
        ));
        assert!(
            serde_json::from_value::<MetadataQueryArgs>(serde_json::json!({
                "productVersion": "23.5.0.506",
                "query": "",
                "view": "types",
                "filesystemPath": "C:/private.json"
            }))
            .is_err()
        );
    }

    #[test]
    fn missing_store_and_unsupported_schema_have_distinct_results() {
        let root =
            std::env::temp_dir().join(format!("macrovix-metadata-command-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let missing = query_metadata_at(
            &root.join("api-metadata"),
            MetadataQueryArgs {
                product_version: "23.5.0.506".into(),
                query: String::new(),
                view: MetadataView::Types,
                type_kind: None,
                member_kind: None,
                selected_type: None,
            },
        )
        .unwrap();
        assert!(matches!(missing.status, MetadataQueryStatus::Missing));
        assert!(missing.types.is_empty());
        let metadata_directory = root.join("api-metadata");
        std::fs::create_dir_all(&metadata_directory).unwrap();
        std::fs::write(
            metadata_directory.join("unknown-schema.json"),
            serde_json::json!({
                "schemaVersion": 77,
                "identity": {
                    "productVersion": "23.5.0.506",
                    "architecture": "x64",
                    "typeLibraries": [],
                    "extraction": {
                        "method": "read-only-typelib",
                        "probe": "synthetic",
                        "capturedUtc": "2026-12-01T00:00:00Z",
                        "documentationIncluded": false
                    }
                },
                "truncated": false,
                "types": [],
                "contentHash": null
            })
            .to_string(),
        )
        .unwrap();
        let unsupported = query_metadata_at(
            &metadata_directory,
            MetadataQueryArgs {
                product_version: "23.5.0.506".into(),
                query: String::new(),
                view: MetadataView::Types,
                type_kind: None,
                member_kind: None,
                selected_type: None,
            },
        )
        .unwrap();
        assert!(matches!(
            unsupported.status,
            MetadataQueryStatus::Unsupported
        ));
        assert!(unsupported.types.is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn query_returns_bounded_types_members_details_and_selection_provenance() {
        let root = std::env::temp_dir().join(format!(
            "macrovix-metadata-query-fixture-{}",
            std::process::id()
        ));
        let directory = root.join("api-metadata");
        let _ = std::fs::remove_dir_all(&root);
        write_fixture(&directory, "23.5.0.506");
        let types = query_metadata_at(
            &directory,
            MetadataQueryArgs {
                product_version: "23.5.0.506".into(),
                query: "IExample".into(),
                view: MetadataView::Types,
                type_kind: Some(ApiTypeKind::DispatchInterface),
                member_kind: None,
                selected_type: None,
            },
        )
        .unwrap();
        assert!(matches!(types.status, MetadataQueryStatus::Available));
        assert_eq!(types.match_kind, Some("exact"));
        assert_eq!(types.types.len(), 1);

        let members = query_metadata_at(
            &directory,
            MetadataQueryArgs {
                product_version: "23.5.0.507".into(),
                query: "Collect".into(),
                view: MetadataView::Members,
                type_kind: Some(ApiTypeKind::DispatchInterface),
                member_kind: Some(MemberInvocation::Func),
                selected_type: None,
            },
        )
        .unwrap();
        assert_eq!(members.match_kind, Some("fallback"));
        assert_eq!(members.members.len(), 1);
        assert_eq!(
            members.members[0].member.parameters[0].name.as_deref(),
            Some("filter")
        );

        let detail = query_metadata_at(
            &directory,
            MetadataQueryArgs {
                product_version: "23.5.0.506".into(),
                query: String::new(),
                view: MetadataView::TypeDetail,
                type_kind: None,
                member_kind: None,
                selected_type: Some("IExampleDocument".into()),
            },
        )
        .unwrap();
        assert_eq!(detail.selected_type.unwrap().members.len(), 1);
        let unsupported = query_metadata_at(
            &directory,
            MetadataQueryArgs {
                product_version: "24.1.0".into(),
                query: String::new(),
                view: MetadataView::Types,
                type_kind: None,
                member_kind: None,
                selected_type: None,
            },
        )
        .unwrap();
        assert!(matches!(
            unsupported.status,
            MetadataQueryStatus::Unsupported
        ));
        let _ = std::fs::remove_dir_all(&root);
    }
}
