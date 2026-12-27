//! The uptime check of a domain (see [`crate::projects::uptime`]) goes with the domain: a plan
//! after which no route has the hostname also deletes the check, whose alert would fire for ever,
//! and a plan that renames the domain checks the new hostname. Both are changes of the plan, so
//! the person sees them before the apply.

use std::collections::BTreeMap;

use url::Url;
use zeabur_core::problem::{Denied, Kind, Problem};
use zeabur_graph::controller_of;
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_kube::{Cluster, DynamicObject};
use zeabur_model::adapters::provenance::detect_tool;
use zeabur_modules::Reading;
use zeabur_modules::blackbox_exporter::crd::VMProbe;
use zeabur_modules::blackbox_exporter::{PROBES, is_ours, probe, targets};
use zeabur_plan::{Change, Plan, PlanRequest, ResourceRef, ResumedObject, Write};

use super::plan_problem;
use crate::cluster::modules;
use crate::error::{ApiError, project_read, read_problem};
use crate::projects::database_changes::unread;
use crate::projects::uptime::target;

/// The changes for the checks of the domains that `plan`, made from `request`, removes or
/// renames; none when the cluster has no checks or the person may not change them.
pub(super) async fn follow(
    cluster: &dyn Cluster,
    project: &str,
    request: &PlanRequest,
    plan: &Plan,
) -> Result<Vec<Change>, ApiError> {
    if plan
        .unrouted_hosts(&[], &[])
        .map_err(plan_problem)?
        .is_empty()
        || !may(cluster, "delete", project).await
    {
        return Ok(Vec::new());
    }
    let probes = match modules::read_in(cluster, &PROBES, Some(project)).await {
        Ok(Reading::Objects(objects)) => objects,
        Ok(Reading::NotInstalled(_) | Reading::Refused(_)) => return Ok(Vec::new()),
        Err(error) => return Err(ApiError::from(error.into_problem("the VMProbes"))),
    };
    // The request may delete or change a check itself.
    let written = |name: &str| {
        plan.objects
            .iter()
            .any(|o| o.target.kind == PROBES.kind && o.target.name == name)
    };
    let checks = checks(
        probes
            .iter()
            .filter(|probe| !probe.metadata.name.as_deref().is_some_and(written)),
    )?;
    if checks.is_empty() {
        return Ok(Vec::new());
    }
    let routes = cluster
        .namespace_objects(project)
        .await
        .map_err(|e| read_problem(e, &format!("project {project}"), project_read(project)))?;
    let hosts = plan
        .unrouted_hosts(&routes.ingresses, &routes.http_routes)
        .map_err(plan_problem)?;
    let may_create = may(cluster, "create", project).await;
    let mut out = Vec::new();
    for check in &checks {
        if !check.url.host_str().is_some_and(|h| hosts.contains(h)) {
            continue;
        }
        out.push(Change::Delete {
            resource: ResourceRef {
                group: PROBES.group.to_owned(),
                version: PROBES.version.to_owned(),
                resource: PROBES.resource.to_owned(),
            },
            name: check.name.clone(),
            resource_version: None,
            uid: None,
            owned: false,
            with: None,
        });
        if may_create && let Some((url, name)) = check.renamed(request) {
            // The new hostname may have a probe already, Zeabur's or not.
            let taken = probes
                .iter()
                .any(|probe| probe.metadata.name.as_ref() == Some(&name));
            if !taken && !written(&name) {
                out.push(created(project, &name, &url)?);
            }
        }
    }
    Ok(out)
}

/// The checks of renamed domains that a stopped apply was still to create. [`follow`] finds them
/// from the rename, which is no longer planned once it is done.
pub(super) async fn left(
    cluster: &dyn Cluster,
    project: &str,
    request: &PlanRequest,
    resume: &[ResumedObject],
) -> Result<Vec<Change>, ApiError> {
    let left = |name: &str| {
        resume
            .iter()
            .any(|o| !o.deletes && !o.done && o.target.kind == PROBES.kind && o.target.name == name)
    };
    if !resume.iter().any(|o| left(&o.target.name)) {
        return Ok(Vec::new());
    }
    let probes = match modules::read_in(cluster, &PROBES, Some(project)).await {
        Ok(Reading::Objects(objects)) => objects,
        Ok(Reading::NotInstalled(_) | Reading::Refused(_)) => return Ok(Vec::new()),
        Err(error) => return Err(ApiError::from(error.into_problem("the VMProbes"))),
    };
    checks(&probes)?
        .iter()
        .filter_map(|check| check.renamed(request))
        .filter(|(_, name)| left(name))
        .map(|(url, name)| created(project, &name, &url))
        .collect()
}

/// Deletes the checks of `plan` last: the old check says what the new one is to check, so an
/// apply that stops between the two can still make the new one.
pub(super) fn delete_last(plan: &mut Plan) {
    plan.objects
        .sort_by_key(|o| o.target.kind == PROBES.kind && matches!(o.write, Write::Delete { .. }));
}

/// The checks among `probes`. A probe Zeabur made that does not read fails the plan: it may check
/// a domain the plan removes, and its alert would fire for ever.
#[expect(
    clippy::disallowed_types,
    reason = "takes the generic list (`Reading::Objects`) and reads each as a VMProbe"
)]
fn checks<'a>(probes: impl IntoIterator<Item = &'a DynamicObject>) -> Result<Vec<Check>, ApiError> {
    probes
        .into_iter()
        .filter(|object| follows_domain(&object.metadata))
        .map(|object| zeabur_modules::try_parsed(object).map(|probe| Check::of(&probe)))
        .filter_map(Result::transpose)
        .collect::<Result<_, _>>()
        .map_err(|e| unread(e.status()))
}

/// Whether Zeabur made the probe, and no tool or controller manages it.
fn follows_domain(metadata: &ObjectMeta) -> bool {
    is_ours(metadata) && detect_tool(metadata).is_none() && controller_of(metadata).is_none()
}

/// A probe Zeabur made, for one URL.
struct Check {
    name: String,
    url: Url,
}

impl Check {
    /// `None` for a probe of no URL or of more than one.
    fn of(probe: &VMProbe) -> Option<Self> {
        let [url] = targets(probe) else {
            return None;
        };
        Some(Self {
            name: probe.metadata.name.clone()?,
            url: Url::parse(url).ok()?,
        })
    }

    /// The URL and name of the check after `request` renames its hostname.
    fn renamed(&self, request: &PlanRequest) -> Option<(String, String)> {
        let host = self.url.host_str()?;
        let to = request.changes.iter().find_map(|change| {
            if let Change::RenameDomain { from, to, .. } = change
                && from.eq_ignore_ascii_case(host)
            {
                return Some(to);
            }
            None
        })?;
        let mut url = self.url.clone();
        url.set_host(Some(to)).ok()?;
        target(url.as_str())
    }
}

fn created(project: &str, name: &str, url: &str) -> Result<Change, ApiError> {
    let object = serde_json::to_value(probe(project, name, url)).map_err(|e| {
        ApiError::from(Problem::new(
            Kind::Internal,
            format!("Zeabur could not write the VMProbe: {e}"),
        ))
    })?;
    Ok(Change::Create {
        object,
        yaml: None,
        generate: BTreeMap::new(),
        copy_from: None,
    })
}

/// Whether kube-apiserver lets the person `verb` checks in `project`. Without the right the
/// domain still changes and its check stays; an unanswered review counts as no.
async fn may(cluster: &dyn Cluster, verb: &str, project: &str) -> bool {
    let right = Denied::new(verb, PROBES.group, PROBES.resource, Some(project), None);
    matches!(cluster.review_access(&right).await, Ok(true))
}
