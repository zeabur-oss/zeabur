//! What a plan reads before it deletes an object: what goes with it, the volume a claim
//! leaves behind, and what deleting a NetworkPolicy opens.

use std::collections::BTreeMap;

use zeabur_core::problem::{AppliedObject, FailedWrite, Kind, Problem, ProblemAt, Status};
use zeabur_kube::Cluster;
use zeabur_kube::k8s_openapi::api::core::v1::PersistentVolumeSpec;
use zeabur_model::WorkloadRef;
use zeabur_plan::json::read_at;
use zeabur_plan::{Change, Fetched, Input, PlanRequest, Reads, Target, Write};

use super::edits::edited_objects;
use super::{ProjectObjects, ReadObjects, ReviewedWrite, plan_problem};
use crate::error::ApiError;

/// The lists that say what uses an object: the pods and the workloads, whose templates and own
/// specs read ConfigMaps, Secrets and claims and whose pods Services select.
const USERS: [&str; 6] = [
    "pods",
    "deployments.apps",
    "statefulsets.apps",
    "daemonsets.apps",
    "jobs.batch",
    "cronjobs.batch",
];

/// `request` with each `delete` and `edit` that names its resource by kind, as an
/// [`ObjectReference`] does, named by the resource's plural instead, from the cluster's discovery.
/// A plural is lowercase [k8s-names], so a resource with an uppercase letter is a kind. A kind the
/// cluster does not serve stays, and reading the object fails as for any unknown resource.
///
/// [`ObjectReference`]: zeabur_model::ObjectReference
/// [k8s-names]: https://kubernetes.io/docs/concepts/overview/working-with-objects/names/#dns-label-names
pub(super) async fn with_plurals(
    cluster: &dyn Cluster,
    mut request: PlanRequest,
) -> Result<PlanRequest, ApiError> {
    let by_kind = |c: &Change| {
        matches!(c, Change::Delete { resource, .. } | Change::Edit { resource, .. }
            if resource.resource.chars().any(|ch| ch.is_ascii_uppercase()))
    };
    if !request.changes.iter().any(by_kind) {
        return Ok(request);
    }
    let served = cluster
        .served_resources()
        .await
        .map_err(|e| ApiError::from(e.into_problem("the cluster's APIs")))?;
    for change in &mut request.changes {
        if let Change::Delete { resource, .. } | Change::Edit { resource, .. } = change
            && let Some(found) = served.iter().find(|s| {
                let (group, version, kind) =
                    (&resource.group, &resource.version, &resource.resource);
                s.group == *group && s.version == *version && s.kind == *kind
            })
        {
            resource.resource.clone_from(&found.resource);
        }
    }
    Ok(request)
}

/// The lists of [`USERS`] in `unreadable`.
pub(super) fn unread_users(unreadable: &[Status]) -> Vec<String> {
    unreadable
        .iter()
        .map(Status::resource)
        .filter(|r| USERS.contains(&r.as_str()))
        .collect()
}

/// Refuses deleting a workload with what only it uses (`owned`) when the person may not list
/// what could use those objects (`unreadable`): an object a pod or workload they cannot see
/// uses would look as if only the workload used it.
pub(super) fn refuse_unread_users(
    request: &PlanRequest,
    unreadable: &[Status],
) -> Result<(), ApiError> {
    let unread = unread_users(unreadable);
    if unread.is_empty() {
        return Ok(());
    }
    let Some(at) = request.changes.iter().position(|c| {
        matches!(c, Change::Delete { resource, name, owned: true, .. }
            if zeabur_plan::workload_of(resource, name).is_some())
    }) else {
        return Ok(());
    };
    Err(ApiError::from(Problem {
        at: Some(ProblemAt {
            change: at,
            line: None,
            field: None,
        }),
        ..Problem::new(
            Kind::Forbidden,
            format!(
                "You may not list {} in this project, so Zeabur cannot tell what else uses the \
                 objects this service uses. Delete the service without them, or ask for the \
                 right to list them.",
                unread.join(", ")
            ),
        )
    }))
}

/// Whether `changes` delete an object with what goes with it (`owned`): what only a workload
/// uses, or what Zeabur made for a database.
pub(super) fn takes_dependents(changes: &[Change]) -> bool {
    changes.iter().any(|c| {
        matches!(
            c,
            Change::Delete { owned: true, .. }
                | Change::StopKeepingFile { .. }
                | Change::RemoveBuild { .. }
        )
    })
}

/// Refuses (`409`) a reviewed `DELETE` that `fresh`, the plan made again from the same changes
/// with the person's current rights, no longer makes. An object only the deleted service used
/// may be used by another service since the review, or come under Helm; each reviewed `DELETE`
/// still names its object's `uid` and `resourceVersion`, but neither changes when another object
/// starts to use it. A list the person can no longer read stops the fresh plan, before this
/// check. Only the reviewed writes are carried out: an object `fresh` deletes and the review did
/// not is left.
///
/// The check is not a transaction. Kubernetes has no write over several objects, and a `DELETE`
/// precondition covers only its own object, so a service that starts to use a ConfigMap,
/// Secret or claim after the fresh plan is read and before its `DELETE` still loses it.
pub(super) fn still_deleted(
    reviewed: &[ReviewedWrite],
    fresh: &[ReviewedWrite],
) -> Result<(), ApiError> {
    let deletes = |w: &&ReviewedWrite| matches!(w.write, Write::Delete { .. });
    let uid = |w: &ReviewedWrite| {
        let Write::Delete { uid, .. } = &w.write else {
            return None;
        };
        uid.clone()
    };
    let Some(stale) = reviewed.iter().filter(deletes).find(|r| {
        let same = |f: &&ReviewedWrite| f.target == r.target && uid(f) == uid(r);
        !fresh.iter().filter(deletes).any(|f| same(&f))
    }) else {
        return Ok(());
    };
    Err(ApiError::from(no_longer_goes(&stale.target)))
}

fn no_longer_goes(target: &Target) -> Problem {
    Problem::new(
        Kind::Conflict,
        format!(
            "{} {} no longer goes with this deletion. Review the plan again.",
            target.kind, target.name
        ),
    )
}

/// [`still_deleted`] for the rest of an apply of `changes` that stopped once `applied`, the first
/// of `writes`, were made: the service is gone, so each object that is left is asked for what else
/// uses it.
pub(super) async fn refuse_used(
    objects: &ProjectObjects<'_>,
    changes: &PlanRequest,
    writes: &[ReviewedWrite],
    applied: &[AppliedObject],
) -> Result<(), ApiError> {
    let ReadObjects {
        snapshot,
        http_routes,
        unreadable,
    } = objects.get().await?;
    let parts: Vec<(&Target, &Write)> = writes.iter().map(|w| (&w.target, &w.write)).collect();
    let (done, left) = parts
        .split_at_checked(applied.len())
        .unwrap_or((&parts, &[]));
    let deletions = PlanRequest {
        changes: left
            .iter()
            .filter(|(_, write)| matches!(write, Write::Delete { .. }))
            .map(|(target, _)| Change::delete(target.resource(), target.name.clone()))
            .collect(),
    };
    refuse_unread_users(changes, unreadable)?;
    let (read, ..) = edited_objects(objects.cluster, objects.project, &deletions, false).await?;
    let now = objects.read_at.to_string();
    let used = zeabur_plan::used_since(
        Input {
            http_routes,
            reads: &Reads {
                unreadable,
                objects: &read,
                owners: objects.owners().await?,
                ..Reads::default()
            },
            ..Input::new(snapshot, &now)
        },
        done,
        left,
    )
    .map_err(plan_problem)?;
    let Some((step, (target, write))) = used.and_then(|at| Some((done.len() + at, *left.get(at)?)))
    else {
        return Ok(());
    };
    let request = super::write_request(objects.project, target, write);
    Err(ApiError::from(Problem {
        failed: Some(FailedWrite {
            step,
            dry_run: true,
            object: zeabur_apply::effect(&request, None),
        }),
        applied: applied.to_vec(),
        ..no_longer_goes(target)
    }))
}

/// The objects `request` deletes, as `(resource, name)`.
pub(super) fn deleted(
    request: &PlanRequest,
) -> impl Iterator<Item = (&zeabur_plan::ResourceRef, &str)> {
    request.changes.iter().filter_map(|c| {
        if let Change::Delete { resource, name, .. } = c {
            Some((resource, name.as_str()))
        } else {
            None
        }
    })
}

/// The reclaim policy of the PersistentVolume of each claim `request` deletes, a deleted MongoDB's
/// data claims (also those the plan only offers) and a deleted service's claims included (`objects`
/// holds the MongoDB as read), as the person may read it [k8s-reclaim]; a volume they may not read
/// is left out, and the plan says the policy is unknown.
///
/// [k8s-reclaim]: https://kubernetes.io/docs/concepts/storage/persistent-volumes/#reclaiming
pub(super) async fn reclaim_policies(
    cluster: &dyn Cluster,
    request: &PlanRequest,
    snapshot: &zeabur_graph::Snapshot,
    owners: &[zeabur_graph::OwnerObject],
    http_routes: &[zeabur_model::http_route::HttpRoute],
    objects: &[Fetched],
) -> Result<BTreeMap<String, String>, ApiError> {
    let volumes = zeabur_kube::ResourceRef::new("", "v1", "persistentvolumes", "PersistentVolume");
    let mut claims: Vec<String> = Vec::new();
    let mut evidence = None;
    for change in &request.changes {
        if let Change::Delete {
            resource,
            name,
            owned: true,
            with,
            ..
        } = change
            && let Some(workload) = zeabur_plan::workload_of(resource, name)
        {
            let evidence = evidence.get_or_insert_with(|| zeabur_graph::evidence(snapshot));
            let (chosen, _) = zeabur_plan::owned(snapshot, evidence, http_routes, &workload)
                .choose(with.as_deref());
            claims.extend(
                chosen
                    .into_iter()
                    .filter(|(r, _)| r.resource == "persistentvolumeclaims")
                    .map(|(_, claim)| claim),
            );
        }
    }
    for (resource, name) in deleted(request) {
        if resource.group.is_empty() && resource.resource == "persistentvolumeclaims" {
            claims.push(name.to_owned());
        } else if let Some(found) = objects
            .iter()
            .find(|f| &f.resource == resource && f.name == name)
        {
            let data = zeabur_plan::data_claims(resource, &found.object, snapshot, owners)?;
            claims.extend(data.made);
            claims.extend(data.named);
        }
    }
    let mut out = BTreeMap::new();
    for name in &claims {
        let Some(volume) = snapshot
            .persistent_volume_claim(name)
            .and_then(|c| c.spec.as_ref())
            .and_then(|s| s.volume_name.clone())
        else {
            continue;
        };
        match cluster.get_object(&volumes, None, &volume).await {
            Ok(Some(found)) => {
                if let Some(policy) = read_at::<PersistentVolumeSpec>(&found.data, "/spec")?
                    .and_then(|spec| spec.persistent_volume_reclaim_policy)
                {
                    out.insert(volume, policy);
                }
            }
            Ok(None) => {}
            Err(error) if error.is_refused() || error.is_not_found() => {}
            Err(other) => {
                return Err(ApiError::from(
                    other.into_problem(&format!("PersistentVolume {volume}")),
                ));
            }
        }
    }
    Ok(out)
}

/// What deleting each NetworkPolicy of `names` opens, from the project's policies as the person
/// reads them (`zeabur_modules::network_policy::opened_without`), in order; none for a policy
/// whose removal opens nothing, and none at all when the policies could not be read. The
/// project is projected and its policies read once, whatever the number of names.
pub(super) async fn network_policies_opened(
    cluster: &dyn Cluster,
    snapshot: &zeabur_graph::Snapshot,
    names: &[&str],
) -> Result<Vec<zeabur_plan::Warning>, ApiError> {
    if names.is_empty() {
        return Ok(Vec::new());
    }
    let project = zeabur_graph::project(snapshot);
    let mut unreadable = Vec::new();
    let Some(facts) = crate::projects::network_policy::read(
        cluster,
        snapshot,
        &project.connections,
        &mut unreadable,
    )
    .await?
    else {
        return Ok(Vec::new());
    };
    let by_id: BTreeMap<String, WorkloadRef> = zeabur_graph::workloads(snapshot)
        .into_iter()
        .map(|w| {
            (
                zeabur_model::id::service(&snapshot.namespace, w.kind(), w.name()),
                w.reference(),
            )
        })
        .collect();
    let refs = |ids: &[String]| -> Vec<WorkloadRef> {
        ids.iter().filter_map(|id| by_id.get(id).cloned()).collect()
    };
    let mut out = Vec::new();
    for &name in names {
        let opened = zeabur_modules::network_policy::opened_without(facts.input(), name);
        let connections: Vec<zeabur_plan::ConnectionRef> = opened
            .connections
            .iter()
            .filter_map(|(from, to)| {
                Some(zeabur_plan::ConnectionRef {
                    from: by_id.get(from)?.clone(),
                    to: by_id.get(to)?.clone(),
                })
            })
            .collect();
        let (ingress, egress) = (refs(&opened.ingress), refs(&opened.egress));
        if ingress.is_empty() && egress.is_empty() && connections.is_empty() {
            continue;
        }
        out.push(zeabur_plan::Warning::NetworkPolicyRemoved {
            policy: name.to_owned(),
            ingress_opened: ingress,
            egress_opened: egress,
            connections_opened: connections,
        });
    }
    Ok(out)
}

/// A warning for each port the request opens to the internet whose pods a NetworkPolicy keeps
/// the internet from (`zeabur_modules::network_policy::blocks_internet`). The policies are read
/// once, and only when the request opens a port; none when they could not be read.
pub(super) async fn public_ports_blocked(
    cluster: &dyn Cluster,
    snapshot: &zeabur_graph::Snapshot,
    request: &PlanRequest,
) -> Result<Vec<zeabur_plan::Warning>, ApiError> {
    let opened: Vec<&zeabur_plan::PublicPortChange> = request
        .changes
        .iter()
        .filter_map(|c| {
            if let Change::PublicPort(public) = c
                && !public.remove
            {
                Some(public)
            } else {
                None
            }
        })
        .collect();
    if opened.is_empty() {
        return Ok(Vec::new());
    }
    let project = zeabur_graph::project(snapshot);
    let mut unreadable = Vec::new();
    let Some(facts) = crate::projects::network_policy::read(
        cluster,
        snapshot,
        &project.connections,
        &mut unreadable,
    )
    .await?
    else {
        return Ok(Vec::new());
    };
    Ok(opened
        .into_iter()
        .filter_map(|public| {
            let id = zeabur_model::id::service(
                &snapshot.namespace,
                public.workload.kind,
                &public.workload.name,
            );
            let policies = zeabur_modules::network_policy::blocks_internet(facts.input(), &id)?;
            Some(zeabur_plan::Warning::PublicPortBlocked {
                workload: public.workload.clone(),
                port: public.port,
                protocol: public.protocol,
                policies,
            })
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn unreadable(resource: &str) -> Status {
        let (kind, group) = resource.split_once('.').unwrap_or((resource, ""));
        Status::forbidden(group, kind, "forbidden")
    }

    fn delete(owned: bool) -> PlanRequest {
        serde_json::from_value(json!({"changes": [{
            "op": "delete",
            "resource": {"group": "apps", "version": "v1", "resource": "deployments"},
            "name": "web",
            "owned": owned
        }]}))
        .unwrap()
    }

    /// A pod the person cannot see may use what only the service seems to use.
    #[test]
    fn an_owned_deletion_needs_the_pods_and_workloads_listed() {
        let pods = [unreadable("pods")];
        assert!(refuse_unread_users(&delete(true), &pods).is_err());
        assert!(refuse_unread_users(&delete(false), &pods).is_ok());
        assert!(refuse_unread_users(&delete(true), &[unreadable("secrets")]).is_ok());
        assert!(refuse_unread_users(&delete(true), &[]).is_ok());
    }
}
