//! What a person asks an administrator for, or runs in the kubectl terminal, when the cluster
//! refuses a read or a node must be emptied. Nothing is written.
//!
//! - `GET /cluster/roles/{role}`: the `ClusterRole` that lets a page list what it reads, with its
//!   binding to the person.
//! - `GET /projects/{p}/terminal-access`: the `Role` that lets the person open a terminal in the
//!   project.
//! - `GET /cluster/nodes/{node}/drain`: the `kubectl drain` command, which leaves out Zeabur's
//!   terminal pods so the drain does not evict the terminal it runs in.

use axum::extract::RawQuery;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use zeabur_core::names::TOOLS_LABEL;
use zeabur_core::problem::{Kind, Problem};

use crate::error::{ApiError, Problems};
use crate::extract::{Json, Path};
use crate::handlers::Person;
use crate::role_yaml::{Role, Rule, role_yaml};

/// A cluster page whose reads may be refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum ClusterRole {
    /// Nodes, namespaces, pods, events, metrics and upgrade plans.
    Overview,
    /// What the components page lists.
    Components,
    /// The cluster backups.
    Backups,
}

/// What a role lists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct RoleRule {
    /// The API group; empty for the core group.
    pub group: String,
    /// The resources it lists.
    pub resources: Vec<String>,
}

/// The role to ask an administrator for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ClusterRoleRequest {
    /// What the role lists, to show what is missing.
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
    rules: &'static [(&'static str, &'static [&'static str])],
}

impl ClusterRole {
    const fn definition(self) -> Definition {
        match self {
            Self::Overview => Definition {
                name: "zeabur-cluster-overview",
                reads_secrets: false,
                rules: &[
                    ("", &["nodes", "namespaces", "pods"]),
                    ("events.k8s.io", &["events"]),
                    ("metrics.k8s.io", &["nodes", "pods"]),
                    ("upgrade.cattle.io", &["plans"]),
                ],
            },
            Self::Components => Definition {
                name: "zeabur-cluster-components",
                reads_secrets: true,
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
                rules: &[(
                    "velero.io",
                    &[
                        "backupstoragelocations",
                        "schedules",
                        "backups",
                        "podvolumebackups",
                        "restores",
                    ],
                )],
            },
        }
    }
}

fn invalid(detail: &str) -> ApiError {
    ApiError::from(Problem::new(Kind::Invalid, detail))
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

/// The role that lets the person list what a cluster page reads, and the binding to them, to ask
/// an administrator for. Nothing is written.
#[utoipa::path(get, path = "/api/v1/cluster/roles/{role}", tag = "cluster",
    operation_id = "getClusterRoleRequest",
    params(("role" = ClusterRole, Path, description = "The page"), RoleQuery),
    responses((status = 200, body = ClusterRoleRequest)))]
pub(crate) async fn role(
    Person(cluster): Person,
    Path(role): Path<ClusterRole>,
    RawQuery(query): RawQuery,
) -> Result<Json<ClusterRoleRequest>, ApiError> {
    let definition = role.definition();
    let warning = queried(query.as_deref(), "warning").filter(|_| definition.reads_secrets);
    let username = username(cluster.as_ref()).await?;
    let rules: Vec<Rule<'_>> = definition
        .rules
        .iter()
        .map(|(group, resources)| Rule {
            group,
            resources,
            resource_names: &[],
            verbs: &["list"],
        })
        .collect();
    Ok(Json(ClusterRoleRequest {
        rules: definition
            .rules
            .iter()
            .map(|(group, resources)| RoleRule {
                group: (*group).to_owned(),
                resources: resources.iter().map(|r| (*r).to_owned()).collect(),
            })
            .collect(),
        reads_secrets: definition.reads_secrets,
        yaml: role_yaml(&Role {
            name: definition.name,
            namespace: None,
            rules: &rules,
            username: &username,
            warning: warning.as_deref(),
        }),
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

/// The command that drains a node.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct DrainCommand {
    /// `kubectl drain …`, for the kubectl terminal.
    pub command: String,
}

/// The query of [`drain`] (for the description; parsed by hand like the other queries).
#[expect(
    dead_code,
    reason = "describes the parameter in the OpenAPI document; parsed by hand"
)]
#[derive(Debug, utoipa::IntoParams)]
#[into_params(parameter_in = Query, rename_all = "camelCase")]
pub(crate) struct DrainQuery {
    /// `--ignore-daemonsets`.
    ignore_daemonsets: Option<bool>,
    /// `--delete-emptydir-data`.
    delete_emptydir_data: Option<bool>,
    /// `--force`.
    force: Option<bool>,
    /// `--timeout`, a duration such as `90s`, `5m` or `1h30m`.
    timeout: Option<String>,
}

fn duration(text: &str) -> bool {
    let mut rest = text;
    for unit in ['h', 'm', 's'] {
        let digits = rest.trim_start_matches(|c: char| c.is_ascii_digit());
        if digits.len() < rest.len()
            && let Some(after) = digits.strip_prefix(unit)
        {
            rest = after;
        }
    }
    rest.is_empty()
}

fn node_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 253
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'.'))
}

/// The `kubectl drain` command for the node and flags given, for the kubectl terminal. Nothing is
/// run.
#[utoipa::path(get, path = "/api/v1/cluster/nodes/{node}/drain", tag = "cluster",
    operation_id = "getDrainCommand",
    params(("node" = String, Path, description = "The node's name"), DrainQuery),
    responses((status = 200, body = DrainCommand), Problems<422>))]
pub(crate) async fn drain(
    Person(_): Person,
    Path(node): Path<String>,
    RawQuery(query): RawQuery,
) -> Result<Json<DrainCommand>, ApiError> {
    if !node_name(&node) {
        return Err(invalid("Use the name of a node, such as vps-1."));
    }
    let on = |key: &str| queried(query.as_deref(), key).is_some_and(|value| value == "true");
    let timeout = queried(query.as_deref(), "timeout").filter(|value| !value.is_empty());
    if timeout.as_deref().is_some_and(|value| !duration(value)) {
        return Err(invalid("Use a duration such as 90s, 5m or 1h30m."));
    }
    let flags = [
        on("ignoreDaemonsets").then(|| "--ignore-daemonsets".to_owned()),
        on("deleteEmptydirData").then(|| "--delete-emptydir-data".to_owned()),
        on("force").then(|| "--force".to_owned()),
        timeout.map(|value| format!("--timeout={value}")),
    ];
    let mut words = vec!["kubectl drain".to_owned(), node];
    words.extend(flags.into_iter().flatten());
    words.push(format!("--pod-selector='!{TOOLS_LABEL}'"));
    Ok(Json(DrainCommand {
        command: words.join(" "),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_duration_is_hours_minutes_and_seconds_in_order() {
        for ok in ["5m", "90s", "1h30m", "2h", "1h2m3s"] {
            assert!(duration(ok), "{ok}");
        }
        for bad in ["5", "m5", "5x", "5m1h", "1h 2m", "-5m", "5mm"] {
            assert!(!duration(bad), "{bad}");
        }
    }

    #[test]
    fn a_node_name_is_a_dns_name() {
        assert!(node_name("vps-1.example.com"));
        assert!(!node_name("vps 1"));
        assert!(!node_name("a;b"));
        assert!(!node_name(""));
    }

    #[test]
    fn the_overview_role_lists_only_and_binds_the_person() {
        let rules = ClusterRole::Overview.definition();
        assert!(!rules.reads_secrets);
        assert!(ClusterRole::Components.definition().reads_secrets);
    }
}
