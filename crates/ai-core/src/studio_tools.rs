//! The tools Studio offers. Each parses its own arguments. Read tools see only
//! the open project and recorded metadata; `proposePatch` only records a
//! proposal; `validateBuild` is refused until the build gate is wired in.

use crate::context::is_sensitive_path;
use crate::envelope::DeclaredToolCall;
use crate::proposals::{PatchRequest, ProposalStore};
use crate::redaction::Redactor;
use crate::tools::{Gates, ToolFailure, ToolHost};
use macrovix_protocol::ai::{AiToolName, ConsentDecision};
use macrovix_security::contained_existing_path;
use macrovix_workbench::ProjectService;
use macrovix_workbench::metadata::{MetadataSearch, MetadataStore};
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

const MAX_QUERY_BYTES: usize = 64;
const MAX_FILES: usize = 2000;
const MAX_FILE_BYTES: u64 = 1024 * 1024;
const MAX_HITS: usize = 100;
const MAX_LINE_CHARS: usize = 200;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SearchArguments {
    query: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct LookupArguments {
    product_version: String,
    query: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct InspectArguments {
    product_version: String,
    type_name: String,
}

pub(crate) struct StudioTools<'a> {
    pub project: &'a ProjectService,
    pub metadata_directory: &'a Path,
    pub proposals: &'a mut ProposalStore,
    pub redactor: &'a Redactor,
    pub session_id: &'a str,
    /// One proposal per session, so each gets its own review.
    pub proposed: &'a mut Option<String>,
    pub gates: Gates,
    pub now: SystemTime,
}

fn arguments<'a, T: Deserialize<'a>>(call: &'a DeclaredToolCall) -> Result<T, ToolFailure> {
    serde_json::from_str(&call.arguments).map_err(|_| ToolFailure("invalid arguments"))
}

fn bounded(value: &str) -> Result<&str, ToolFailure> {
    if value.trim().is_empty() || value.len() > MAX_QUERY_BYTES {
        return Err(ToolFailure("invalid arguments"));
    }
    Ok(value)
}

impl StudioTools<'_> {
    fn search(&self, query: &str) -> Result<String, ToolFailure> {
        let root = self.project.workspace_root();
        let needle = query.to_lowercase();
        let mut pending = vec![PathBuf::new()];
        let mut hits = Vec::new();
        let mut files = 0;
        while let Some(directory) = pending.pop() {
            let entries = std::fs::read_dir(root.join(&directory))
                .map_err(|_| ToolFailure("project could not be read"))?;
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                let relative = directory.join(&name);
                let shown = relative.to_string_lossy().replace('\\', "/");
                if name.starts_with('.') || is_sensitive_path(&shown) {
                    continue;
                }
                // Refuses links and junctions before anything is opened.
                let Ok(path) = contained_existing_path(root, &relative) else {
                    continue;
                };
                if path.is_dir() {
                    pending.push(relative);
                    continue;
                }
                files += 1;
                if files > MAX_FILES {
                    hits.push("(search stopped: too many files)".to_string());
                    return Ok(hits.join("\n"));
                }
                if entry.metadata().map_or(true, |m| m.len() > MAX_FILE_BYTES) {
                    continue;
                }
                let Ok(text) = std::fs::read_to_string(&path) else {
                    continue;
                };
                for (number, line) in text.lines().enumerate() {
                    if line.to_lowercase().contains(&needle) {
                        let line: String = line.chars().take(MAX_LINE_CHARS).collect();
                        hits.push(format!("{shown}:{}: {line}", number + 1));
                        if hits.len() >= MAX_HITS {
                            return Ok(hits.join("\n"));
                        }
                    }
                }
            }
        }
        Ok(hits.join("\n"))
    }

    /// Recorded members only; an unknown build is reported, never invented.
    fn members(
        &self,
        product_version: &str,
        query: &str,
        type_name: Option<&str>,
    ) -> Result<String, ToolFailure> {
        let lookup = MetadataStore::new(self.metadata_directory.to_path_buf())
            .load(product_version)
            .map_err(|_| ToolFailure("metadata could not be read"))?;
        let mut lines = vec![lookup.provenance_label()];
        if let Some(dataset) = lookup.dataset() {
            let search = MetadataSearch {
                query: query.to_string(),
                type_kind: None,
                member_invocation: None,
            };
            lines.extend(
                dataset
                    .search_members(&search)
                    .into_iter()
                    .filter(|hit| type_name.is_none_or(|t| hit.type_name.eq_ignore_ascii_case(t)))
                    .take(MAX_HITS)
                    .map(|hit| {
                        format!(
                            "{}.{} {:?} parameters={}",
                            hit.type_name,
                            hit.member.name,
                            hit.member.invocation,
                            hit.member.parameter_count
                        )
                    }),
            );
        }
        Ok(lines.join("\n"))
    }

    fn propose(&mut self, call: &DeclaredToolCall) -> Result<String, ToolFailure> {
        if self.proposed.is_some() {
            return Err(ToolFailure("one proposal per request"));
        }
        let request = PatchRequest::from_arguments(&call.arguments)
            .map_err(|_| ToolFailure("invalid arguments"))?;
        let id = format!("prop-{}", self.session_id);
        self.proposals
            .propose(
                self.project,
                self.session_id,
                &id,
                request,
                self.redactor,
                self.now,
            )
            .map_err(|_| ToolFailure("proposal refused"))?;
        *self.proposed = Some(id);
        Ok("Proposal recorded for operator review.".to_string())
    }
}

impl ToolHost for StudioTools<'_> {
    fn gates(&mut self) -> Gates {
        self.gates
    }

    /// Decisions arrive as separate requests, never through the host.
    fn approve(&mut self, _call: &DeclaredToolCall) -> ConsentDecision {
        ConsentDecision::Rejected
    }

    fn execute(&mut self, call: &DeclaredToolCall) -> Result<String, ToolFailure> {
        match call.name {
            AiToolName::ReadSearch => {
                let args: SearchArguments = arguments(call)?;
                self.search(bounded(&args.query)?)
            }
            AiToolName::ApiLookup => {
                let args: LookupArguments = arguments(call)?;
                self.members(bounded(&args.product_version)?, bounded(&args.query)?, None)
            }
            AiToolName::InspectSelection => {
                let args: InspectArguments = arguments(call)?;
                self.members(
                    bounded(&args.product_version)?,
                    "",
                    Some(bounded(&args.type_name)?),
                )
            }
            AiToolName::ProposePatch => self.propose(call),
            AiToolName::ValidateBuild | AiToolName::RunMacro | AiToolName::Terminal => {
                Err(ToolFailure("tool is not available"))
            }
        }
    }
}
