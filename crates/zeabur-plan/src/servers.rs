//! Which nodes the pods of a service may run on, as the person chooses them: node affinity for the
//! nodes, and a toleration for each taint that would keep the pods off a chosen node [assign].
//!
//! Only the node affinity, the `nodeSelector` it replaces and the tolerations of the taints of the
//! cluster's nodes change. Pod affinity, spread constraints and other tolerations stay.
//!
//! [assign]: https://kubernetes.io/docs/concepts/scheduling-eviction/assign-pod-node/

use std::collections::{BTreeMap, BTreeSet};

use k8s_openapi::api::core::v1::{
    NodeAffinity, NodeSelector, NodeSelectorRequirement, NodeSelectorTerm, PreferredSchedulingTerm,
    Taint, Toleration,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use zeabur_model::kernel::object::api_group;
use zeabur_model::node_match::HOSTNAME;
use zeabur_model::tolerations::{self, restricts, tolerated, toleration_lists};
use zeabur_model::{Message, WorkloadKind, WorkloadRef};

use crate::checks::ResourceRef;
use crate::edit::edit_operations;
use crate::json::{ReadError, meta_of, read_at};
use crate::plan::{ErrorKind, PlanError, Planner, error};
use crate::reservation::{adjusted, set};

/// The nodes a service may use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ServerChoice {
    /// Every node, those that join later too.
    #[serde(rename_all = "camelCase")]
    All {
        /// The nodes with a taint of someone's choice that it may use too.
        #[serde(default)]
        reserved: BTreeSet<String>,
    },
    /// The named nodes.
    #[serde(rename_all = "camelCase")]
    Servers {
        /// The nodes. One the cluster no longer has keeps its host name.
        servers: BTreeSet<String>,
        /// What happens when none of them can take a pod.
        otherwise: Otherwise,
    },
    /// The nodes with every one of the labels.
    #[serde(rename_all = "camelCase")]
    Labels {
        /// The labels.
        labels: BTreeMap<String, String>,
        /// What happens when none of them can take a pod.
        otherwise: Otherwise,
    },
}

/// What a pod does when none of the chosen nodes can take it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub enum Otherwise {
    /// It waits for one of them.
    Wait,
    /// It goes to another node.
    UseAnother,
}

/// What a choice reads of a node.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Server {
    /// `metadata.name`.
    pub name: String,
    /// `metadata.labels`.
    pub labels: BTreeMap<String, String>,
    /// `spec.taints`.
    pub taints: Vec<Taint>,
}

impl Server {
    /// Its `kubernetes.io/hostname`, which node affinity names it by.
    fn hostname(&self) -> &str {
        self.labels.get(HOSTNAME).unwrap_or(&self.name)
    }

    /// The taints that keep off pods without a toleration.
    fn restricting(&self) -> impl Iterator<Item = &Taint> {
        self.taints.iter().filter(|t| restricts(t))
    }

    /// It takes only pods that tolerate a taint of someone's choice.
    #[must_use]
    pub fn reserved(&self) -> bool {
        self.restricting().next().is_some()
    }
}

impl ServerChoice {
    /// Whether the person ticked `server`, or its labels match.
    #[must_use]
    pub fn takes(&self, server: &Server) -> bool {
        match self {
            Self::All { reserved } => !server.reserved() || reserved.contains(&server.name),
            Self::Servers { servers, .. } => servers.contains(&server.name),
            Self::Labels { labels, .. } => {
                labels.iter().all(|(k, v)| server.labels.get(k) == Some(v))
            }
        }
    }

    fn node_affinity(&self, servers: &[Server]) -> Option<NodeAffinity> {
        let one = |key: &str, values: Vec<String>| NodeSelectorRequirement {
            key: key.to_owned(),
            operator: "In".to_owned(),
            values: Some(values),
        };
        let (expressions, otherwise) = match self {
            Self::All { .. } => return None,
            Self::Servers {
                servers: chosen,
                otherwise,
            } => {
                let hosts = chosen.iter().map(|name| {
                    let known = servers.iter().find(|s| s.name == *name);
                    known.map_or(name.as_str(), Server::hostname).to_owned()
                });
                (vec![one(HOSTNAME, hosts.collect())], otherwise)
            }
            Self::Labels { labels, otherwise } => (
                labels
                    .iter()
                    .map(|(k, v)| one(k, vec![v.clone()]))
                    .collect(),
                otherwise,
            ),
        };
        let term = NodeSelectorTerm {
            match_expressions: Some(expressions),
            match_fields: None,
        };
        Some(match otherwise {
            Otherwise::Wait => NodeAffinity {
                required_during_scheduling_ignored_during_execution: Some(NodeSelector {
                    node_selector_terms: vec![term],
                }),
                ..NodeAffinity::default()
            },
            Otherwise::UseAnother => NodeAffinity {
                preferred_during_scheduling_ignored_during_execution: Some(vec![
                    PreferredSchedulingTerm {
                        preference: term,
                        weight: 100,
                    },
                ]),
                ..NodeAffinity::default()
            },
        })
    }

    /// The choice `expressions` make; `None` for one a person cannot make here.
    fn of(
        expressions: &[NodeSelectorRequirement],
        otherwise: Otherwise,
        servers: &[Server],
    ) -> Option<Self> {
        let values =
            |r: &NodeSelectorRequirement| (r.operator == "In").then(|| r.values.clone())?;
        if let [one] = expressions
            && one.key == HOSTNAME
        {
            let name = |host: String| {
                let known = servers.iter().find(|s| s.hostname() == host);
                known.map_or(host, |s| s.name.clone())
            };
            return Some(Self::Servers {
                servers: values(one)?.into_iter().map(name).collect(),
                otherwise,
            });
        }
        let labels = expressions
            .iter()
            .map(|r| match values(r)?.as_slice() {
                [value] if r.key != HOSTNAME => Some((r.key.clone(), value.clone())),
                _ => None,
            })
            .collect::<Option<BTreeMap<_, _>>>()?;
        // Two values of one label match no node.
        (!labels.is_empty() && labels.len() == expressions.len())
            .then_some(Self::Labels { labels, otherwise })
    }
}

/// Where an object keeps what the scheduler reads for one group of its pods.
struct Part {
    selector: String,
    affinity: String,
    tolerations: String,
}

/// The parts of `object`; empty for a kind whose pods a choice cannot place.
///
/// A `DaemonSet` runs on every node by design. A MongoDB of the Percona Operator takes node
/// affinity only in place of the rule that keeps its members apart, and a `SeaweedFS` has a list
/// for each component.
#[expect(
    clippy::disallowed_types,
    reason = "a workload of any kind, as kube-apiserver answered it"
)]
fn parts(api_version: &str, kind: &str, object: &Value) -> Vec<Part> {
    if !places(api_version, kind) {
        return Vec::new();
    }
    let part = |tolerations: String| {
        let at = tolerations.trim_end_matches("/tolerations");
        // CloudNativePG keeps the three side by side in `spec.affinity`.
        let affinity = if at.ends_with("/affinity") {
            ""
        } else {
            "/affinity"
        };
        Part {
            selector: format!("{at}/nodeSelector"),
            affinity: format!("{at}{affinity}/nodeAffinity"),
            tolerations,
        }
    };
    toleration_lists(api_version, kind, object)
        .into_iter()
        .map(part)
        .collect()
}

/// Whether a person can choose the nodes of a `kind`.
#[must_use]
pub fn places(api_version: &str, kind: &str) -> bool {
    let group = api_group(api_version);
    matches!(
        (group, kind),
        ("apps", "Deployment" | "StatefulSet")
            | ("batch", "CronJob")
            | ("postgresql.cnpg.io", "Cluster")
            | ("k8s.mariadb.com", "MariaDB")
            | ("dragonflydb.io", "Dragonfly")
            | ("moco.cybozu.com", "MySQLCluster")
    )
}

/// The choice `object` makes now; `None` when its rules say more than a choice can.
#[must_use]
#[expect(
    clippy::disallowed_types,
    reason = "a workload of any kind, as kube-apiserver answered it"
)]
pub fn choice_of(
    object: &Value,
    api_version: &str,
    kind: &str,
    servers: &[Server],
) -> Option<ServerChoice> {
    let mut choices = parts(api_version, kind, object).into_iter().map(|part| {
        read_part(
            &read_at(object, &part.selector).ok()?.unwrap_or_default(),
            &read_at(object, &part.affinity).ok()?.unwrap_or_default(),
            &tolerations_at(object, &part).ok()?,
            servers,
        )
    });
    let first = choices.next()??;
    choices
        .all(|choice| choice.as_ref() == Some(&first))
        .then_some(first)
}

/// Whether the pods of `object` tolerate every taint, so none keeps them off a node.
#[must_use]
#[expect(
    clippy::disallowed_types,
    reason = "a workload of any kind, as kube-apiserver answered it"
)]
pub fn goes_everywhere(object: &Value, api_version: &str, kind: &str) -> bool {
    let parts = parts(api_version, kind, object);
    !parts.is_empty()
        && parts.iter().all(|part| {
            tolerations_at(object, part).is_ok_and(|list| tolerations::goes_everywhere(&list))
        })
}

#[expect(
    clippy::disallowed_types,
    reason = "a workload of any kind, as kube-apiserver answered it"
)]
fn tolerations_at(object: &Value, part: &Part) -> Result<Vec<Toleration>, ReadError> {
    Ok(read_at(object, &part.tolerations)?.unwrap_or_default())
}

fn read_part(
    selector: &BTreeMap<String, String>,
    affinity: &NodeAffinity,
    tolerations: &[Toleration],
    servers: &[Server],
) -> Option<ServerChoice> {
    let required = affinity
        .required_during_scheduling_ignored_during_execution
        .as_ref()
        .map_or(&[][..], |r| &r.node_selector_terms);
    let preferred = affinity
        .preferred_during_scheduling_ignored_during_execution
        .as_deref()
        .unwrap_or_default();
    let of = |term: &NodeSelectorTerm, otherwise| {
        let fields = term.match_fields.as_deref().unwrap_or_default();
        let expressions = term.match_expressions.as_deref().unwrap_or_default();
        fields
            .is_empty()
            .then(|| ServerChoice::of(expressions, otherwise, servers))?
    };
    match (required, preferred) {
        ([], []) if selector.is_empty() => Some(ServerChoice::All {
            reserved: servers
                .iter()
                .filter(|s| s.reserved() && s.restricting().all(|t| tolerated(tolerations, t)))
                .map(|s| s.name.clone())
                .collect(),
        }),
        ([], []) => {
            let expressions: Vec<_> = selector
                .iter()
                .map(|(key, value)| NodeSelectorRequirement {
                    key: key.clone(),
                    operator: "In".to_owned(),
                    values: Some(vec![value.clone()]),
                })
                .collect();
            ServerChoice::of(&expressions, Otherwise::Wait, servers)
        }
        ([one], []) if selector.is_empty() => of(one, Otherwise::Wait),
        ([], [one]) if selector.is_empty() => of(&one.preference, Otherwise::UseAnother),
        _ => None,
    }
}

/// `object` with `choice` in place of the one it makes.
///
/// # Errors
///
/// [`ReadError`] when a field of it does not read.
#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
pub fn with_choice(
    object: &Value,
    api_version: &str,
    kind: &str,
    choice: &ServerChoice,
    servers: &[Server],
) -> Result<Value, ReadError> {
    let (taken, left): (Vec<_>, Vec<_>) = servers.iter().partition(|s| choice.takes(s));
    let wanted: Vec<Taint> = taken
        .iter()
        .flat_map(|s| s.restricting())
        .cloned()
        .collect();
    let dropped: Vec<Taint> = left.iter().flat_map(|s| s.restricting()).cloned().collect();
    let affinity = choice.node_affinity(servers);
    let mut out = object.clone();
    for part in parts(api_version, kind, object) {
        let list = tolerations_at(object, &part)?;
        set(
            &mut out,
            &part.tolerations,
            json!(adjusted(&list, &dropped, &wanted)),
        );
        set(&mut out, &part.selector, json!({}));
        set(&mut out, &part.affinity, json!(affinity));
        if let Some((parent, _)) = part.affinity.rsplit_once('/')
            && read_at::<BTreeMap<String, Value>>(&out, parent)?.is_some_and(|p| p.is_empty())
        {
            set(&mut out, parent, Value::Null);
        }
    }
    Ok(out)
}

/// The nodes of a service that chooses them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct ServersChange {
    /// The kind of the service: a workload, or a database of an operator.
    pub resource: ResourceRef,
    /// Its name.
    pub name: String,
    /// The nodes it may use.
    pub choice: ServerChoice,
}

#[expect(
    clippy::multiple_inherent_impl,
    reason = "the planner's change kinds are split across modules by area"
)]
impl Planner<'_> {
    pub(crate) fn servers(&mut self, change: &ServersChange) -> Result<(), PlanError> {
        let ServersChange {
            resource,
            name,
            choice,
        } = change;
        let nothing = match choice {
            ServerChoice::All { .. } => false,
            ServerChoice::Servers { servers, .. } => servers.is_empty(),
            ServerChoice::Labels { labels, .. } => labels.is_empty(),
        };
        if nothing {
            return Err(error(
                ErrorKind::BadRequest,
                "no_servers",
                "Choose at least one node or label.",
            ));
        }
        let Some(servers) = self.input.cluster.servers else {
            return Err(error(
                ErrorKind::Unavailable,
                "nodes_unreadable",
                "The nodes could not be read.",
            ));
        };
        let index = self.root(resource, name)?;
        let current = self.current(index);
        Self::refuse_managed(&meta_of(current)?, &resource.resource, name)?;
        let kind: String = read_at(current, "/kind")?.unwrap_or_default();
        let version = resource.api_version();
        if !places(&version, &kind) {
            return Err(error(
                ErrorKind::Invalid,
                "fixed_servers",
                format!("The nodes of a {kind} cannot be chosen here."),
            ));
        }
        if choice_of(current, &version, &kind, servers).is_none() {
            return Err(error(
                ErrorKind::Invalid,
                "custom_servers",
                format!(
                    "{name} has rules for its nodes that a choice would lose. Change its YAML."
                ),
            ));
        }
        let wanted = with_choice(current, &version, &kind, choice, servers)?;
        if choice_of(&wanted, &version, &kind, servers).as_ref() != Some(choice) {
            return Err(crate::plan::refusal(
                ErrorKind::Invalid,
                "servers_mismatch",
                "Can't apply this exact server choice. Select servers by name and choose “Wait for one”.".to_owned(),
                Message::new("problem.summary.servers.mismatch"),
                Message::new("problem.servers.fix.mismatch"),
            ));
        }
        let operations = edit_operations(current, &wanted);
        if operations.is_empty() {
            return Err(error(
                ErrorKind::Unchanged,
                "unchanged",
                format!("{name} already uses these nodes."),
            ));
        }
        for operation in operations {
            self.patch(index, operation)?;
        }
        if let Some(kind) = WorkloadKind::parse(&kind) {
            self.impact.insert(WorkloadRef {
                kind,
                name: name.clone(),
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reservation::own_taint;

    fn servers() -> Vec<Server> {
        let server = |name: &str, host: &str, disk: &str, taints: Vec<Taint>| Server {
            name: name.to_owned(),
            labels: [(HOSTNAME, host), ("disk", disk)]
                .map(|(k, v)| (k.to_owned(), v.to_owned()))
                .into(),
            taints,
        };
        vec![
            server("vps-1", "vps-1", "hdd", Vec::new()),
            server("vps-2", "host-2", "ssd", Vec::new()),
            server("vps-3", "vps-3", "ssd", vec![own_taint("vps-3", "u")]),
        ]
    }

    fn names(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|n| (*n).to_owned()).collect()
    }

    fn on(chosen: &[&str], otherwise: Otherwise) -> ServerChoice {
        ServerChoice::Servers {
            servers: names(chosen),
            otherwise,
        }
    }

    fn deployment(pod: &Value) -> Value {
        json!({"spec": {"template": {"spec": pod}}})
    }

    fn placed(object: &Value, choice: &ServerChoice) -> Value {
        with_choice(object, "apps/v1", "Deployment", choice, &servers()).unwrap()
    }

    fn read(object: &Value) -> Option<ServerChoice> {
        choice_of(object, "apps/v1", "Deployment", &servers())
    }

    #[test]
    fn every_choice_reads_back_as_it_was_made_and_leaves_no_trace() {
        let plain = deployment(&json!({"containers": []}));
        let disk = BTreeMap::from([("disk".to_owned(), "ssd".to_owned())]);
        for choice in [
            ServerChoice::All {
                reserved: names(&["vps-3"]),
            },
            on(&["vps-2"], Otherwise::Wait),
            on(&["vps-1", "vps-3"], Otherwise::UseAnother),
            ServerChoice::Labels {
                labels: disk,
                otherwise: Otherwise::Wait,
            },
        ] {
            let object = placed(&plain, &choice);
            assert_eq!(read(&object).as_ref(), Some(&choice));
            let all = ServerChoice::All {
                reserved: BTreeSet::new(),
            };
            assert_eq!(placed(&object, &all), plain, "{choice:?}");
        }
    }

    #[test]
    fn only_server_choices_that_read_back_as_chosen_are_planned() {
        let mut nodes = servers();
        for node in nodes.iter_mut().skip(1) {
            node.taints = vec![own_taint("gpu", "u")];
        }
        let resource = ResourceRef {
            group: "apps".to_owned(),
            version: "v1".to_owned(),
            resource: "deployments".to_owned(),
        };
        let objects = [crate::Fetched {
            resource: resource.clone(),
            name: "web".to_owned(),
            object: json!({
                "apiVersion": "apps/v1", "kind": "Deployment",
                "metadata": {"name": "web", "namespace": "demo", "resourceVersion": "1"},
                "spec": {"template": {"spec": {"containers": []}}}
            }),
        }];
        let snapshot = zeabur_graph::Snapshot {
            namespace: "demo".to_owned(),
            ..zeabur_graph::Snapshot::default()
        };
        let reads = crate::Reads {
            objects: &objects,
            ..crate::Reads::default()
        };
        let planned = |choice| {
            let mut input = crate::Input::new(&snapshot, "2026-10-15T00:00:00Z");
            input.reads = &reads;
            input.cluster.servers = Some(&nodes);
            crate::plan(
                input,
                &crate::PlanRequest {
                    changes: vec![crate::Change::Servers(ServersChange {
                        resource: resource.clone(),
                        name: "web".to_owned(),
                        choice,
                    })],
                },
            )
        };
        let all = ServerChoice::All {
            reserved: names(&["vps-2"]),
        };
        assert_eq!(planned(all).unwrap_err().code, "servers_mismatch");
        assert!(planned(on(&["vps-2"], Otherwise::Wait)).is_ok());
        assert!(
            planned(ServerChoice::All {
                reserved: names(&["vps-2", "vps-3"])
            })
            .is_ok()
        );
    }

    #[test]
    fn a_chosen_node_is_named_by_its_host_name_and_its_taint_is_tolerated() {
        let object = placed(
            &deployment(&json!({})),
            &on(&["vps-2", "vps-3"], Otherwise::Wait),
        );
        let pod = &object["spec"]["template"]["spec"];
        let affinity = &pod["affinity"]["nodeAffinity"];
        let terms =
            &affinity["requiredDuringSchedulingIgnoredDuringExecution"]["nodeSelectorTerms"];
        assert_eq!(
            terms[0]["matchExpressions"],
            json!([{"key": HOSTNAME, "operator": "In", "values": ["host-2", "vps-3"]}])
        );
        assert_eq!(
            pod["tolerations"],
            json!([{"key": "dedicated", "operator": "Equal", "value": "vps-3"}])
        );
    }

    #[test]
    fn what_a_choice_does_not_know_stays() {
        let pod = json!({
            "affinity": {"podAntiAffinity": {"preferredDuringSchedulingIgnoredDuringExecution": []}},
            "topologySpreadConstraints": [{"maxSkew": 1}],
            "tolerations": [{"key": "elsewhere", "operator": "Exists"}],
            "nodeSelector": {"disk": "ssd"},
        });
        let object = placed(&deployment(&pod), &on(&["vps-1"], Otherwise::Wait));
        let after = &object["spec"]["template"]["spec"];
        for field in ["topologySpreadConstraints", "tolerations"] {
            assert_eq!(after[field], pod[field]);
        }
        assert_eq!(
            after["affinity"]["podAntiAffinity"],
            pod["affinity"]["podAntiAffinity"]
        );
        assert!(
            after.get("nodeSelector").is_none(),
            "the choice replaces it"
        );
    }

    #[test]
    fn a_node_selector_is_a_choice_by_label_and_other_operators_are_none() {
        let by_label = read(&deployment(&json!({"nodeSelector": {"disk": "ssd"}})));
        assert!(matches!(by_label, Some(ServerChoice::Labels { .. })));
        let term = |expression: Value| {
            deployment(&json!({"affinity": {"nodeAffinity": {
                "requiredDuringSchedulingIgnoredDuringExecution":
                    {"nodeSelectorTerms": [{"matchExpressions": [expression]}]}}}}))
        };
        for expression in [
            json!({"key": "disk", "operator": "NotIn", "values": ["hdd"]}),
            json!({"key": "disk", "operator": "In", "values": ["ssd", "nvme"]}),
        ] {
            assert_eq!(read(&term(expression)), None);
        }
    }

    #[test]
    fn a_database_keeps_its_choice_where_its_operator_reads_it() {
        let choice = on(&["vps-1"], Otherwise::Wait);
        for (api_version, kind, at) in [
            (
                "postgresql.cnpg.io/v1",
                "Cluster",
                "/spec/affinity/nodeAffinity",
            ),
            (
                "k8s.mariadb.com/v1alpha1",
                "MariaDB",
                "/spec/affinity/nodeAffinity",
            ),
            (
                "dragonflydb.io/v1alpha1",
                "Dragonfly",
                "/spec/affinity/nodeAffinity",
            ),
            (
                "moco.cybozu.com/v1beta2",
                "MySQLCluster",
                "/spec/podTemplate/spec/affinity/nodeAffinity",
            ),
        ] {
            let object = json!({"spec": {"replicas": 1}});
            let out = with_choice(&object, api_version, kind, &choice, &servers()).unwrap();
            assert!(out.pointer(at).is_some(), "{kind}: {out}");
            assert_eq!(
                choice_of(&out, api_version, kind, &servers()),
                Some(choice.clone())
            );
        }
    }
}
