//! `GET /api/v1/cluster/backups/targets`: the backup targets that fail or cannot be read.
//!
//! Each has the state `GET /api/v1/projects/{project}/backups` gives it, so the cluster page and
//! the project page say the same.

use std::sync::Arc;

use futures_util::StreamExt as _;
use serde::Serialize;
use utoipa::ToSchema;
use zeabur_core::names::{LABEL_PROJECT, is_system_namespace};
use zeabur_modules::backups::{Coverage, CoverageState};

use crate::error::{ApiError, Problems};
use crate::extract::Json;
use crate::handlers::{AppState, Person};
use crate::projects::backups::ProjectBackups;

/// How many projects are read at the same time.
const CONCURRENCY: usize = 8;

/// The projects whose backups need a look.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ClusterBackupTargets {
    /// Projects with a failing or unreadable target, the most failing first.
    pub projects: Vec<ProjectBackupTargets>,
    /// How many projects were read.
    pub read: usize,
    /// Projects whose backups could not be read in full: the read failed, or the project's
    /// Backups tab names something in `unreadable`.
    pub unread: Vec<String>,
}

/// One project's failing and unreadable targets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ProjectBackupTargets {
    /// The project's namespace.
    pub project: String,
    /// Its targets that fail or cannot be read, failing ones first.
    pub targets: Vec<Coverage>,
}

/// The targets that fail or cannot be read, failing ones first.
fn needing_a_look(coverage: Vec<Coverage>) -> Vec<Coverage> {
    let mut targets: Vec<Coverage> = coverage
        .into_iter()
        .filter(|c| matches!(c.state, CoverageState::Failing | CoverageState::Unknown))
        .collect();
    targets.sort_by_key(|c| c.state != CoverageState::Failing);
    targets
}

fn failing(project: &ProjectBackupTargets) -> usize {
    project
        .targets
        .iter()
        .filter(|c| c.state == CoverageState::Failing)
        .count()
}

/// Every adopted project's failing and unreadable backup targets, read as the person.
#[utoipa::path(get, path = "/api/v1/cluster/backups/targets", tag = "cluster",
    operation_id = "getClusterBackupTargets",
    responses((status = 200, body = ClusterBackupTargets), Problems<401>))]
pub(crate) async fn get(
    axum::extract::State(state): axum::extract::State<AppState>,
    Person(cluster): Person,
) -> Result<Json<ClusterBackupTargets>, ApiError> {
    let components = crate::cluster::catalog::current(&state).await.components;
    let namespaces = cluster
        .namespaces()
        .await
        .map_err(|e| ApiError::from(e.into_problem("the list of namespaces")))?;
    let mut names: Vec<String> = namespaces
        .into_iter()
        .filter(|n| n.metadata.deletion_timestamp.is_none())
        .filter(|n| {
            n.metadata
                .labels
                .as_ref()
                .is_some_and(|l| l.contains_key(LABEL_PROJECT))
        })
        .filter_map(|n| n.metadata.name)
        .filter(|name| !is_system_namespace(name))
        .collect();
    names.sort();
    let read: Vec<(String, Result<ProjectBackups, ApiError>)> = futures_util::stream::iter(names)
        .map(|name| {
            let cluster = Arc::clone(&cluster);
            let components = Arc::clone(&components);
            async move {
                let backups =
                    crate::projects::backups::read(cluster.as_ref(), &components, &name).await;
                (name, backups)
            }
        })
        .buffered(CONCURRENCY)
        .collect()
        .await;
    let total = read.len();
    let mut projects = Vec::new();
    let mut unread = Vec::new();
    for (project, backups) in read {
        match backups {
            Ok(backups) => {
                if !backups.unreadable.is_empty() {
                    unread.push(project.clone());
                }
                let targets = needing_a_look(backups.coverage);
                if !targets.is_empty() {
                    projects.push(ProjectBackupTargets { project, targets });
                }
            }
            Err(_) => unread.push(project),
        }
    }
    projects.sort_by_key(|p| std::cmp::Reverse(failing(p)));
    Ok(Json(ClusterBackupTargets {
        projects,
        read: total,
        unread,
    }))
}
