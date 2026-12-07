//! system-upgrade-controller: which Kubernetes version the cluster's nodes are being upgraded to,
//! from its `Plan` objects [suc-plan].
//!
//! A Plan names a channel (a URL the controller resolves to the newest version) or a fixed
//! version; the controller writes what that resolved to in `status.latestVersion` and the nodes it
//! is upgrading now in `status.applying`. Zeabur reports those; it makes no outbound request of its
//! own to learn about newer versions.
//!
//! The fields read are in [`crd`].
//!
//! [suc-plan]: https://github.com/rancher/system-upgrade-controller/blob/v0.21.1/pkg/apis/upgrade.cattle.io/v1/types.go

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
#[expect(
    clippy::disallowed_types,
    reason = "a module reads any kind through the generic list path"
)]
use zeabur_kube::DynamicObject;
use zeabur_model::Status;

use crate::{Module, Read, filled, try_parsed};

pub mod crd;

/// The `apiVersion` a `Plan` is read as, named in a gap.
const VERSION: &str = "upgrade.cattle.io/v1";

/// The module.
pub static MODULE: Module = Module {
    id: "system-upgrade-controller",
    component: Some("system-upgrade-controller"),
    capability: "node-updates",
    reads: &[PLANS],
    http: &[],
};

/// `upgrade.cattle.io/v1` `Plan`, in every namespace.
pub const PLANS: Read = Read {
    group: "upgrade.cattle.io",
    version: "v1",
    resource: "plans",
    kind: "Plan",
};

/// A Plan, reduced to what an upgrade overview needs.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = SystemUpgradeControllerPlan)]
pub struct Plan {
    /// Its namespace.
    pub namespace: String,
    /// Its name.
    pub name: String,
    /// `spec.channel`: the URL the controller resolves to the newest version.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
    /// `spec.version`: a fixed target version.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// `status.latestVersion`: what the channel (or `version`) resolved to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latest_version: Option<String>,
    /// `status.applying`: the nodes being upgraded now.
    pub applying: Vec<String>,
    /// Fields that could not be read, so a conclusion above is not known.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<Status>,
}

/// What system-upgrade-controller adds to the cluster's upgrades.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = SystemUpgradeControllerUpgrades)]
pub struct Upgrades {
    /// The Plans, by namespace and name.
    pub plans: Vec<Plan>,
}

/// Each Plan's fields from its object, sorted by namespace and name.
///
/// A Plan that does not read as its kind is one row with no fields and the reason in `errors`. One
/// with no `status` is a Plan the controller has not reported on yet.
///
/// Edge: takes the generic list ([`crate::Reading::Objects`]); each object reads alone, so one that
/// does not read is named.
#[must_use]
#[expect(
    clippy::disallowed_types,
    reason = "takes the generic list (`crate::Reading::Objects`)"
)]
pub fn plans(objects: &[DynamicObject]) -> Vec<Plan> {
    let mut plans: Vec<Plan> = objects.iter().map(plan).collect();
    plans.sort_by(|a, b| (&a.namespace, &a.name).cmp(&(&b.namespace, &b.name)));
    plans
}

/// Edge: takes an object of the generic list ([`crate::Reading::Objects`]) and reads it as its
/// kind, so one that does not read is named.
#[expect(
    clippy::disallowed_types,
    reason = "takes an object of the generic list (`crate::Reading::Objects`) and reads it as its kind"
)]
fn plan(object: &DynamicObject) -> Plan {
    let namespace = object.metadata.namespace.clone().unwrap_or_default();
    let name = object.metadata.name.clone().unwrap_or_default();
    let parsed = match try_parsed::<crd::Plan>(object) {
        Ok(parsed) => parsed,
        Err(error) => {
            return Plan {
                errors: vec![Status::invalid_field(
                    VERSION,
                    "Plan",
                    &name,
                    "",
                    &error.error,
                )],
                namespace,
                name,
                ..Plan::default()
            };
        }
    };
    let status = parsed.status.unwrap_or_default();
    Plan {
        namespace,
        name,
        channel: filled(parsed.spec.channel.as_ref()),
        version: filled(parsed.spec.version.as_ref()),
        latest_version: filled(status.latest_version.as_ref()),
        applying: status.applying,
        errors: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn object(value: serde_json::Value) -> DynamicObject {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn a_plan_gives_its_channel_latest_version_and_nodes_in_progress() {
        let plans = plans(&[object(json!({
            "apiVersion": "upgrade.cattle.io/v1", "kind": "Plan",
            "metadata": {"name": "server-plan", "namespace": "system-upgrade"},
            "spec": {"channel": "https://update.k3s.io/v1-release/channels/stable",
                     "upgrade": {"image": "rancher/k3s-upgrade"}},
            "status": {"latestVersion": "v1.36.5-k3s1", "applying": ["node-1"]}
        }))]);
        assert_eq!(plans[0].latest_version.as_deref(), Some("v1.36.5-k3s1"));
        assert_eq!(plans[0].applying, ["node-1"]);
        assert!(plans[0].version.is_none());
        assert_eq!(plans[0].errors, []);
    }

    #[test]
    fn a_plan_with_no_status_yet_reads_and_a_status_that_does_not_read_is_a_gap() {
        let plans = plans(&[
            object(json!({
                "apiVersion": "upgrade.cattle.io/v1", "kind": "Plan",
                "metadata": {"name": "new", "namespace": "system-upgrade"},
                "spec": {"version": "v1.36.5+k3s1"}
            })),
            object(json!({
                "apiVersion": "upgrade.cattle.io/v1", "kind": "Plan",
                "metadata": {"name": "odd", "namespace": "system-upgrade"},
                "spec": {"version": "v1.36.5+k3s1"},
                "status": {"applying": "node-1", "latestVersion": "v1.36.5+k3s1"}
            })),
            object(json!({
                "apiVersion": "upgrade.cattle.io/v1", "kind": "Plan",
                "metadata": {"name": "bare", "namespace": "system-upgrade"}
            })),
        ]);
        let by_name = |name: &str| plans.iter().find(|p| p.name == name).unwrap();
        assert_eq!(by_name("new").version.as_deref(), Some("v1.36.5+k3s1"));
        assert_eq!(by_name("new").applying, Vec::<String>::new());
        assert_eq!(by_name("new").errors, []);
        for unreadable in [by_name("odd"), by_name("bare")] {
            assert_eq!(unreadable.errors.len(), 1);
            assert_eq!(unreadable.namespace, "system-upgrade");
            assert_eq!(
                (
                    &unreadable.latest_version,
                    &unreadable.version,
                    &unreadable.applying
                ),
                (&None, &None, &Vec::new())
            );
        }
        assert_eq!(plans.len(), 3);
    }

    #[test]
    fn the_example_of_the_pinned_release_reads() {
        let objects: Vec<DynamicObject> = serde_saphyr::from_multiple(include_str!(
            "../fixtures/upstream/system-upgrade-controller-v0.21.1/k3s-upgrade-example.yaml"
        ))
        .unwrap();
        let plans = plans(&objects);
        assert_eq!(plans.len(), 2);
        assert_eq!(plans[0].name, "k3s-agent");
        assert_eq!(plans[0].version.as_deref(), Some("v1.20.11+k3s1"));
        // An example has no `status`: the controller writes it.
        assert_eq!(plans[0].errors, []);
    }

    #[test]
    fn extra_fields_still_read() {
        let plans = plans(&[object(json!({
            "apiVersion": "upgrade.cattle.io/v1", "kind": "Plan",
            "metadata": {"name": "new", "namespace": "system-upgrade"},
            "spec": {"channel": "c", "futureField": [1], "window": {"days": ["mon"]}},
            "status": {"latestVersion": "v1", "applying": [], "conditions": [{"type": "Complete", "status": "Maybe"}]}
        }))]);
        assert_eq!(plans[0].errors, []);
        assert_eq!(plans[0].latest_version.as_deref(), Some("v1"));
    }
}
