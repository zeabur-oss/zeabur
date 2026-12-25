//! What a plan reads before it deletes a database with what Zeabur made for it (`Delete { owned:
//! true }` on an object that is not a workload): the objects of the kinds Zeabur makes for a
//! database (`zeabur_modules::databases::MADE`) that carry
//! [`DATABASE_LABEL`], and the project's databases, which may still name one of them. A refused
//! list is named in the plan; a resource the cluster does not serve has nothing to list.
//!
//! Before it restarts a database (`RestartRoot`), the plan checks that its operator restarts on
//! the restart annotation (`zeabur_modules::databases::DatabaseProvider::restart`). Before it
//! names one (`SetRootDisplayName`) or opens one to the internet (`PublicPort`), it checks that
//! Zeabur shows the object as a database or an object store.

use zeabur_core::problem::{Kind, Problem, ProblemAt};
use zeabur_kube::{Cluster, DynamicObject};
use zeabur_modules::Read;
use zeabur_modules::databases::{DatabaseProvider, MADE, PROVIDERS};
use zeabur_modules::seaweedfs::SEAWEEDS;
use zeabur_plan::json::meta_of;
use zeabur_plan::made::{DATABASE_LABEL, MadeReads};
use zeabur_plan::{Change, Fetched, PlanRequest, PortOwner, PublicPortChange, ResourceRef};

use crate::error::ApiError;

/// What deleting a database with what Zeabur made for it reads; `None` when not `wanted`.
pub(super) async fn made_reads(
    cluster: &dyn Cluster,
    project: &str,
    wanted: bool,
) -> Result<Option<MadeReads>, ApiError> {
    if !wanted {
        return Ok(None);
    }
    let mut reads = MadeReads::default();
    for read in &MADE {
        if let Some(objects) = listed(cluster, project, read, &mut reads.unlisted).await? {
            for object in objects {
                if meta_of(&object.object)?
                    .labels
                    .is_some_and(|labels| labels.contains_key(DATABASE_LABEL))
                {
                    reads.objects.push(object);
                }
            }
        }
    }
    for provider in &PROVIDERS {
        if let Some(objects) =
            listed(cluster, project, &provider.clusters, &mut reads.unlisted).await?
        {
            reads.databases.extend(objects);
        }
    }
    Ok(Some(reads))
}

/// The objects `read` lists in `project`, typed; `None` when the cluster does not serve it, or
/// when the person may not list it, which `unlisted` then names.
async fn listed(
    cluster: &dyn Cluster,
    project: &str,
    read: &Read,
    unlisted: &mut Vec<ResourceRef>,
) -> Result<Option<Vec<Fetched>>, ApiError> {
    let resource = plan_resource(read);
    match cluster.list_objects(&read.resource(), Some(project)).await {
        Ok(found) => Ok(found.map(|objects| {
            objects
                .into_iter()
                .filter_map(|o| fetched(read, &resource, o))
                .collect()
        })),
        Err(error) if error.is_refused() => {
            unlisted.push(resource);
            Ok(None)
        }
        Err(error) => Err(ApiError::from(
            error.into_problem(&format!("{} labelled {DATABASE_LABEL}", read.resource)),
        )),
    }
}

fn plan_resource(read: &Read) -> ResourceRef {
    ResourceRef {
        group: read.group.to_owned(),
        version: read.version.to_owned(),
        resource: read.resource.to_owned(),
    }
}

/// `object` as the plan reads it, with the `apiVersion` and `kind` a list leaves out of its
/// items.
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
fn fetched(read: &Read, resource: &ResourceRef, object: DynamicObject) -> Option<Fetched> {
    let name = object.metadata.name.clone()?;
    let mut value = serde_json::to_value(object).ok()?;
    let fields = value.as_object_mut()?;
    fields.insert("apiVersion".to_owned(), resource.api_version().into());
    fields.insert("kind".to_owned(), read.kind.into());
    Some(Fetched {
        resource: resource.clone(),
        name,
        object: value,
    })
}

/// Refuses to restart an object whose operator does not restart on the restart annotation, and to
/// name or open one that is neither a database nor an object store.
pub(super) fn refuse_unknown_roots(request: &PlanRequest) -> Result<(), ApiError> {
    for (at, change) in request.changes.iter().enumerate() {
        let refusal = if let Change::RestartRoot { resource, name } = change
            && !restarts(resource)
        {
            format!(
                "Zeabur does not know how to restart {} {name}: its operator does not restart on \
                 the kubectl.kubernetes.io/restartedAt annotation.",
                resource.resource
            )
        } else if let Change::SetRootDisplayName { resource, name, .. } = change
            && !titled(resource)
        {
            format!(
                "Zeabur shows no display name for {} {name}: it is neither a database nor an \
                 object store.",
                resource.resource
            )
        } else if let Change::PublicPort(PublicPortChange {
            owner: PortOwner::Root { root },
            ..
        }) = change
            && !titled(&root.resource)
        {
            format!(
                "Zeabur opens no port of {} {}: it is neither a database nor an object store.",
                root.resource.resource, root.name
            )
        } else {
            continue;
        };
        return Err(ApiError::from(Problem {
            at: Some(ProblemAt {
                change: at,
                line: None,
                field: None,
            }),
            ..Problem::new(Kind::Invalid, refusal)
        }));
    }
    Ok(())
}

fn restarts(resource: &ResourceRef) -> bool {
    DatabaseProvider::of_resource(&resource.group, &resource.resource).is_some_and(|p| p.restart)
}

fn titled(resource: &ResourceRef) -> bool {
    DatabaseProvider::of_resource(&resource.group, &resource.resource).is_some()
        || *resource == plan_resource(&SEAWEEDS)
}
