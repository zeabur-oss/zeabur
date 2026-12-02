//! system-upgrade-controller: which Kubernetes version the cluster's nodes are being upgraded to,
//! from its `Plan` objects [suc-plan].
//!
//! A Plan names a channel (a URL the controller resolves to the newest version) or a fixed
//! version; the controller writes what that resolved to in `status.latestVersion` and the nodes it
//! is upgrading now in `status.applying`. Zeabur reports those; it makes no outbound request of its
//! own to learn about newer versions.
//!
//! The fields read are in `view`.
//!
//! [suc-plan]: https://github.com/rancher/system-upgrade-controller/blob/v0.21.1/pkg/apis/upgrade.cattle.io/v1/types.go

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use zeabur_kube::DynamicObject;
use zeabur_model::ViewGap;

use self::view::Plan as PlanView;
use crate::view::{read, unique};
use crate::{Module, NotReadable, Read, filled};

mod view;

const VERSION: &str = "system-upgrade-controller v0.21.1";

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
    pub unread: Vec<ViewGap>,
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
/// # Errors
///
/// When an object is not the shape the view expects at all, such as a `spec` that is not a map.
pub fn plans(objects: &[DynamicObject]) -> Result<Vec<Plan>, NotReadable> {
    let mut plans = objects.iter().map(plan).collect::<Result<Vec<_>, _>>()?;
    plans.sort_by(|a, b| (&a.namespace, &a.name).cmp(&(&b.namespace, &b.name)));
    Ok(plans)
}

fn plan(object: &DynamicObject) -> Result<Plan, NotReadable> {
    let parsed: PlanView = read(object, VERSION)?;
    let mut gaps = Vec::new();
    let (channel, version) = match &parsed.spec {
        None => {
            gaps.push(ViewGap::unset("spec", VERSION));
            (None, None)
        }
        Some(spec) => (
            filled(spec.channel.get("spec.channel", VERSION, &mut gaps)),
            filled(spec.version.get("spec.version", VERSION, &mut gaps)),
        ),
    };
    // No `status` is a plan the controller has not reported on yet.
    let (latest_version, applying) = parsed.status.as_ref().map_or_else(
        || (None, Vec::new()),
        |status| {
            (
                filled(
                    status
                        .latest_version
                        .get("status.latestVersion", VERSION, &mut gaps),
                ),
                status
                    .applying
                    .get("status.applying", VERSION, &mut gaps)
                    .cloned()
                    .unwrap_or_default(),
            )
        },
    );
    Ok(Plan {
        namespace: object.metadata.namespace.clone().unwrap_or_default(),
        name: object.metadata.name.clone().unwrap_or_default(),
        channel,
        version,
        latest_version,
        applying,
        unread: unique(&gaps),
    })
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
        }))])
        .unwrap();
        assert_eq!(plans[0].latest_version.as_deref(), Some("v1.36.5-k3s1"));
        assert_eq!(plans[0].applying, ["node-1"]);
        assert!(plans[0].version.is_none());
        assert_eq!(plans[0].unread, []);
    }

    #[test]
    fn a_missing_spec_and_a_field_of_another_shape_are_gaps_and_a_missing_status_is_not() {
        let plans = plans(&[
            object(json!({
                "apiVersion": "upgrade.cattle.io/v1", "kind": "Plan",
                "metadata": {"name": "bare", "namespace": "system-upgrade"}
            })),
            object(json!({
                "apiVersion": "upgrade.cattle.io/v1", "kind": "Plan",
                "metadata": {"name": "odd", "namespace": "system-upgrade"},
                "spec": {"version": "v1.36.5+k3s1"},
                "status": {"applying": "node-1", "latestVersion": "v1.36.5+k3s1"}
            })),
        ])
        .unwrap();
        let paths = |plan: &Plan| {
            plan.unread
                .iter()
                .map(|g| g.path.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(paths(&plans[0]), ["spec"]);
        assert_eq!(paths(&plans[1]), ["status.applying"]);
        assert_eq!(plans[1].latest_version.as_deref(), Some("v1.36.5+k3s1"));
        assert_eq!(plans[1].applying, Vec::<String>::new());
    }

    #[test]
    fn the_example_of_the_pinned_release_reads() {
        let objects: Vec<DynamicObject> = serde_saphyr::from_multiple(include_str!(
            "../fixtures/upstream/system-upgrade-controller-v0.21.1/k3s-upgrade-example.yaml"
        ))
        .unwrap();
        let plans = plans(&objects).unwrap();
        assert_eq!(plans.len(), 2);
        assert_eq!(plans[0].name, "k3s-agent");
        assert_eq!(plans[0].version.as_deref(), Some("v1.20.11+k3s1"));
        // An example has no `status`: the controller writes it.
        assert_eq!(plans[0].unread, []);
    }

    #[test]
    fn extra_fields_still_read() {
        let plans = plans(&[object(json!({
            "apiVersion": "upgrade.cattle.io/v1", "kind": "Plan",
            "metadata": {"name": "new", "namespace": "system-upgrade"},
            "spec": {"channel": "c", "futureField": [1], "window": {"days": ["mon"]}},
            "status": {"latestVersion": "v1", "applying": [], "conditions": [{"type": "Complete", "status": "Maybe"}]}
        }))])
        .unwrap();
        assert_eq!(plans[0].unread, []);
    }
}
