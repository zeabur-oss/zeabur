//! Component installation data for the API.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use zeabur_catalog_engine::installed as engine;

/// How a component was installed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "kebab-case")]
pub enum InstallSource {
    /// Packaged and upgraded by k3s.
    K3s,
    /// Packaged and upgraded by RKE2.
    Rke2,
    /// A `HelmChart` Zeabur wrote, which Zeabur can remove.
    Zeabur,
    /// A k3s `HelmChart` object installing from a chart repository.
    HelmChart,
    /// A Helm release (found by its workloads' `helm.sh/chart` label).
    Helm,
    /// Anything else: plain manifests, an operator, a tool Zeabur does not read.
    Other,
}

/// The installed version against the tested one. An open set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "kebab-case")]
pub enum ComponentUpgrade {
    /// The tested version.
    Current,
    /// Behind by a patch.
    BehindPatch,
    /// Behind by a minor.
    BehindMinor,
    /// Behind by a major: read the upgrade notes first.
    BehindMajor,
    /// Newer than the tested version.
    Ahead,
    /// The versions could not be compared.
    Unknown,
}

/// One installed component.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Installation {
    /// The catalogue component (`traefik`).
    pub component: String,
    /// Its name for people (`Traefik Proxy`).
    pub display_name: String,
    /// How it was installed.
    pub source: InstallSource,
    /// Something of it other than its CRDs is on the cluster. A removal keeps the CRDs, so CRDs
    /// alone are what is left of a component, not a component that works.
    pub running: bool,
    /// The installed chart version, when it can be read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// The tool that manages it and upgrades it (`k3s`, `RKE2`): never flagged for an upgrade.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub managed_by: Option<String>,
    /// The packaged `HelmChart` in `kube-system` (`traefik`, `rke2-traefik`). A `HelmChartConfig`
    /// of the same name changes its values [k3s-helmchartconfig]. Absent when the distribution
    /// deploys the component as plain manifests, as k3s does with metrics-server.
    ///
    /// [k3s-helmchartconfig]: https://github.com/k3s-io/docs/blob/ecbbc13dce8d347cac529d6db585e5f647074edb/docs/add-ons/helm.md#customizing-packaged-components-with-helmchartconfig
    #[serde(skip_serializing_if = "Option::is_none")]
    pub packaged_chart: Option<String>,
    /// The chart version the catalogue tested, when it pins one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tested: Option<String>,
    /// The installed version against the tested one. Absent when it is managed by k3s or RKE2, or
    /// the version is not known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub upgrade: Option<ComponentUpgrade>,
    /// The steps Zeabur has not started, by release name: until none is left, the component is
    /// not installed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unstarted: Vec<String>,
    /// Zeabur's own objects for it ([`crate::zeabur`]) are missing or from another Zeabur
    /// version: its plan writes them again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub outdated: bool,
    /// The `HelmChart`s Zeabur wrote for it that the k3s Helm controller still runs, by release
    /// name. Installing it again moves each release to the component's Job.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub helm_charts: Vec<String>,
}

impl From<engine::InstallSource> for InstallSource {
    fn from(value: engine::InstallSource) -> Self {
        match value {
            engine::InstallSource::K3s => Self::K3s,
            engine::InstallSource::Rke2 => Self::Rke2,
            engine::InstallSource::Zeabur => Self::Zeabur,
            engine::InstallSource::HelmChart => Self::HelmChart,
            engine::InstallSource::Helm => Self::Helm,
            engine::InstallSource::Other => Self::Other,
        }
    }
}

impl From<engine::ComponentUpgrade> for ComponentUpgrade {
    fn from(value: engine::ComponentUpgrade) -> Self {
        match value {
            engine::ComponentUpgrade::Current => Self::Current,
            engine::ComponentUpgrade::BehindPatch => Self::BehindPatch,
            engine::ComponentUpgrade::BehindMinor => Self::BehindMinor,
            engine::ComponentUpgrade::BehindMajor => Self::BehindMajor,
            engine::ComponentUpgrade::Ahead => Self::Ahead,
            engine::ComponentUpgrade::Unknown => Self::Unknown,
        }
    }
}

impl From<engine::Installation> for Installation {
    fn from(i: engine::Installation) -> Self {
        Self {
            component: i.component,
            display_name: i.display_name,
            source: i.source.into(),
            running: i.running,
            version: i.version,
            managed_by: i.managed_by,
            packaged_chart: i.packaged_chart,
            tested: i.tested,
            upgrade: i.upgrade.map(Into::into),
            unstarted: i.unstarted,
            outdated: false,
            helm_charts: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use zeabur_catalog_engine::facts::ClusterFacts;
    use zeabur_catalog_format::common::Distribution;

    use super::*;
    fn installation(id: &str, facts: &ClusterFacts, distribution: Distribution) -> Installation {
        let snapshot = crate::api::fixture().unwrap();
        engine::installation(
            id,
            &snapshot.components[id].declaration,
            facts,
            Some(distribution),
        )
        .into()
    }
    fn compare(a: &str, b: &str) -> ComponentUpgrade {
        engine::compare(a, b).into()
    }
    #[test]
    fn versions_compare_by_major_minor_and_patch() {
        assert_eq!(compare("v1.21.2", "v1.21.2"), ComponentUpgrade::Current);
        assert_eq!(compare("v1.19.1", "v1.21.2"), ComponentUpgrade::BehindMinor);
        assert_eq!(compare("40.0.0", "41.7.1"), ComponentUpgrade::BehindMajor);
        assert_eq!(compare("41.7.0", "41.7.1"), ComponentUpgrade::BehindPatch);
        assert_eq!(compare("42.0.0", "41.7.1"), ComponentUpgrade::Ahead);
        assert_eq!(compare("main", "41.7.1"), ComponentUpgrade::Unknown);
    }

    #[test]
    fn k3s_packaged_traefik_is_managed_by_k3s_and_never_flagged() {
        let mut facts = ClusterFacts::default();
        facts.version = "v1.36.5+k3s1".to_owned();
        facts.k3s_helm_charts.insert(
            "kube-system/traefik".to_owned(),
            "https://%{KUBERNETES_API}%/static/charts/traefik-41.6.101+up41.6.1.tgz".to_owned(),
        );
        let found = installation("traefik", &facts, Distribution::K3s);
        assert_eq!(found.source, InstallSource::K3s);
        assert_eq!(found.managed_by.as_deref(), Some("k3s"));
        assert_eq!(found.version.as_deref(), Some("41.6.101+up41.6.1"));
        assert_eq!(found.upgrade, None);
        assert_eq!(found.packaged_chart.as_deref(), Some("traefik"));
        let metrics = installation("metrics-server", &facts, Distribution::K3s);
        assert_eq!(metrics.managed_by.as_deref(), Some("k3s"));
        assert_eq!(metrics.packaged_chart, None);
        assert_eq!(metrics.upgrade, None);
    }

    #[test]
    fn a_chart_zeabur_wrote_is_zeaburs_whatever_else_detection_finds() {
        let mut facts = ClusterFacts::default();
        facts.crds.insert("certificates.cert-manager.io".to_owned());
        let found = installation("cert-manager", &facts, Distribution::K3s);
        assert_eq!(found.source, InstallSource::Other);

        let key = "kube-system/cert-manager".to_owned();
        facts.k3s_helm_chart_labels.insert(
            key.clone(),
            [
                (
                    zeabur_catalog_engine::objects::MANAGED_BY.to_owned(),
                    "zeabur".to_owned(),
                ),
                (
                    zeabur_catalog_engine::objects::COMPONENT.to_owned(),
                    "cert-manager".to_owned(),
                ),
            ]
            .into(),
        );
        facts
            .k3s_helm_chart_versions
            .insert(key, "v1.21.3".to_owned());
        let found = installation("cert-manager", &facts, Distribution::K3s);
        assert_eq!(found.source, InstallSource::Zeabur);
        assert_eq!(found.version.as_deref(), Some("v1.21.3"));
    }

    #[test]
    fn rke2_packaged_charts_are_managed_by_rke2_and_never_flagged() {
        let mut facts = ClusterFacts::default();
        facts.version = "v1.36.5+rke2r1".to_owned();
        facts.rke2_packaged_charts.insert(
            "kube-system/rke2-traefik".to_owned(),
            "https://rke2-charts.rancher.io/assets/rke2-traefik/rke2-traefik-39.0.501+up39.0.5.tgz"
                .to_owned(),
        );
        facts
            .rke2_packaged_charts
            .insert("kube-system/rke2-metrics-server".to_owned(), String::new());
        facts.workload_labels.push((
            "Deployment".to_owned(),
            [(
                "helm.sh/chart".to_owned(),
                "metrics-server-3.12.200".to_owned(),
            )]
            .into(),
        ));
        let traefik = installation("traefik", &facts, Distribution::Rke2);
        assert_eq!(traefik.source, InstallSource::Rke2);
        assert_eq!(traefik.managed_by.as_deref(), Some("RKE2"));
        assert_eq!(traefik.version.as_deref(), Some("39.0.501+up39.0.5"));
        assert_eq!(traefik.upgrade, None);
        assert_eq!(traefik.packaged_chart.as_deref(), Some("rke2-traefik"));
        let metrics = installation("metrics-server", &facts, Distribution::Rke2);
        assert_eq!(metrics.source, InstallSource::Rke2);
        assert_eq!(
            metrics.packaged_chart.as_deref(),
            Some("rke2-metrics-server")
        );
        assert_eq!(metrics.version, None);
        assert_eq!(metrics.upgrade, None);
    }

    #[test]
    fn a_repository_helm_chart_is_compared() {
        let mut facts = ClusterFacts::default();
        facts
            .k3s_helm_charts
            .insert("kube-system/traefik".to_owned(), "traefik".to_owned());
        facts
            .k3s_helm_chart_versions
            .insert("kube-system/traefik".to_owned(), "43.3.0".to_owned());
        let found = installation("traefik", &facts, Distribution::K3s);
        assert_eq!(found.source, InstallSource::HelmChart);
        assert_eq!(found.upgrade, Some(ComponentUpgrade::Current));
    }
}
