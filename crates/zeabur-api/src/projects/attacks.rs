//! The attacks that CrowdSec saw on a project's public addresses.
//!
//! One command in CrowdSec's Pod, as the person, for all the project's services. CrowdSec knows
//! the host of an attack only from Traefik's JSON access log. The client of an attack writes the
//! host, so the answer names the route's.

use std::collections::{BTreeMap, BTreeSet};

use axum::extract::State;
use serde::Serialize;
use utoipa::ToSchema;
use zeabur_core::problem::Problem;
use zeabur_kube::k8s_openapi::api::networking::v1::Ingress;
use zeabur_kube::k8s_openapi::jiff::Timestamp;
use zeabur_model::http_route::HttpRoute;

use super::public_domains;
use crate::cluster::crowdsec::{self, Attack};
use crate::error::{ApiError, Problems};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};

/// The attacks of the last 7 days on a project's hosts.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ProjectAttacks {
    /// `projects/{project}/attacks`.
    pub id: String,
    /// When the oldest attack read was, when there are more in the 7 days than were read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub since: Option<Timestamp>,
    /// The hosts that were attacked, by name.
    pub hosts: Vec<AttackedHost>,
}

/// The attacks on one host.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AttackedHost {
    /// The host, as the project's route has it.
    pub host: String,
    /// How many addresses attacked it and were blocked.
    pub blocked: usize,
    /// How many other addresses attacked it: CrowdSec only recorded them.
    pub recorded: usize,
    /// The newest attack.
    pub latest: LatestAttack,
}

/// The newest attack on a host.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LatestAttack {
    /// The scenario it matched (`crowdsecurity/http-probing`).
    pub scenario: String,
    /// When CrowdSec reported it.
    pub at: Timestamp,
}

/// The attacks that CrowdSec saw on the project's hosts in the last 7 days, from its newest 100 in
/// the cluster. `404` when CrowdSec is not installed, `403` when the person may not run a command
/// in its Pod, `409` when CrowdSec did not give a whole answer.
#[utoipa::path(get, path = "/api/v1/projects/{project}/attacks", tag = "projects",
    operation_id = "getProjectAttacks",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace")),
    responses((status = 200, body = ProjectAttacks), Problems<403>, Problems<404>, Problems<409>))]
pub(crate) async fn get(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path(project): Path<String>,
) -> Result<Json<ProjectAttacks>, ApiError> {
    let seen = crowdsec::attacks(cluster.as_ref(), (state.clock)()).await?;
    let hosts = if seen.newest_first.iter().all(|a| a.targets.is_empty()) {
        Vec::new()
    } else {
        let entrances = public_domains::entrances(cluster.as_ref(), &project).await;
        if let Some(status) = entrances.unread {
            let what = format!("the public addresses of {project}");
            return Err(Problem::from_kubernetes(status, &what).into());
        }
        attacked(
            &seen.newest_first,
            &hosts(&entrances.ingresses, &entrances.http_routes),
        )
    };
    Ok(Json(ProjectAttacks {
        id: format!("projects/{project}/attacks"),
        since: seen.since,
        hosts,
    }))
}

/// A host of a route.
struct Host<'a> {
    name: &'a str,
    /// Whether its wildcard stands for more than one label, as an `HTTPRoute`'s does and an
    /// Ingress's does not.
    deep: bool,
}

impl Host<'_> {
    fn covers(&self, target: &str) -> bool {
        let Some(suffix) = self.name.strip_prefix('*') else {
            return self.name == target;
        };
        target
            .strip_suffix(suffix)
            .is_some_and(|start| !start.is_empty() && (self.deep || !start.contains('.')))
    }
}

fn hosts<'a>(ingresses: &'a [Ingress], routes: &'a [HttpRoute]) -> Vec<Host<'a>> {
    let of_ingresses = ingresses
        .iter()
        .filter_map(|i| i.spec.as_ref()?.rules.as_ref())
        .flatten()
        .filter_map(|rule| rule.host.as_deref())
        .map(|name| Host { name, deep: false });
    let of_routes = routes
        .iter()
        .flat_map(|route| route.spec.hostnames.iter().flatten())
        .map(|name| Host { name, deep: true });
    of_ingresses.chain(of_routes).collect()
}

/// The attacks on each of `hosts`. A host named in full takes what a wildcard also covers, and a
/// longer wildcard takes it from a shorter one.
fn attacked(newest_first: &[Attack], hosts: &[Host<'_>]) -> Vec<AttackedHost> {
    let mut found: BTreeMap<&str, Vec<&Attack>> = BTreeMap::new();
    for attack in newest_first {
        let on: BTreeSet<&str> = attack
            .targets
            .iter()
            .filter_map(|target| {
                hosts
                    .iter()
                    .filter(|host| host.covers(target))
                    .map(|host| host.name)
                    .max_by_key(|name| (!name.starts_with('*'), name.len()))
            })
            .collect();
        for host in on {
            found.entry(host).or_default().push(attack);
        }
    }
    found
        .into_iter()
        .filter_map(|(host, attacks)| {
            let newest = attacks.first()?;
            let from = |blocked: bool| -> BTreeSet<&str> {
                attacks
                    .iter()
                    .filter(|attack| attack.blocked == blocked)
                    .map(|attack| attack.address.as_str())
                    .collect()
            };
            let blocked = from(true);
            Some(AttackedHost {
                host: host.to_owned(),
                recorded: from(false).difference(&blocked).count(),
                blocked: blocked.len(),
                latest: LatestAttack {
                    scenario: newest.scenario.clone(),
                    at: newest.at,
                },
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wildcard_covers_what_its_kind_of_route_serves() {
        let ingress = Host {
            name: "*.shop.example.com",
            deep: false,
        };
        let route = Host {
            deep: true,
            ..ingress
        };
        for (target, by_ingress, by_route) in [
            ("a.shop.example.com", true, true),
            ("b.a.shop.example.com", false, true),
            ("shop.example.com", false, false),
            (".shop.example.com", false, false),
            ("ashop.example.com", false, false),
            ("a.shop.example.com.attacker.example", false, false),
        ] {
            let covered = (ingress.covers(target), route.covers(target));
            assert_eq!(covered, (by_ingress, by_route), "{target}");
        }
    }
}
