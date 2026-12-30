//! What a plan reads before it edits an object as YAML, deletes it or restarts it: the object
//! itself. The same for the Zeabur Builder `Build` it builds again, changes the options of, or
//! tells of Keel. A plan that sets or removes a service's `Build`, or deletes a service with what
//! it uses, reads every `Build` of the project: whether the service has one, and which others read
//! its credentials or make its images.

use zeabur_kube::{Cluster, ClusterError, ClusterExt as _};
use zeabur_plan::servers::ServersChange;
use zeabur_plan::{Change, Fetched, PlanRequest, ResourceRef, ResumedObject, left_deletions};

use crate::error::{ApiError, get_read, list_read, read_problem};

/// The objects `request` edits as YAML or deletes, those that the apply of `resume` was still to
/// delete, and the project's `Build`s when `with_builds`. One that is in `listed` is not read
/// again. The separate `BuildRun` list is absent when it was not read. The flag distinguishes
/// refusal from an absent Builder.
///
/// A Secret is read with its values hidden ([`zeabur_kube::ResourceRef::is_secret`]): the plan
/// takes the values from what the person revealed, and never needs them for its other fields.
/// A ConfigMap or Secret the person may list but not read is left to the plan, which takes it
/// from the project's objects.
pub(super) async fn edited_objects(
    cluster: &dyn Cluster,
    project: &str,
    request: &PlanRequest,
    resume: &[ResumedObject],
    with_builds: bool,
    listed: &[Fetched],
) -> Result<(Vec<Fetched>, Option<Vec<Fetched>>, bool), ApiError> {
    let mut runs = None;
    let mut builds_refused = false;
    let mut out: Vec<Fetched> = Vec::new();
    let builds = zeabur_plan::builds::builds();
    let left: Vec<(ResourceRef, &str)> = left_deletions(resume)
        .map(|o| (o.resource(), o.target.name.as_str()))
        .collect();
    let asked = request.changes.iter().filter_map(|c| edited(c, &builds));
    for (resource, name) in asked.chain(left.iter().map(|(resource, name)| (resource, *name))) {
        if out
            .iter()
            .any(|f| f.resource == *resource && f.name == name)
        {
            continue;
        }
        if let Some(found) = listed
            .iter()
            .find(|f| f.resource == *resource && f.name == name)
        {
            out.push(found.clone());
            continue;
        }
        let kind = if resource.group.is_empty() && resource.resource == "secrets" {
            "Secret"
        } else {
            ""
        };
        let reference = zeabur_kube::ResourceRef::new(
            &resource.group,
            &resource.version,
            &resource.resource,
            kind,
        );
        let read = cluster
            .find_object(&reference, Some(project), name)
            .await
            .and_then(|found| {
                found
                    .map(serde_json::to_value)
                    .transpose()
                    .map_err(|e| ClusterError::Decode(e.to_string()))
            });
        let listed = resource.group.is_empty()
            && matches!(resource.resource.as_str(), "configmaps" | "secrets");
        let read = match read {
            Err(error) if listed && (error.is_refused() || error.is_not_found()) => Ok(None),
            other => other,
        };
        if let Some(object) = read.map_err(|e| {
            read_problem(
                e,
                &format!("{} {name}", resource.resource),
                get_read(&resource.group, &resource.resource, Some(project), name),
            )
        })? {
            out.push(Fetched {
                resource: resource.clone(),
                name: name.to_owned(),
                object,
            });
        }
    }
    if with_builds {
        let needed = request.changes.iter().any(|c| {
            matches!(
                c,
                Change::ChooseBuild { .. } | Change::SetBuild(_) | Change::RemoveBuild { .. }
            )
        });
        let builds = project_builds(cluster, project, "Build", needed, &mut builds_refused)
            .await?
            .unwrap_or_default();
        if !builds.is_empty()
            && request
                .changes
                .iter()
                .any(|c| matches!(c, Change::Delete { owned: true, .. }))
        {
            runs = project_builds(cluster, project, "BuildRun", false, &mut builds_refused).await?;
        }
        for build in builds {
            if !out
                .iter()
                .any(|f| f.resource == build.resource && f.name == build.name)
            {
                out.push(build);
            }
        }
    }
    out.extend(middlewares(cluster, project, request).await?);
    Ok((out, runs, builds_refused))
}

/// The object `change` edits as YAML, deletes or restarts, or the `Build` it is about, when the
/// plan reads it on its own.
fn edited<'a>(change: &'a Change, builds: &'a ResourceRef) -> Option<(&'a ResourceRef, &'a str)> {
    if let Change::Rebuild { build, .. }
    | Change::Upload { build }
    | Change::BuildOptions(zeabur_plan::BuildOptionsChange { build, .. })
    | Change::AutoUpdate {
        update: zeabur_plan::Update::NewBuilds { build, .. },
        ..
    } = change
    {
        return Some((builds, build));
    }
    if let Change::Edit { resource, name, .. } = change {
        return zeabur_plan::checks::resource_allowed(resource)
            .allowed
            .then_some((resource, name));
    }
    if let Change::Delete { resource, name, .. } = change {
        return (resource.resource != "namespaces").then_some((resource, name));
    }
    if let Change::RestartRoot { resource, name }
    | Change::SetRootDisplayName { resource, name, .. }
    | Change::Servers(ServersChange { resource, name, .. }) = change
    {
        return Some((resource, name));
    }
    None
}

/// The project's `Build`s, with one list; none where Zeabur Builder is not installed, or where the
/// person may not list them and they are not `needed`.
async fn project_builds(
    cluster: &dyn Cluster,
    project: &str,
    kind: &str,
    needed: bool,
    refused: &mut bool,
) -> Result<Option<Vec<Fetched>>, ApiError> {
    let mut resource = zeabur_plan::builds::builds();
    if kind == "BuildRun" {
        "buildruns".clone_into(&mut resource.resource);
    }
    let reference =
        zeabur_kube::ResourceRef::new(&resource.group, &resource.version, &resource.resource, kind);
    let Some(listed) = cluster
        .list_objects(&reference, Some(project))
        .await
        .or_else(|e| {
            if !needed && e.is_refused() {
                *refused = true;
                Ok(None)
            } else {
                Err(e)
            }
        })
        .map_err(|e| {
            read_problem(
                e,
                "the project's Builds",
                list_read(&resource.group, &resource.resource, Some(project)),
            )
        })?
    else {
        return Ok(None);
    };
    listed
        .into_iter()
        .map(|object| {
            let name = object.metadata.name.clone().unwrap_or_default();
            let object = serde_json::to_value(object).map_err(|e| {
                read_problem(
                    ClusterError::Decode(e.to_string()),
                    &format!("builds {name}"),
                    get_read(&resource.group, &resource.resource, Some(project), &name),
                )
            })?;
            Ok(Fetched {
                resource: resource.clone(),
                name,
                object,
            })
        })
        .collect::<Result<Vec<_>, _>>()
        .map(Some)
}

/// The Traefik middlewares the request's redirects, basic auth and IP limits update or delete,
/// and the NetworkPolicy of its egress limits, where they exist.
async fn middlewares(
    cluster: &dyn Cluster,
    project: &str,
    request: &PlanRequest,
) -> Result<Vec<Fetched>, ApiError> {
    let mut out = Vec::new();
    let mut reads = Vec::new();
    for change in &request.changes {
        reads.extend(zeabur_plan::access::policy_read(change).map(|read| ("NetworkPolicy", read)));
        let middlewares = zeabur_plan::access::middleware_reads(change);
        reads.extend(middlewares.into_iter().map(|read| ("Middleware", read)));
    }
    for (kind, (resource, name)) in reads {
        let reference = zeabur_kube::ResourceRef::new(
            &resource.group,
            &resource.version,
            &resource.resource,
            kind,
        );
        // Absent, or not served without Traefik: the plan then makes it, or says Traefik is needed.
        let found = cluster
            .find_object(&reference, Some(project), &name)
            .await
            .and_then(|found| {
                found
                    .map(serde_json::to_value)
                    .transpose()
                    .map_err(|e| ClusterError::Decode(e.to_string()))
            })
            .map_err(|e| {
                read_problem(
                    e,
                    &format!("{} {name}", resource.resource),
                    get_read(&resource.group, &resource.resource, Some(project), &name),
                )
            })?;
        if let Some(object) = found {
            out.push(Fetched {
                resource,
                name,
                object,
            });
        }
    }
    Ok(out)
}
