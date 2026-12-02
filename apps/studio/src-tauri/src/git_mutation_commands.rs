//! Explicit local Git mutations. Tauri capability grants are only one gate;
//! every service authorization callback rechecks trust and the live grant.

use crate::{BROKER_ACTOR, Studio, WORKSPACE, workbench_commands};
use macrovix_database::Store;
use macrovix_security::{Scope, allows};
use macrovix_workbench::git::mutation::{
    GitCommitResult, GitFilePrecondition, GitMutationAuthorizer, GitMutationError,
    GitMutationScope, GitStageResult, commit_staged, stage_selected,
};
use serde::Deserialize;
use std::{path::PathBuf, time::SystemTime};
use tauri::{State, WebviewWindow};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct StageArgs {
    project_id: String,
    expected_state_token: String,
    selected_files: Vec<GitFilePrecondition>,
    confirmed: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct CommitArgs {
    project_id: String,
    expected_state_token: String,
    expected_author: String,
    message: String,
    confirmed: bool,
}

struct LiveGitAuthorizer {
    store: Store,
    project_id: String,
    data_directory: PathBuf,
    expected_root: PathBuf,
}

impl GitMutationAuthorizer for LiveGitAuthorizer {
    fn authorize(
        &self,
        scope: &GitMutationScope,
        repository_identity: &str,
    ) -> Result<(), GitMutationError> {
        if scope.workspace_id != WORKSPACE
            || scope.project_id != self.project_id
            || repository_identity.is_empty()
        {
            return Err(GitMutationError::AuthorizationDenied);
        }
        let permitted = tauri::async_runtime::block_on(async {
            let result: Result<bool, ()> = async {
                let known = self
                    .store
                    .workspace_known(WORKSPACE)
                    .await
                    .map_err(|_| ())?;
                let project = macrovix_workbench::WorkbenchStore::new(&self.store)
                    .project_in_workspace(&self.project_id, WORKSPACE)
                    .await
                    .map_err(|_| ())?;
                let Some(project) = project else {
                    return Ok(false);
                };
                let registered_root = std::path::Path::new(&project.manifest_path)
                    .parent()
                    .map(|path| self.data_directory.join(path));
                let trust = self.store.trust(WORKSPACE).await.map_err(|_| ())?;
                let grant = self
                    .store
                    .active_grant(
                        BROKER_ACTOR,
                        WORKSPACE,
                        Scope::WorkbenchWrite,
                        SystemTime::now(),
                    )
                    .await
                    .map_err(|_| ())?;
                let root_matches = registered_root
                    .and_then(|path| path.canonicalize().ok())
                    .is_some_and(|path| path == self.expected_root);
                Ok(known
                    && root_matches
                    && allows(
                        trust,
                        grant.as_ref(),
                        BROKER_ACTOR,
                        WORKSPACE,
                        Scope::WorkbenchWrite,
                        SystemTime::now(),
                    ))
            }
            .await;
            result
        })
        .unwrap_or(false);
        if permitted {
            Ok(())
        } else {
            Err(GitMutationError::AuthorizationDenied)
        }
    }
}

async fn authorized_mutation(
    window: &WebviewWindow,
    studio: &Studio,
    project_id: &str,
) -> Result<(PathBuf, LiveGitAuthorizer), &'static str> {
    if window.label() != "main" {
        return Err("Git mutation is available only in the main Studio window.");
    }
    if project_id.trim().is_empty() || project_id.len() > 64 {
        return Err("The project identity is outside the accepted bounds.");
    }
    workbench_commands::authorize_workbench(studio, true).await?;
    let service = workbench_commands::project_service(studio, project_id).await?;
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
    Ok((
        root.clone(),
        LiveGitAuthorizer {
            store: studio.store.clone(),
            project_id: project_id.to_owned(),
            data_directory: studio.data_directory.clone(),
            expected_root: root,
        },
    ))
}

fn public_error(error: GitMutationError) -> &'static str {
    error.as_str()
}

#[tauri::command]
pub(crate) async fn git_stage(
    window: WebviewWindow,
    studio: State<'_, Studio>,
    args: StageArgs,
) -> Result<GitStageResult, &'static str> {
    let project_id = args.project_id.clone();
    let (root, authorizer) = authorized_mutation(&window, &studio, &project_id).await?;
    let scope = GitMutationScope {
        workspace_id: WORKSPACE.to_string(),
        project_id,
    };
    tauri::async_runtime::spawn_blocking(move || {
        stage_selected(
            &root,
            &scope,
            &args.expected_state_token,
            &args.selected_files,
            args.confirmed,
            &authorizer,
        )
        .map_err(public_error)
    })
    .await
    .map_err(|_| "Git staging could not be completed.")?
}

#[tauri::command]
pub(crate) async fn git_commit(
    window: WebviewWindow,
    studio: State<'_, Studio>,
    args: CommitArgs,
) -> Result<GitCommitResult, &'static str> {
    let project_id = args.project_id.clone();
    let (root, authorizer) = authorized_mutation(&window, &studio, &project_id).await?;
    let scope = GitMutationScope {
        workspace_id: WORKSPACE.to_string(),
        project_id,
    };
    tauri::async_runtime::spawn_blocking(move || {
        commit_staged(
            &root,
            &scope,
            &args.expected_state_token,
            &args.expected_author,
            &args.message,
            args.confirmed,
            &authorizer,
        )
        .map_err(public_error)
    })
    .await
    .map_err(|_| "The local Git commit could not be completed.")?
}

#[cfg(test)]
mod tests {
    use super::*;
    use macrovix_platform_core::WorkspaceTrust;

    #[tokio::test]
    async fn live_authorizer_rechecks_project_trust_grant_expiry_and_revocation() {
        let nonce = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let directory = std::env::temp_dir().join(format!("mvx-git-auth-{nonce}"));
        let db_path = directory.join("studio.sqlite3");
        let project_root = directory.join("projects").join("p");
        std::fs::create_dir_all(&project_root).unwrap();
        std::fs::write(project_root.join("macrovix.json"), "{}").unwrap();
        let store = Store::open(&db_path).await.unwrap();
        store
            .register_workspace(WORKSPACE, &directory)
            .await
            .unwrap();
        store
            .set_trust(WORKSPACE, WorkspaceTrust::Trusted)
            .await
            .unwrap();
        let projects = macrovix_workbench::WorkbenchStore::new(&store);
        projects
            .register_project(
                WORKSPACE,
                "project-p",
                "Project P",
                "projects/p/macrovix.json",
            )
            .await
            .unwrap();
        let authorizer = LiveGitAuthorizer {
            store: store.clone(),
            project_id: "project-p".to_string(),
            data_directory: directory.clone(),
            expected_root: project_root.canonicalize().unwrap(),
        };
        let scope = GitMutationScope {
            workspace_id: WORKSPACE.to_string(),
            project_id: "project-p".to_string(),
        };
        async fn authorize_blocking(
            authorizer: &LiveGitAuthorizer,
            scope: &GitMutationScope,
        ) -> Result<(), GitMutationError> {
            let authorizer = LiveGitAuthorizer {
                store: authorizer.store.clone(),
                project_id: authorizer.project_id.clone(),
                data_directory: authorizer.data_directory.clone(),
                expected_root: authorizer.expected_root.clone(),
            };
            let scope = scope.clone();
            tauri::async_runtime::spawn_blocking(move || {
                authorizer.authorize(&scope, "repo-identity")
            })
            .await
            .unwrap()
        }
        assert_eq!(
            authorize_blocking(&authorizer, &scope).await,
            Err(GitMutationError::AuthorizationDenied)
        );
        let grant = store
            .issue_grant(
                BROKER_ACTOR,
                WORKSPACE,
                Scope::WorkbenchWrite,
                SystemTime::now() + std::time::Duration::from_secs(60),
            )
            .await
            .unwrap();
        assert!(authorize_blocking(&authorizer, &scope).await.is_ok());
        store
            .set_trust(WORKSPACE, WorkspaceTrust::Restricted)
            .await
            .unwrap();
        assert_eq!(
            authorize_blocking(&authorizer, &scope).await,
            Err(GitMutationError::AuthorizationDenied)
        );
        store
            .set_trust(WORKSPACE, WorkspaceTrust::Trusted)
            .await
            .unwrap();
        assert!(authorize_blocking(&authorizer, &scope).await.is_ok());
        store.revoke_grant(grant).await.unwrap();
        assert_eq!(
            authorize_blocking(&authorizer, &scope).await,
            Err(GitMutationError::AuthorizationDenied)
        );
        let expired = store
            .issue_grant(
                BROKER_ACTOR,
                WORKSPACE,
                Scope::WorkbenchWrite,
                SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1),
            )
            .await
            .unwrap();
        assert_eq!(
            authorize_blocking(&authorizer, &scope).await,
            Err(GitMutationError::AuthorizationDenied)
        );
        store.revoke_grant(expired).await.unwrap();
        let wrong_workspace = GitMutationScope {
            workspace_id: "other".to_string(),
            project_id: "project-p".to_string(),
        };
        assert_eq!(
            authorize_blocking(&authorizer, &wrong_workspace).await,
            Err(GitMutationError::AuthorizationDenied)
        );
        store.close().await;
        let _ = std::fs::remove_dir_all(directory);
    }
}
