//! Before a plan opens a database or object store to the internet, whether it can be
//! ([`zeabur_modules::internet`]): read as the person, now, so a password taken off since the
//! page was read still refuses it.

use zeabur_core::message::Message;
use zeabur_core::problem::{Kind, Problem, ProblemAt};
use zeabur_graph::{OwnerGraph, Snapshot};
use zeabur_kube::Cluster;
use zeabur_kube::k8s_openapi::jiff::Timestamp;
use zeabur_modules::databases::DatabaseProvider;
use zeabur_modules::internet::{Internet, NotOffered};
use zeabur_modules::seaweedfs::SEAWEEDS;
use zeabur_plan::{Change, PlanRequest, PortOwner, PublicPortChange, ResourceRef, RootRef};

use crate::error::ApiError;
use crate::projects::volume_backups::missing;
use crate::projects::{databases, object_storage};

/// Refuses each port of a database or object store that `request` opens and that is not the one
/// it offers, also when the request names the operator's workload in its place.
pub(super) async fn refuse_unprotected(
    cluster: &dyn Cluster,
    project: &str,
    request: &PlanRequest,
    snapshot: &Snapshot,
    now: Timestamp,
) -> Result<(), ApiError> {
    for (at, change) in request.changes.iter().enumerate() {
        let Change::PublicPort(public) = change else {
            continue;
        };
        if public.remove {
            continue;
        }
        let root = match &public.owner {
            PortOwner::Root { root } => root.clone(),
            PortOwner::Workload { .. } => match root_of(snapshot, &public.service) {
                Some(root) => root,
                None => continue,
            },
        };
        let offered = read(cluster, project, &root, now).await?;
        if let Some(problem) = refusal(&root, public, &offered) {
            return Err(ApiError::from(Problem {
                at: Some(ProblemAt {
                    change: at,
                    line: None,
                    field: None,
                }),
                ..problem
            }));
        }
    }
    Ok(())
}

/// The database or object store whose operator made Service `name`.
fn root_of(snapshot: &Snapshot, name: &str) -> Option<RootRef> {
    let service = snapshot
        .services
        .iter()
        .find(|s| s.metadata.name.as_deref() == Some(name))?;
    OwnerGraph::references(&service.metadata)
        .iter()
        .find_map(|owner| {
            let resource = DatabaseProvider::of(&owner.api_version, &owner.kind)
                .map(|provider| provider.clusters)
                .or_else(|| {
                    let (group, _) = owner.api_version.split_once('/')?;
                    (group == SEAWEEDS.group && owner.kind == SEAWEEDS.kind).then_some(SEAWEEDS)
                })?;
            Some(RootRef {
                resource: ResourceRef {
                    group: resource.group.to_owned(),
                    version: resource.version.to_owned(),
                    resource: resource.resource.to_owned(),
                },
                name: owner.name.clone(),
            })
        })
}

async fn read(
    cluster: &dyn Cluster,
    project: &str,
    root: &RootRef,
    now: Timestamp,
) -> Result<Internet, ApiError> {
    let absent = || {
        missing(
            project,
            &format!("{} {}", root.resource.resource, root.name),
        )
    };
    let provider = DatabaseProvider::of_resource(&root.resource.group, &root.resource.resource);
    let internet = if let Some(provider) = provider {
        databases::read_found(cluster, &[], project, |p| std::ptr::eq(p, provider))
            .await
            .map_err(|e| ApiError::from(e.into_problem(&format!("databases of {project}"))))?
            .items
            .into_iter()
            .find(|d| d.name == root.name)
            .map(|d| d.internet)
    } else {
        object_storage::read(cluster, &[], project, now)
            .await?
            .items
            .into_iter()
            .find(|s| s.name == root.name)
            .map(|s| s.internet)
    };
    internet.ok_or_else(absent)
}

fn refusal(root: &RootRef, public: &PublicPortChange, offered: &Internet) -> Option<Problem> {
    let (code, detail, key) = match offered {
        Internet::Offered(opening)
            if opening.service == public.service && i32::from(opening.port) == public.port =>
        {
            return None;
        }
        Internet::Offered(_) => (
            "not_its_port",
            "The port is not the one it is reached at.",
            "notItsPort",
        ),
        Internet::Refused { reason } => match reason {
            NotOffered::NoPassword => (
                "no_password",
                "No password protects it, so anyone could read and change the data.",
                "noPassword",
            ),
            NotOffered::SeveralMembers => (
                "several_members",
                "It has several replicas, and one address does not lead to the primary.",
                "severalMembers",
            ),
            NotOffered::Unmanaged => (
                "unmanaged",
                "Another tool manages it, so Zeabur does not open it.",
                "unmanaged",
            ),
            NotOffered::Unread => (
                "unread",
                "Its settings do not read, so nothing says that a password protects it.",
                "unread",
            ),
        },
    };
    Some(Problem {
        code: Some(code.to_owned()),
        summary: Message::new(&format!("problem.summary.internet.{key}"))
            .with("name", root.name.clone()),
        ..Problem::new(
            Kind::Refused,
            format!("{} is not opened to the internet. {detail}", root.name),
        )
    })
}

/// Whether the cluster keeps to the addresses `request` limits a port to
/// ([`crate::cluster::limits_port_sources`]); not asked when it limits none.
pub(super) async fn source_ranges(
    cluster: &dyn Cluster,
    request: &PlanRequest,
) -> Result<bool, ApiError> {
    let limited = request.changes.iter().any(
        |change| matches!(change, Change::PublicPort(public) if !public.source_ranges.is_empty()),
    );
    if !limited {
        return Ok(false);
    }
    let version = cluster
        .version()
        .await
        .map_err(|e| ApiError::from(e.into_problem("the cluster's version")))?;
    Ok(crate::cluster::limits_port_sources(&version))
}
