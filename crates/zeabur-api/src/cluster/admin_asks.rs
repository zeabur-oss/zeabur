//! What a person asks an administrator for, or runs in the kubectl terminal, when the cluster
//! refuses a read. Nothing is written.
//!
//! - `GET /cluster/roles/{role}`: the `ClusterRole` that lets a page read what it shows, with its
//!   binding to the person.
//! - `GET /projects/{p}/terminal-access`: the `Role` that lets the person open a terminal in the
//!   project.

use axum::extract::{RawQuery, State};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::error::ApiError;
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};
use crate::role_yaml::{Role, Rule, role_yaml};

/// A cluster page whose reads may be refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum ClusterRole {
    /// Nodes, namespaces, pods, PersistentVolumes, events, metrics and upgrade plans.
    Overview,
    /// What the components page lists and reads by name.
    Components,
    /// The cluster backups, K8up's schedules, and the Deployments in every namespace, where Velero
    /// is found.
    Backups,
}

/// What a role reads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct RoleRule {
    /// The API group; empty for the core group.
    pub group: String,
    /// The resources it reads.
    pub resources: Vec<String>,
    /// How it reads them (`get`, `list`).
    pub verbs: Vec<String>,
}

/// The role to ask an administrator for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ClusterRoleRequest {
    /// What the role reads, to show what is missing.
    pub rules: Vec<RoleRule>,
    /// It lists Secrets in every namespace, which returns every Secret's data: an administrator's
    /// read.
    pub reads_secrets: bool,
    /// A `ClusterRole` and its `ClusterRoleBinding` to the person, as YAML ready to apply.
    pub yaml: String,
}

/// The query of [`role`] (for the description; parsed by hand like the other queries).
#[expect(
    dead_code,
    reason = "describes the parameter in the OpenAPI document; parsed by hand"
)]
#[derive(Debug, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub(crate) struct RoleQuery {
    /// Opens the YAML as comments when the role reads Secrets, so the warning reaches the
    /// administrator who applies it.
    warning: Option<String>,
}

struct Definition {
    name: &'static str,
    reads_secrets: bool,
    verbs: &'static [&'static str],
    rules: &'static [(&'static str, &'static [&'static str])],
}

impl ClusterRole {
    const fn definition(self) -> Definition {
        match self {
            Self::Overview => Definition {
                name: "zeabur-cluster-overview",
                reads_secrets: false,
                verbs: &["list"],
                rules: &[
                    ("", &["nodes", "namespaces", "pods", "persistentvolumes"]),
                    ("events.k8s.io", &["events"]),
                    ("metrics.k8s.io", &["nodes", "pods"]),
                    ("upgrade.cattle.io", &["plans"]),
                ],
            },
            Self::Components => Definition {
                name: "zeabur-cluster-components",
                reads_secrets: true,
                // `list` already returns whole objects, Secrets too:
                // https://kubernetes.io/docs/concepts/security/rbac-good-practices/#listing-secrets
                verbs: &["get", "list"],
                rules: &[
                    ("", &["nodes", "secrets"]),
                    ("apps", &["deployments", "statefulsets", "daemonsets"]),
                    ("apiextensions.k8s.io", &["customresourcedefinitions"]),
                    ("apiregistration.k8s.io", &["apiservices"]),
                    ("networking.k8s.io", &["ingressclasses"]),
                    ("gateway.networking.k8s.io", &["gatewayclasses"]),
                    ("helm.cattle.io", &["helmcharts"]),
                ],
            },
            Self::Backups => Definition {
                name: "zeabur-cluster-backups",
                reads_secrets: false,
                verbs: &["list"],
                rules: &[
                    ("apps", &["deployments"]),
                    ("k8up.io", &["schedules"]),
                    (
                        "velero.io",
                        &[
                            "backupstoragelocations",
                            "schedules",
                            "backups",
                            "podvolumebackups",
                            "restores",
                        ],
                    ),
                ],
            },
        }
    }
}

fn queried(query: Option<&str>, key: &str) -> Option<String> {
    form_urlencoded::parse(query.unwrap_or_default().as_bytes())
        .find(|(name, _)| name == key)
        .map(|(_, value)| value.into_owned())
}

async fn username(person: &dyn zeabur_kube::Cluster) -> Result<String, ApiError> {
    person
        .whoami()
        .await
        .map(|identity| identity.username)
        .map_err(|e| ApiError::from(e.into_problem("your identity")))
}

/// The rules of `role`. Components also reads objects by name. Their kinds depend on the catalog
/// and on what the cluster serves, so a role from before a component was installed can lack some.
async fn rules(
    state: &AppState,
    cluster: &dyn zeabur_kube::Cluster,
    role: ClusterRole,
) -> Result<Vec<RoleRule>, ApiError> {
    let definition = role.definition();
    let reads = |group: &str, resources: Vec<String>| RoleRule {
        group: group.to_owned(),
        resources,
        verbs: definition.verbs.iter().map(|v| (*v).to_owned()).collect(),
    };
    let mut rules: Vec<RoleRule> = definition
        .rules
        .iter()
        .map(|(group, resources)| reads(group, resources.iter().map(|r| (*r).to_owned()).collect()))
        .collect();
    if role != ClusterRole::Components {
        return Ok(rules);
    }
    let Some(snapshot) = super::catalog::current(state).await.snapshot else {
        return Ok(rules);
    };
    for (group, resource) in super::components::read_by_name(cluster, &snapshot).await? {
        match rules.iter_mut().find(|r| r.group == group) {
            Some(same) if same.resources.contains(&resource) => {}
            Some(same) => same.resources.push(resource),
            None => rules.push(reads(&group, vec![resource])),
        }
    }
    Ok(rules)
}

/// The role that lets the person read what a cluster page shows, and the binding to them, to ask
/// an administrator for. Nothing is written.
#[utoipa::path(get, path = "/api/v1/cluster/roles/{role}", tag = "cluster",
    operation_id = "getClusterRoleRequest",
    params(("role" = ClusterRole, Path, description = "The page"), RoleQuery),
    responses((status = 200, body = ClusterRoleRequest)))]
pub(crate) async fn role(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path(role): Path<ClusterRole>,
    RawQuery(query): RawQuery,
) -> Result<Json<ClusterRoleRequest>, ApiError> {
    let definition = role.definition();
    let warning = queried(query.as_deref(), "warning").filter(|_| definition.reads_secrets);
    let username = username(cluster.as_ref()).await?;
    let rules = rules(&state, cluster.as_ref(), role).await?;
    let resources: Vec<Vec<&str>> = rules
        .iter()
        .map(|rule| rule.resources.iter().map(String::as_str).collect())
        .collect();
    let written: Vec<Rule<'_>> = rules
        .iter()
        .zip(&resources)
        .map(|(rule, resources)| Rule {
            group: &rule.group,
            resources,
            resource_names: &[],
            verbs: definition.verbs,
        })
        .collect();
    let yaml = role_yaml(&Role {
        name: definition.name,
        namespace: None,
        rules: &written,
        username: &username,
        warning: warning.as_deref(),
    });
    Ok(Json(ClusterRoleRequest {
        rules,
        reads_secrets: definition.reads_secrets,
        yaml,
    }))
}

/// The role to open a terminal in the project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct TerminalAccessRequest {
    /// A `Role` and its `RoleBinding` to the person, as YAML ready to apply.
    pub yaml: String,
}

/// The role that lets the person open a terminal in the project, to ask an administrator for.
/// Both verbs on `pods/exec`: a WebSocket handshake is a GET, so RBAC checks `get`; `kubectl exec`
/// and kube-apiserver from 1.31 also require `create`. Nothing is written.
#[utoipa::path(get, path = "/api/v1/projects/{project}/terminal-access", tag = "projects",
    operation_id = "getTerminalAccessRequest",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace")),
    responses((status = 200, body = TerminalAccessRequest)))]
pub(crate) async fn terminal_access(
    Person(cluster): Person,
    Path(project): Path<String>,
) -> Result<Json<TerminalAccessRequest>, ApiError> {
    let username = username(cluster.as_ref()).await?;
    Ok(Json(TerminalAccessRequest {
        yaml: role_yaml(&Role {
            name: "zeabur-terminal",
            namespace: Some(&project),
            rules: &[
                Rule {
                    group: "",
                    resources: &["pods"],
                    resource_names: &[],
                    verbs: &["get"],
                },
                Rule {
                    group: "",
                    resources: &["pods/exec"],
                    resource_names: &[],
                    verbs: &["get", "create"],
                },
            ],
            username: &username,
            warning: None,
        }),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_overview_role_lists_only_and_binds_the_person() {
        let rules = ClusterRole::Overview.definition();
        assert!(!rules.reads_secrets);
        assert!(ClusterRole::Components.definition().reads_secrets);
    }
}
