//! Docker Compose import.
//!
//! `POST /projects/{p}/compose` reads a Compose file as the services it makes
//! ([`zeabur_plan::compose`]) and writes nothing. A `compose` change then creates them: `open`
//! turns it into the changes of the "Docker image", database and object storage forms, in one
//! plan. Each service the person chose is made by an operator in place of its image (`managed`),
//! and the variables and waits of the other services point at what the operator makes.

mod managed;

use std::collections::{BTreeMap, BTreeSet};

use axum::extract::State;
use zeabur_catalog::Catalog;
use zeabur_core::problem::{Kind, Problem};
use zeabur_kube::k8s_openapi::api::core::v1::Node;
use zeabur_kube::{Cluster, ClusterExt as _};
use zeabur_model::{PodSecurityLevel, StartCommand};
use zeabur_plan::compose::{
    ComposeChange, ComposeRequest, ComposeService, ComposeVariable, Conversion, Counterpart,
    convert,
};
use zeabur_plan::{
    Change, HostPort, ImageServiceChange, PlanRequest, ServiceValue, ServiceVariable,
    ServiceVolume, WaitFor,
};

pub(crate) use self::managed::template_of;
use self::managed::{Maker, Target};
use super::templates::{Render, Renders, at, object_storage};
use crate::error::{ApiError, Problems};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};
use crate::projects::writes::plan_problem;

/// The size of each volume of an image: a Compose file names none.
const VOLUME_SIZE: &str = "1Gi";

#[utoipa::path(post, path = "/api/v1/projects/{project}/compose", tag = "projects",
    operation_id = "convertCompose",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace")),
    request_body = ComposeRequest,
    responses((status = 200, body = Conversion),
              Problems<400>))]
pub(crate) async fn convert_compose(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path(project): Path<String>,
    Json(request): Json<ComposeRequest>,
) -> Result<Json<Conversion>, ApiError> {
    let mut conversion = read(&request, &state.settings.terminal.debug_image)?;
    let catalog = crate::cluster::catalog::current(&state).await.templates;
    let maker = Maker {
        catalog: &catalog,
        project: &project,
        nodes: nodes(cluster.as_ref(), &conversion).await,
    };
    let summaries: Vec<_> = conversion
        .services
        .iter()
        .map(|service| Some(maker.make(&conversion, service)?.ok()?.summary))
        .collect();
    for (service, summary) in conversion.services.iter_mut().zip(summaries) {
        service.managed = summary;
    }
    Ok(Json(conversion))
}

fn read(request: &ComposeRequest, wait_image: &str) -> Result<Conversion, ApiError> {
    convert(request, wait_image).map_err(|mut error| {
        if let Some(line) = error.line {
            error.detail = format!("Line {line}: {}", error.detail);
        }
        plan_problem(error)
    })
}

/// How many nodes the person sees, for the databases that need three to vote; one when there is
/// no such database, or the person may not list nodes.
async fn nodes(cluster: &dyn Cluster, conversion: &Conversion) -> usize {
    let votes = |service: &ComposeService| {
        matches!(
            service.counterpart,
            Some(Counterpart::Mongodb | Counterpart::Mysql)
        )
    };
    if !conversion.services.iter().any(votes) {
        return 1;
    }
    cluster
        .list::<Node>(None)
        .await
        .map_or(1, |nodes| nodes.len().max(1))
}

/// `request` with each `compose` and `createObjectStorage` change opened into the changes it
/// stands for, and the renders of the templates it had to read; the request as it is when it has
/// none.
///
/// # Errors
///
/// `400` for a file that does not read, or a choice for a service that cannot have it; `404` when
/// Zeabur does not offer a template; `409` for a bucket named twice; `422` when a template does
/// not take the values.
pub(super) async fn open(
    cluster: &dyn Cluster,
    catalog: &Catalog,
    project: &str,
    wait_image: &str,
    request: PlanRequest,
) -> Result<(PlanRequest, Renders), ApiError> {
    let mut changes = Vec::new();
    let mut renders = Renders::new();
    for (index, change) in request.changes.into_iter().enumerate() {
        if let Change::Compose(compose) = change {
            let conversion = read(&compose.file(), wait_image)?;
            let maker = Maker {
                catalog,
                project,
                nodes: nodes(cluster, &conversion).await,
            };
            for (made, render) in services(&maker, &conversion, &compose, index)? {
                // The template is the first change of what an operator makes.
                renders.extend(render.map(|render| (changes.len(), render)));
                if let Change::CreateObjectStorage(store) = made {
                    changes.extend(object_storage::open(catalog, &store, index)?);
                } else {
                    changes.push(made);
                }
            }
        } else if let Change::CreateObjectStorage(store) = change {
            changes.extend(object_storage::open(catalog, &store, index)?);
        } else {
            changes.push(change);
        }
    }
    Ok((PlanRequest { changes }, renders))
}

/// The changes that make the services of `conversion`, what operators make first, with its render.
fn services(
    maker: &Maker<'_>,
    conversion: &Conversion,
    choices: &ComposeChange,
    index: usize,
) -> Result<Vec<(Change, Option<Render>)>, ApiError> {
    let refused = |detail: String| at(index, Problem::new(Kind::BadRequest, detail));
    if let Some(service) = conversion.services.iter().find(|s| s.replicas == 0) {
        return Err(refused(format!(
            "Can't import {} with 0 replicas. Leave it out of the file, or set it to 1 and pause it after import.",
            service.compose_name
        )));
    }
    let find = |name: &str| conversion.services.iter().find(|s| s.name == name);
    let mut changes = Vec::new();
    let mut targets = BTreeMap::new();
    for name in &choices.managed {
        let made = find(name)
            .and_then(|service| maker.make(conversion, service))
            .ok_or_else(|| refused(format!("No operator makes the service {name:?}.")))??;
        changes.push((made.change, Some(made.render)));
        targets.insert(name.as_str(), made.target);
    }
    let images: Vec<(&ComposeService, &str)> = conversion
        .services
        .iter()
        .filter(|s| !choices.managed.contains(&s.name))
        .filter_map(|s| Some((s, s.image.as_deref()?)))
        .collect();
    if let Some(name) = choices
        .published
        .keys()
        .find(|name| !images.iter().any(|(s, _)| s.name == **name))
    {
        return Err(refused(format!(
            "The service {name:?} does not run an image, so it has no public domain."
        )));
    }
    let reach = |name: &String| {
        if let Some(target) = targets.get(name.as_str()) {
            return Some(target.address());
        }
        let (service, _) = images.iter().find(|(s, _)| s.name == *name)?;
        Some(HostPort {
            host: name.clone(),
            port: *service.ports.first()?,
        })
    };
    for (service, image) in &images {
        let hosts: Vec<HostPort> = service.depends_on.iter().filter_map(reach).collect();
        let wait_for = (!hosts.is_empty()).then(|| WaitFor {
            hosts,
            image: conversion.wait_image.clone(),
        });
        let change = Change::CreateImageService(ImageServiceChange {
            host: choices.published.get(&service.name).cloned(),
            wait_for,
            ..image_service(service, image, &targets)
        });
        changes.push((change, None));
    }
    Ok(changes)
}

/// A service as its image, with the variables that name one of `targets` pointed at it.
fn image_service(
    service: &ComposeService,
    image: &str,
    targets: &BTreeMap<&str, Target>,
) -> ImageServiceChange {
    let (port, more_ports) = service
        .ports
        .split_first()
        .map_or((None, Vec::new()), |(first, more)| {
            (Some(*first), more.to_vec())
        });
    let volumes: Vec<ServiceVolume> = service
        .volumes
        .iter()
        .map(|volume| ServiceVolume {
            name: volume.name.clone(),
            mount_path: volume.mount_path.clone(),
            size: VOLUME_SIZE.to_owned(),
            read_only: volume.read_only,
        })
        .collect();
    ImageServiceChange {
        name: service.name.clone(),
        image: image.to_owned(),
        port,
        more_ports,
        host: None,
        variables: variables(&service.variables, targets),
        secret_variables: true,
        replicas: if volumes.is_empty() {
            service.replicas
        } else {
            1
        },
        volumes,
        pull: None,
        // Compose images often run as root; Baseline lets them start.
        security: PodSecurityLevel::Baseline,
        start_command: Some(StartCommand::Program {
            command: service.command.clone(),
            args: service.args.clone(),
        })
        .filter(|command| !command.is_empty()),
        wait_for: None,
    }
}

/// The variables of a service; the first of each name, because a later one would come after a
/// `$(…)` that reads it. An empty one gives way to one with a value, such as the password a
/// database gets.
fn variables(
    variables: &[ComposeVariable],
    targets: &BTreeMap<&str, Target>,
) -> Vec<ServiceVariable> {
    let rewritten: Vec<ServiceVariable> = variables
        .iter()
        .flat_map(|variable| {
            let refers = variable.refers.as_ref();
            refers
                .and_then(|r| {
                    targets
                        .get(r.service.as_str())?
                        .rewrite(variable, variables, r.part)
                })
                .unwrap_or_else(|| vec![ServiceVariable::literal(&variable.name, &variable.value)])
        })
        .collect();
    let filled = |v: &ServiceVariable| match &v.value {
        ServiceValue::Text { value, .. } => !value.is_empty(),
        ServiceValue::Secret { .. } => true,
    };
    let with_value: BTreeSet<String> = rewritten
        .iter()
        .filter(|v| filled(v))
        .map(|v| v.name.clone())
        .collect();
    let mut seen = BTreeSet::new();
    rewritten
        .into_iter()
        .filter(|v| filled(v) || !with_value.contains(&v.name))
        .filter(|v| seen.insert(v.name.clone()))
        .collect()
}

#[cfg(test)]
mod tests;
