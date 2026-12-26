//! A release version travels with the values that the engine read.

use std::collections::BTreeMap;

use zeabur_catalog::cluster::{Reads, SettingsVersion, has_inputs, settings_digest, target};
use zeabur_catalog_engine::objects::CHART_NAMESPACE;
use zeabur_catalog_engine::plan::{Op, Plan, PlanError, Write};
use zeabur_core::message::Message;
use zeabur_core::problem::{Kind, Problem};
use zeabur_kube::{Cluster, ObjectTarget, ResourceRef};

use super::{
    ApiError, ComponentRelease, ComponentRequest, HelmChartConfig, Release, ReviewedStep, World,
    objects_of, plan_problem, read, release_view, request, served_as,
};

pub(super) type Versions = BTreeMap<ObjectTarget, Option<SettingsVersion>>;

fn changed() -> ApiError {
    let mut problem = Problem::new(
        Kind::Changed,
        "The component settings changed. Review your changes again.",
    );
    problem.summary = Message::new("problem.summary.componentSettingsChanged");
    problem.into()
}

/// The engine reads the inputs from the first manifest, even when it patches several.
fn holder(world: &World, component: &str, release: &str) -> Result<Option<ObjectTarget>, ApiError> {
    let found = world.snapshot.components.get(component).and_then(|file| {
        file.declaration
            .releases
            .iter()
            .find(|r| r.name() == Some(release))
    });
    match found {
        Some(Release::Helm(chart)) => Ok(Some(
            ResourceRef::of::<HelmChartConfig>().target(CHART_NAMESPACE, chart.helm_name()),
        )),
        Some(Release::Inline(inline)) => {
            let Some(first) = objects_of(inline)?.into_iter().next() else {
                return Ok(None);
            };
            let Some(resource) = served_as(&world.facts.served, &first) else {
                return Ok(None);
            };
            let (Some(types), Some(name)) = (first.types, first.metadata.name) else {
                return Ok(None);
            };
            let namespace = resource.namespaced.then(|| {
                first
                    .metadata
                    .namespace
                    .unwrap_or_else(|| inline.namespace.clone())
            });
            Ok(Some(ObjectTarget {
                api_version: types.api_version,
                kind: types.kind,
                plural: resource.resource.clone(),
                namespace: namespace.unwrap_or_default(),
                name,
            }))
        }
        Some(Release::Manifest(_) | Release::Unknown) | None => Ok(None),
    }
}

fn same_settings(old: Option<&SettingsVersion>, now: Option<&SettingsVersion>) -> bool {
    match (old, now) {
        (Some(old), Some(now)) => old.uid == now.uid && old.digest == now.digest,
        (None, None) => true,
        (Some(_), None) | (None, Some(_)) => false,
    }
}

/// A newly created settings object can stop the engine before it returns a plan.
pub(super) fn plan_error(
    world: &World,
    request: &ComponentRequest,
    reads: &Reads,
    error: PlanError,
) -> ApiError {
    if let PlanError::Foreign { component, object } = &error {
        let reads = reads
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for (key, expected) in &request.settings_versions {
            let Some((id, release)) = key.split_once('/') else {
                continue;
            };
            if id == component
                && let Ok(Some(at)) = holder(world, id, release)
                && *object == format!("{} {}", at.kind, at.name)
                && let Some(found) = reads.get(&at)
                && !same_settings(expected.0.as_ref(), found.as_ref())
            {
                return changed();
            }
        }
    }
    plan_problem(error)
}

pub(super) fn checked(
    world: &World,
    plan: &Plan,
    reads: &Versions,
    request: &ComponentRequest,
    reviewed: Option<&ReviewedStep>,
) -> Result<Vec<ComponentRelease>, ApiError> {
    plan.settings
        .iter()
        .map(|r| {
            let key = format!("{}/{}", r.component, r.release);
            let at = holder(world, &r.component, &r.release)?;
            let current = at
                .as_ref()
                .and_then(|target| reads.get(target))
                .and_then(Option::as_ref)
                .cloned();
            let given = request
                .values
                .get(&r.component)
                .is_some_and(|v| v.releases.contains_key(&r.release));
            let Some(expected) = request.settings_versions.get(&key) else {
                if given || reviewed.is_some() {
                    return Err(changed());
                }
                return Ok(release_view(r, current));
            };
            let old = expected.0.as_ref();
            if !same_settings(old, current.as_ref()) {
                let now = current.as_ref().ok_or_else(changed)?;
                if old.is_some_and(|v| v.uid != now.uid) {
                    return Err(changed());
                }
                // The same step can be retried after writing its generated or migrated values.
                let automatic = !r.write && !r.inline && reviewed_settings(reviewed, at.as_ref());
                let first_inline = old.is_none() && r.inline && r.layer.is_empty();
                let written = (given || first_inline)
                    && now.digest == settings_digest(super::ChartValue::Object(r.layer.clone()));
                if !automatic && !written {
                    return Err(changed());
                }
            }
            Ok(release_view(r, current))
        })
        .collect()
}

fn reviewed_settings(step: Option<&ReviewedStep>, at: Option<&ObjectTarget>) -> bool {
    let (Some(step), Some(at)) = (step, at) else {
        return false;
    };
    step.writes
        .iter()
        .any(|w| w.kind == at.kind && w.name == at.name && w.namespace.as_deref() == at.namespace())
}

fn carries_settings(write: &Write) -> bool {
    matches!(write.op, Op::ApplySettings)
        || matches!(write.op, Op::Apply { .. }) && has_inputs(&write.object)
}

pub(super) fn guard(plan: &mut Plan, reads: &Versions) {
    for write in plan.steps.iter_mut().flat_map(|step| &mut step.writes) {
        if !carries_settings(write) {
            continue;
        }
        let Some(place) = &write.place else { continue };
        let at = target(&place.resource, place.namespace.as_deref(), &place.name);
        if let Some(Some(version)) = reads.get(&at) {
            write.object.metadata.uid = Some(version.uid.clone());
            write.object.metadata.resource_version = Some(version.resource_version.clone());
        }
    }
}

/// Keep the record of a partially written step. A status update alone is not a settings change.
pub(super) async fn refusal(
    cluster: &dyn Cluster,
    write: &Write,
    reads: &Versions,
    mut problem: Problem,
) -> Problem {
    if !carries_settings(write) || !matches!(problem.kind, Kind::Changed | Kind::AlreadyExists) {
        return problem;
    }
    let Some(sent) = request(write) else {
        return problem;
    };
    if problem.kind == Kind::AlreadyExists {
        problem = problem.refined(Kind::Changed);
    }
    if let Ok(current) = read(cluster, &sent.target).await {
        let now = current.as_ref().map(SettingsVersion::read);
        let before = reads.get(&sent.target).and_then(Option::as_ref);
        if !same_settings(before, now.as_ref()) {
            let message = changed().0;
            problem.summary = message.summary;
            problem.detail = message.detail;
        }
    }
    problem
}
