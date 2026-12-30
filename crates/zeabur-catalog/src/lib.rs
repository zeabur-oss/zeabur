#![doc = include_str!("../README.md")]
#![cfg_attr(
    test,
    allow(
        clippy::disallowed_types,
        clippy::disallowed_methods,
        reason = "tests build JSON fixtures; the non-test build checks production code"
    )
)]

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use zeabur_catalog_engine::facts::ClusterFacts;
use zeabur_catalog_format::common::Distribution;
pub use zeabur_catalog_format::component::{Addon, DetectedWorkload, Detection};

pub mod api;
pub mod cluster;
pub mod install;
pub mod installed;
pub mod measured;
pub mod readme;
pub mod templates;
pub mod versions;
pub mod zeabur;

pub use installed::{ComponentUpgrade, InstallSource, Installation};
pub use measured::{ComponentMemory, IdleUse, MeasuredPod, WorkUse, component_memory, idle};
pub use templates::{
    Catalog, Dropped, Encoding, Generated, RenderError, RenderOptions, Rendered, Template,
};
/// The types of Zeabur Catalog's files.
pub use zeabur_catalog_format as format;

/// One component of the catalogue: an upstream project that provides a capability.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Component {
    /// Its id, the file name in the catalogue (`traefik`).
    pub id: String,
    /// The capability it provides (`ingress`), from `provides.capability`.
    pub capability: String,
    /// Human-readable name.
    pub display_name: String,
    /// The project's home page.
    pub homepage: String,
    /// Its licence (SPDX).
    pub license: String,
    /// What it gives the cluster, in one sentence, by language tag (`en`, `zh-TW`, `zh-CN`);
    /// `en` is always there.
    pub summary: BTreeMap<String, String>,
    /// What the component can access, by language tag.
    pub security: BTreeMap<String, String>,
    /// The distributions it supports (`k3s`, …).
    pub distributions: Vec<String>,
    /// The Kubernetes versions it supports, as a Helm chart's `kubeVersion` range.
    #[serde(skip)]
    #[schema(ignore)]
    pub kube_version: String,
    /// How to recognise an existing installation.
    #[serde(skip)]
    #[schema(ignore)]
    pub detection: Detection,
    /// The chart version the catalogue pins and tests, from its first release that names a
    /// chart this component is detected by.
    #[serde(skip)]
    #[schema(ignore)]
    pub tested_version: Option<String>,
    /// What it uses that Zeabur cannot install yet, from the catalog release Zeabur read; absent
    /// when Zeabur installs it, or has not read the catalog.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(value_type = Option<UnsupportedSchema>)]
    pub unsupported: Option<zeabur_catalog_engine::install::Unsupported>,
    /// The memory it uses, from Zeabur Catalog's measurement of its idle pods and the `use` of
    /// its work; absent when the catalogue has no measurement of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory: Option<ComponentMemory>,
}

/// The components of `snapshot` that provide a capability, sorted by capability and id.
#[must_use]
pub fn catalogue(snapshot: &api::Snapshot) -> Vec<Component> {
    let mut components: Vec<Component> = snapshot
        .components
        .values()
        .filter_map(|file| {
            let declaration = &file.declaration;
            let metadata = &declaration.metadata;
            Some(Component {
                id: file.id.clone(),
                capability: declaration.capability()?.to_owned(),
                display_name: metadata.name.clone(),
                homepage: metadata.homepage.clone(),
                license: metadata.license.clone(),
                summary: {
                    let mut summary: BTreeMap<String, String> = metadata
                        .locales
                        .iter()
                        .map(|(lang, l)| (lang.clone(), l.summary.trim().to_owned()))
                        .collect();
                    summary.insert("en".to_owned(), metadata.summary.trim().to_owned());
                    summary
                },
                security: declaration
                    .security
                    .locales
                    .iter()
                    .map(|(lang, l)| (lang.clone(), l.summary.trim().to_owned()))
                    .chain([(
                        "en".to_owned(),
                        declaration.security.summary.trim().to_owned(),
                    )])
                    .collect(),
                distributions: declaration
                    .distributions
                    .iter()
                    .filter(|d| **d != Distribution::Unknown)
                    .map(|d| d.as_str().to_owned())
                    .collect(),
                kube_version: declaration.kube_version.clone(),
                tested_version: zeabur_catalog_engine::installed::tested_version(declaration),
                memory: idle(&file.measurements)
                    .map(|idle| component_memory(idle, declaration.resources.as_ref())),
                detection: declaration.detection.clone(),
                unsupported: None,
            })
        })
        .collect();
    components.sort_by(|a, b| (&a.capability, &a.id).cmp(&(&b.capability, &b.id)));
    components
}

/// Whether a capability is present on the cluster, and on what evidence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Capability {
    /// The capability (`ingress`, `certificates`, …).
    pub name: String,
    /// `true` when any component of it was found.
    pub existing: bool,
    /// What was found, one line per match (`IngressClass controller
    /// traefik.io/ingress-controller`).
    pub evidence: Vec<String>,
    /// The catalogue's components for it: what to install when it is missing.
    pub components: Vec<Component>,
    /// The components found installed, with their versions and who manages them.
    pub installations: Vec<Installation>,
    /// For a missing capability, the component to install: the first in id order that runs
    /// here; `None` when it exists or none runs here.
    pub install: Option<ComponentRef>,
}

/// A catalogue component, as an install link names it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ComponentRef {
    /// The component's id (`k8up`), what `zeaburctl components export` and the component plan
    /// take.
    pub id: String,
    /// Its human-readable name (`K8up`).
    pub name: String,
}

impl From<&Component> for ComponentRef {
    fn from(component: &Component) -> Self {
        Self {
            id: component.id.clone(),
            name: component.display_name.clone(),
        }
    }
}

/// The component `id` of the catalogue.
#[must_use]
pub fn component_ref(catalogue: &[Component], id: &str) -> Option<ComponentRef> {
    catalogue
        .iter()
        .find(|c| c.id == id)
        .map(ComponentRef::from)
}

/// The distribution, as the catalogue names it, from kube-apiserver's version (`v1.36.5+k3s1`).
#[must_use]
pub fn distribution(facts: &ClusterFacts) -> Option<&'static str> {
    zeabur_catalog_engine::detect::distribution(facts).map(Distribution::as_str)
}

/// The component to install for a missing capability: the first in id order that runs here, on
/// the cluster's distribution (when the version names one the catalogue knows) and on its
/// Kubernetes.
fn install(components: &[Component], facts: &ClusterFacts) -> Option<ComponentRef> {
    let distribution = distribution(facts);
    components
        .iter()
        .filter(|c| {
            distribution.is_none_or(|d| c.distributions.iter().any(|x| x == d))
                && zeabur_catalog_engine::kube_version::admits(&c.kube_version, &facts.version)
                    .unwrap_or(false)
        })
        .min_by(|a, b| a.id.cmp(&b.id))
        .map(ComponentRef::from)
}

/// Each capability of the catalogue: existing (with the evidence) or not.
///
/// Zeabur reports that an installation is there, without judging it against the catalogue's
/// settings. A missing capability lists what could be installed, and the one to install. A probe
/// the person may not run finds nothing, so [`ClusterFacts::unreadable`] tells the interface to say
/// so.
#[must_use]
pub fn detect(
    snapshot: &api::Snapshot,
    components: &[Component],
    facts: &ClusterFacts,
) -> Vec<Capability> {
    let by_id: BTreeMap<_, _> = components.iter().map(|c| (&c.id, c)).collect();
    zeabur_catalog_engine::detect::detect(&snapshot.components, facts)
        .into_iter()
        .map(|found| {
            let components: Vec<_> = found
                .components
                .iter()
                .filter_map(|id| by_id.get(id).copied().cloned())
                .collect();
            let install = if found.existing {
                None
            } else {
                install(&components, facts)
            };
            Capability {
                name: found.name,
                existing: found.existing,
                evidence: found.evidence,
                components,
                installations: found.installations.into_iter().map(Into::into).collect(),
                install,
            }
        })
        .collect()
}

/// What a component uses that Zeabur cannot install yet.
#[derive(ToSchema)]
#[schema(as = Unsupported)]
#[serde(rename_all = "camelCase")]
#[expect(dead_code, reason = "only its schema is used")]
enum UnsupportedSchema {
    /// It adds values to other components' releases and has no Helm chart.
    ContributesWithoutChart,
    /// It has a release type, a Pod Security level or a way to generate an input that this
    /// build does not know.
    NewerRelease,
    /// Its file in the catalog release Zeabur read does not decode.
    Unreadable,
}

#[cfg(test)]
mod tests {
    use zeabur_catalog_engine::detect::running;

    use super::*;

    fn fixture() -> Vec<Component> {
        catalogue(&api::fixture().unwrap())
    }

    /// The fixture the tests read is the release the types that read the catalog come from:
    /// Cargo.lock pins zeabur-catalog-format to its commit.
    #[test]
    fn the_format_crate_is_from_the_fixture_commit() {
        let commit = api::fixture().unwrap().index.catalog.commit;
        let lock = include_str!("../../../Cargo.lock");
        let source = lock
            .split("[[package]]")
            .find(|p| p.contains("\nname = \"zeabur-catalog-format\"\n"))
            .and_then(|p| p.lines().find_map(|l| l.strip_prefix("source = ")))
            .unwrap();
        assert!(
            source.ends_with(&format!("#{commit}\"")),
            "{source} is not commit {commit}"
        );
    }

    #[test]
    fn every_catalogue_file_parses_and_has_a_detection_rule() {
        let components = fixture();
        // The capability comes from `provides`, not from a folder.
        let traefik = components.iter().find(|c| c.id == "traefik").unwrap();
        assert_eq!(traefik.capability, "ingress");
        for component in &components {
            let d = &component.detection;
            let rules = d.crds.len()
                + d.api_services.len()
                + d.gateway_controllers.len()
                + d.ingress_controllers.len()
                + d.helm_charts.len()
                + d.addons.len()
                + d.workloads.len();
            assert!(rules > 0, "{} has no detection rule", component.id);
            assert!(
                rules > d.crds.len(),
                "{} is found only by CRDs, which outlive it",
                component.id
            );
        }
    }

    fn k3s_defaults() -> ClusterFacts {
        let mut facts = ClusterFacts::default();
        facts.version = "v1.36.5+k3s1".to_owned();
        facts.nodes = Some(1);
        facts
            .ingress_controllers
            .insert("traefik.io/ingress-controller".to_owned());
        facts
            .k3s_helm_charts
            .insert("kube-system/traefik".to_owned(), "traefik".to_owned());
        facts
            .api_services
            .insert("v1beta1.metrics.k8s.io".to_owned());
        facts.workload_labels.push((
            "Deployment".to_owned(),
            BTreeMap::from([("k8s-app".to_owned(), "metrics-server".to_owned())]),
        ));
        facts
    }

    #[test]
    fn a_fresh_k3s_has_ingress_but_no_certificates() {
        let capabilities = detect(&api::fixture().unwrap(), &fixture(), &k3s_defaults());
        let existing: Vec<&str> = capabilities
            .iter()
            .filter(|c| c.existing)
            .map(|c| c.name.as_str())
            .collect();
        assert!(existing.contains(&"ingress"), "{existing:?}");
        let ingress = capabilities.iter().find(|c| c.name == "ingress").unwrap();
        assert!(
            ingress
                .evidence
                .iter()
                .any(|e| e.contains("k3s add-on traefik"))
        );
        let certificates = capabilities
            .iter()
            .find(|c| c.name == "certificates")
            .unwrap();
        assert!(!certificates.existing);
        assert_eq!(certificates.components[0].id, "cert-manager");
        assert_eq!(
            install_of(&k3s_defaults(), "certificates").as_deref(),
            Some("cert-manager")
        );
        assert_eq!(ingress.install, None);
    }

    fn install_of(facts: &ClusterFacts, capability: &str) -> Option<String> {
        detect(&api::fixture().unwrap(), &fixture(), facts)
            .into_iter()
            .find(|c| c.name == capability)
            .and_then(|c| c.install)
            .map(|c| c.id)
    }

    #[test]
    fn node_updates_are_unsupported_on_kubesolo() {
        let mut facts = ClusterFacts::default();
        facts.version = "v1.35.7+kubesolo-v1.2.3".to_owned();
        facts.nodes = Some(1);
        assert_eq!(distribution(&facts), Some("kubesolo"));
        assert_eq!(install_of(&facts, "node-updates"), None);
        assert_eq!(
            install_of(&facts, "certificates").as_deref(),
            Some("cert-manager")
        );
        facts.version = "v1.36.5+k3s1".to_owned();
        assert!(install_of(&facts, "node-updates").is_some());
    }

    #[test]
    fn a_distribution_the_catalogue_does_not_name_is_not_held_against_a_component() {
        let mut facts = ClusterFacts::default();
        facts.version = "v1.36.2".to_owned();
        facts.nodes = Some(3);
        assert_eq!(distribution(&facts), None);
        for capability in ["certificates", "node-updates"] {
            assert!(install_of(&facts, capability).is_some(), "{capability}");
        }
    }

    fn component(id: &str, distributions: &[&str], kube_version: &str) -> Component {
        Component {
            id: id.to_owned(),
            capability: "certificates".to_owned(),
            display_name: id.to_owned(),
            homepage: String::new(),
            license: String::new(),
            summary: BTreeMap::new(),
            security: BTreeMap::new(),
            distributions: distributions.iter().map(|d| (*d).to_owned()).collect(),
            kube_version: kube_version.to_owned(),
            detection: Detection::default(),
            tested_version: None,
            unsupported: None,
            memory: None,
        }
    }

    #[test]
    fn a_missing_capability_installs_the_first_component_by_id_that_runs_here() {
        let mut facts = ClusterFacts::default();
        facts.version = "v1.36.5+k3s1".to_owned();
        facts.nodes = Some(1);
        let offered = |components: &[Component]| install(components, &facts).map(|c| c.id);
        let b = component("b", &["k3s"], ">=1.34.0-0");
        let a_too_new = component("a-too-new", &["k3s"], ">=1.37.0-0");
        let a_rke2 = component("a-rke2", &["rke2"], ">=1.34.0-0");
        let c = component("c", &["k3s"], ">=1.34.0-0");
        assert_eq!(offered(&[c.clone(), b]).as_deref(), Some("b"));
        assert_eq!(
            offered(&[a_too_new.clone(), a_rke2.clone(), c]).as_deref(),
            Some("c")
        );
        assert_eq!(offered(&[a_too_new, a_rke2]), None);
    }

    #[test]
    fn a_helm_release_counts_by_its_release_name_only() {
        let detection = Detection {
            helm_charts: vec!["cert-manager".to_owned()],
            ..Detection::default()
        };
        let mut facts = ClusterFacts::default();
        facts
            .helm_releases
            .insert("cert-manager/cert-manager".to_owned());
        assert_eq!(
            running(&detection, &facts),
            ["Helm release cert-manager/cert-manager"]
        );
        // A release named otherwise says nothing about its chart, which is never decoded.
        let mut renamed = ClusterFacts::default();
        renamed.helm_releases.insert("security/certs".to_owned());
        assert_eq!(running(&detection, &renamed), Vec::<String>::new());
    }

    #[test]
    fn a_chart_is_recognised_by_its_workload_label_without_reading_secrets() {
        let mut facts = ClusterFacts::default();
        facts.workload_labels.push((
            "Deployment".to_owned(),
            BTreeMap::from([(
                "helm.sh/chart".to_owned(),
                "cert-manager-v1.19.1".to_owned(),
            )]),
        ));
        let detection = Detection {
            helm_charts: vec!["cert-manager".to_owned()],
            ..Detection::default()
        };
        assert_eq!(running(&detection, &facts), ["Helm chart cert-manager"]);
        // A different chart that shares the prefix does not count.
        let mut other = ClusterFacts::default();
        other.workload_labels.push((
            "Deployment".to_owned(),
            BTreeMap::from([(
                "helm.sh/chart".to_owned(),
                "cert-manager-webhook-1.0.0".to_owned(),
            )]),
        ));
        assert_eq!(running(&detection, &other), Vec::<String>::new());
    }
}
