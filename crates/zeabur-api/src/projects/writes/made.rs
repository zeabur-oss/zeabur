//! What a plan reads before it deletes a database with what Zeabur made for it (`Delete { owned:
//! true }` on a database or an object store): the objects of the kinds Zeabur makes for a
//! database (`zeabur_modules::databases::MADE`) that carry
//! one of [`LABELS`], and the project's databases and object stores, which may still name one of
//! them. A refused list is named in the plan; a resource the cluster does not serve has nothing to
//! list.
//!
//! Before it restarts a database (`RestartRoot`), the plan checks that its operator restarts on
//! the restart annotation (`zeabur_modules::databases::DatabaseProvider::restart`). Before it
//! names one (`SetRootDisplayName`), it checks that Zeabur shows the object as a database or an
//! object store.

use zeabur_apply::refusals::already_exist;
use zeabur_core::problem::{Kind, Problem, ProblemAt};
use zeabur_graph::{Snapshot, controller_of};
use zeabur_kube::{Cluster, DynamicObject};
use zeabur_modules::databases::{DatabaseProvider, MADE, PROVIDERS};
use zeabur_modules::seaweedfs::{CREDENTIALS, SEAWEEDS};
use zeabur_modules::{Read, cloudnative_pg};
use zeabur_plan::json::meta_of;
use zeabur_plan::made::{LABELS, MadeReads};
use zeabur_plan::{Change, Fetched, Plan, PlanRequest, ResourceRef, Write};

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
                    .is_some_and(|labels| LABELS.iter().any(|l| labels.contains_key(*l)))
                {
                    reads.objects.push(object);
                }
            }
        }
    }
    for read in PROVIDERS.iter().map(|p| &p.clusters).chain([&SEAWEEDS]) {
        if let Some(objects) = listed(cluster, project, read, &mut reads.unlisted).await? {
            reads.roots.extend(objects);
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
            error.into_problem(&format!("the {} of the project", read.resource)),
        )),
    }
}

pub(super) fn plan_resource(read: &Read) -> ResourceRef {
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

/// Refuses (`409`) a new `PostgreSQL` database when another database, a store or a key has the
/// Secret of its password. `CloudNativePG` would set the password in that Secret as its own, or
/// never start [cnpg-secret].
///
/// [cnpg-secret]: https://github.com/cloudnative-pg/cloudnative-pg/blob/v1.31.0/internal/management/controller/instance_controller.go#L1575-L1616
pub(super) fn refuse_taken_secret(
    plan: &Plan,
    snapshot: &Snapshot,
    project: &str,
) -> Result<(), ApiError> {
    for object in plan.objects.iter().filter(|o| o.target.kind == "Cluster") {
        let Write::Create { body, .. } = &object.write else {
            continue;
        };
        let Some(secret) = serde_json::from_value(body.clone())
            .ok()
            .and_then(|cluster| cloudnative_pg::made_secret(&cluster))
        else {
            continue;
        };
        let taken = snapshot.secret(&secret).is_some_and(|found| {
            let labels = found.metadata.labels.as_ref();
            controller_of(&found.metadata).map_or_else(
                || labels.is_some_and(|labels| LABELS.iter().any(|l| labels.contains_key(*l))),
                // A plan that stopped part way may have made the database and its Secret.
                |owner| owner.kind != "Cluster" || owner.name != object.target.name,
            )
        });
        if taken {
            return Err(already_exist(&format!("Secret {secret}"), project).into());
        }
    }
    Ok(())
}

/// Refuses to restart an object whose operator does not restart on the restart annotation, and to
/// name one that is neither a database nor an object store.
pub(super) fn refuse_unknown_roots(request: &PlanRequest) -> Result<(), ApiError> {
    for (at, change) in request.changes.iter().enumerate() {
        if let Change::Delete {
            resource,
            name,
            owned: true,
            ..
        } = change
            && zeabur_plan::workload_of(resource, name).is_none()
            && !titled(resource)
            && *resource != plan_resource(&CREDENTIALS)
        {
            return Err(ApiError::from(Problem {
                at: Some(ProblemAt {
                    change: at,
                    line: None,
                    field: Some("owned".to_owned()),
                }),
                summary: zeabur_model::Message::new("problem.summary.ownedUnsupported"),
                ..Problem::new(
                    Kind::Refused,
                    "Only workloads, databases, object stores and their access keys support `owned`. Leave it out to delete this object.",
                )
            }));
        }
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
