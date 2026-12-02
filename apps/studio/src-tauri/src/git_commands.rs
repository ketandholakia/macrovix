//! Read-only, main-window-only Git inspection for registered project workspaces.

use crate::{Studio, workbench_commands};
use macrovix_workbench::git::{GitDiff, GitFileStatus, GitInspectionError};
use serde::Deserialize;
use std::path::PathBuf;
use tauri::{State, WebviewWindow};

const MAX_PROJECT_ID: usize = 64;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct GitProjectArgs {
    project_id: String,
    #[serde(default)]
    selected_paths: Vec<String>,
}

fn validate_args(args: &GitProjectArgs) -> Result<(), &'static str> {
    if args.project_id.trim().is_empty() || args.project_id.len() > MAX_PROJECT_ID {
        return Err("The project identity is outside the accepted bounds.");
    }
    Ok(())
}

async fn authorized_root(
    window: &WebviewWindow,
    studio: &Studio,
    args: GitProjectArgs,
) -> Result<PathBuf, &'static str> {
    if window.label() != "main" {
        return Err("Git inspection is available only in the main Studio window.");
    }
    validate_args(&args)?;
    workbench_commands::authorize_workbench(studio, false).await?;
    let service = workbench_commands::project_service(studio, &args.project_id).await?;
    let root = service
        .workspace_root()
        .canonicalize()
        .map_err(|_| "The project workspace could not be located.")?;
    let projects_root = studio
        .data_directory
        .join("projects")
        .canonicalize()
        .map_err(|_| "The project workspace could not be located.")?;
    if !root.starts_with(projects_root) {
        return Err("The project workspace is outside the registered workspace.");
    }
    Ok(root)
}

fn public_error(error: GitInspectionError) -> &'static str {
    error.as_str()
}

#[tauri::command]
pub(crate) async fn git_status(
    window: WebviewWindow,
    studio: State<'_, Studio>,
    args: GitProjectArgs,
) -> Result<Vec<GitFileStatus>, &'static str> {
    let root = authorized_root(&window, &studio, args).await?;
    tauri::async_runtime::spawn_blocking(move || {
        macrovix_workbench::git::inspect_status(&root).map_err(public_error)
    })
    .await
    .map_err(|_| "Git inspection could not be completed.")?
}

#[tauri::command]
pub(crate) async fn git_diff(
    window: WebviewWindow,
    studio: State<'_, Studio>,
    args: GitProjectArgs,
) -> Result<GitDiff, &'static str> {
    let selected_paths = args.selected_paths.clone();
    let root = authorized_root(&window, &studio, args).await?;
    tauri::async_runtime::spawn_blocking(move || {
        let mut diff = macrovix_workbench::git::inspect_diff(&root).map_err(public_error)?;
        diff.recovery_required =
            macrovix_workbench::git::mutation::mutation_recovery_required(&root)
                .map_err(|error| error.as_str())?;
        if !diff.recovery_required {
            diff.mutation_snapshot = Some(
                macrovix_workbench::git::mutation::mutation_preview(&root, &selected_paths)
                    .map_err(|error| error.as_str())?,
            );
        }
        Ok(diff)
    })
    .await
    .map_err(|_| "Git inspection could not be completed.")?
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn request_is_strict_and_bounded_without_accepting_paths() {
        assert!(
            serde_json::from_value::<GitProjectArgs>(json!({
                "projectId": "project-one"
            }))
            .is_ok()
        );
        assert!(
            serde_json::from_value::<GitProjectArgs>(json!({
                "projectId": "project-one",
                "path": "C:/outside"
            }))
            .is_err()
        );
        let long = serde_json::from_value::<GitProjectArgs>(json!({
            "projectId": "x".repeat(MAX_PROJECT_ID + 1)
        }))
        .unwrap();
        assert!(validate_args(&long).is_err());
    }
}
