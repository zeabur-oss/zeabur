//! Prometheus Blackbox Exporter: whether a domain answers [blackbox].
//!
//! A `VMProbe` in the project's namespace has VictoriaMetrics ask the exporter about one URL every
//! minute. The exporter's `http_2xx` module follows redirects and passes on a 2xx. The probe gives
//! its series the project's `namespace` label, so the project's members may read them and the
//! project's channels get the alert.
//!
//! The check runs from inside the cluster, so it does not see an outage between the cluster and
//! the visitor.
//!
//! The fields written and read are in [`crd`]; `instance` is the URL [vmprobe-config].
//!
//! [blackbox]: https://github.com/prometheus/blackbox_exporter
//! [vmprobe-config]: https://github.com/VictoriaMetrics/operator/blob/v0.75.2/internal/controller/operator/factory/vmscrapes/probe.go

pub mod crd;
pub mod history;

use std::collections::BTreeMap;

use zeabur_kube::k8s_openapi::api::apps::v1::Deployment;
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_model::adapters::provenance::{MANAGED_BY_LABEL, managed_by};

use self::crd::{VMProbe, VmProbeSpec, VmProbeStaticTargets, VmProbeTargets, VmProberSpec};
use crate::prometheus_api::PrometheusRange;
use crate::{Module, Read};

/// The module.
pub static MODULE: Module = Module {
    id: "blackbox-exporter",
    component: Some("blackbox-exporter"),
    capability: "uptime-probes",
    reads: &[PROBES, DEPLOYMENTS],
    http: &[],
};

/// `operator.victoriametrics.com/v1beta1` `VMProbe`, in the project's namespace.
pub const PROBES: Read = Read {
    group: "operator.victoriametrics.com",
    version: "v1beta1",
    resource: "vmprobes",
    kind: "VMProbe",
};

/// `apps/v1` `Deployment`: the exporter's own, [`EXPORTER`].
pub const DEPLOYMENTS: Read = Read {
    group: "apps",
    version: "v1",
    resource: "deployments",
    kind: "Deployment",
};

/// The namespace and name of the exporter's Deployment and Service, as Zeabur Catalog installs it.
pub const EXPORTER: (&str, &str) = (
    "observability",
    "blackbox-exporter-prometheus-blackbox-exporter",
);

/// Who manages the probes Zeabur makes, as [`MANAGED_BY_LABEL`] says it.
const MANAGED_BY: &str = "zeabur";

/// The exporter's port.
const PORT: u16 = 9115;

/// Whether the exporter runs: one available replica.
#[must_use]
pub fn running(exporter: &Deployment) -> bool {
    exporter
        .status
        .as_ref()
        .and_then(|status| status.available_replicas)
        .is_some_and(|n| n > 0)
}

/// The probe that checks `url` every minute for project `namespace`. It is named `name`,
/// and labelled as Zeabur's ([`is_ours`]).
#[must_use]
pub fn probe(namespace: &str, name: &str, url: &str) -> VMProbe {
    let (exporter_namespace, service) = EXPORTER;
    let mut probe = VMProbe::new(
        name,
        VmProbeSpec {
            job_name: Some("uptime".to_owned()),
            module: Some("http_2xx".to_owned()),
            interval: Some("60s".to_owned()),
            vm_prober_spec: VmProberSpec {
                url: format!("{service}.{exporter_namespace}.svc:{PORT}"),
            },
            targets: VmProbeTargets {
                fixed: Some(VmProbeStaticTargets {
                    targets: vec![url.to_owned()],
                    labels: BTreeMap::from([("namespace".to_owned(), namespace.to_owned())]),
                }),
            },
        },
    );
    probe.metadata.labels = Some([(MANAGED_BY_LABEL.to_owned(), MANAGED_BY.to_owned())].into());
    probe
}

/// Whether [`probe`] made the probe with this `metadata`, so it goes with its domain. One a person
/// wrote does not say so.
#[must_use]
pub fn is_ours(metadata: &ObjectMeta) -> bool {
    managed_by(metadata) == Some(MANAGED_BY)
}

/// The URLs `probe` checks.
#[must_use]
pub fn targets(probe: &VMProbe) -> &[String] {
    probe
        .spec
        .targets
        .fixed
        .as_ref()
        .map_or(&[], |fixed| &fixed.targets)
}

/// The instant queries of a project's checks; each answers one series per URL, by `instance`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Queries {
    /// `1` when the last check got an answer, else `0`.
    pub up: String,
    /// The seconds the last check took.
    pub duration: String,
    /// The share of the last 7 days' checks that got an answer.
    pub answered: String,
}

/// The queries for the project `namespace`, a DNS label, so it needs no quoting. None looks back
/// more than `window` seconds.
#[must_use]
pub fn queries(namespace: &crate::prometheus_api::Namespace, window: i64) -> Queries {
    let (now, week) = (window.min(300), window.min(PrometheusRange::Week.seconds()));
    let success = format!("probe_success{{namespace=\"{namespace}\"}}");
    let duration = format!("probe_duration_seconds{{namespace=\"{namespace}\"}}");
    Queries {
        up: format!("min by (instance) (last_over_time({success}[{now}s]))"),
        duration: format!("max by (instance) (last_over_time({duration}[{now}s]))"),
        answered: format!("avg by (instance) (avg_over_time({success}[{week}s]))"),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_probe_asks_the_exporter_about_one_url_and_names_the_project() {
        let probe = probe("shop", "shop.example.com", "https://shop.example.com");
        assert_eq!(
            serde_json::to_value(&probe).unwrap(),
            json!({
                "apiVersion": "operator.victoriametrics.com/v1beta1",
                "kind": "VMProbe",
                "metadata": {"name": "shop.example.com",
                    "labels": {"app.kubernetes.io/managed-by": "zeabur"}},
                "spec": {
                    "jobName": "uptime",
                    "module": "http_2xx",
                    "interval": "60s",
                    "vmProberSpec": {"url":
                        "blackbox-exporter-prometheus-blackbox-exporter.observability.svc:9115"},
                    "targets": {"static": {
                        "targets": ["https://shop.example.com"],
                        "labels": {"namespace": "shop"},
                    }},
                },
            })
        );
        assert_eq!(targets(&probe), ["https://shop.example.com"]);
    }

    /// A probe may find its targets by Ingress instead.
    #[test]
    fn a_probe_without_fixed_targets_checks_no_url_that_zeabur_knows() {
        let probe: VMProbe = serde_json::from_value(json!({
            "apiVersion": "operator.victoriametrics.com/v1beta1", "kind": "VMProbe",
            "metadata": {"name": "all"},
            "spec": {"vmProberSpec": {"url": "blackbox:9115"},
                     "targets": {"ingress": {"selector": {}}}},
        }))
        .unwrap();
        assert_eq!(targets(&probe), [""; 0]);
    }
}
