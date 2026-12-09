//! What installing a catalog component writes, and whether what it wrote is ready.
//!
//! An install is a list of [`Step`]s, one per release, in the catalog's install order
//! [installers]: the components the asked one needs and does not find on the cluster, then it.
//! A step holds the objects to server-side apply: the release's namespace with its Pod Security
//! label, then a K3s/RKE2 `HelmChart` for a chart [k3s-helm], or the objects of an inline
//! release or of a manifest release's files. A step waits for the one before it, because a
//! release often uses the CRDs of an earlier one.
//!
//! The engine does no I/O: the caller downloads the files of each [`Download`], checks them with
//! [`verify`] and passes them in as [`Manifests`].
//!
//! A chart release's values are its own, then its profile's, then the `contributes` of every
//! component Zeabur wrote or installs that targets it, merged in id order [releases], then its
//! inputs. Every plan
//! computes them, so upgrading a release keeps what others add to it. Installing a contributor
//! adds a step that writes its target again: the `HelmChart` Zeabur wrote, or, for a chart the
//! distribution packages, a `HelmChartConfig` of the same name [k3s-config]. If the upstream
//! chart major matches the catalog chart major, the config merges the target's values and
//! contributions in that order. Otherwise Zeabur refuses the change. Removing the last
//! contribution writes an empty config to restore the distribution's defaults. Zeabur waits for
//! helm-controller to apply it before removing the contributor's objects, then deletes the config.
//! A contribution to a component that is not installed waits until Zeabur installs it.
//!
//! Readiness follows kstatus [kstatus] through `zeabur_model::readiness`. A `HelmChart` has no
//! `observedGeneration`, and helm-controller replaces its Job whenever the chart changes, so a
//! chart is ready when the Job its status names was created at or after Zeabur's last write of
//! the chart and has completed [helm-controller].
//!
//! [installers]: https://github.com/zeabur-oss/catalog/blob/main/docs/reference/installers.mdx
//! [k3s-helm]: https://docs.k3s.io/add-ons/helm
//! [kstatus]: https://github.com/kubernetes-sigs/cli-utils/blob/v0.37.2/pkg/kstatus/README.md
//! [helm-controller]: https://github.com/k3s-io/helm-controller/blob/v0.16.27/pkg/controllers/chart/chart.go
//! [releases]: https://github.com/zeabur-oss/catalog/blob/main/docs/reference/releases.mdx
//! [k3s-config]: https://docs.k3s.io/add-ons/helm#customizing-packaged-components-with-helmchartconfig

use std::collections::{BTreeMap, BTreeSet};
use std::net::IpAddr;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest as _, Sha256};
use zeabur_catalog_format::common::{Architecture, Encoding, Generate, PodSecurity, Reference};
use zeabur_catalog_format::component::{
    Component, Health, HealthResource, HelmRelease, InlineRelease, Release, Secret as CatalogSecret,
};
use zeabur_catalog_format::input::{self, Scalar};
use zeabur_catalog_format::values::{merge as merge_values, set_path};
use zeabur_kube::helm_controller::helmchartconfigs::{HelmChartConfig, HelmChartConfigSpec};
use zeabur_kube::helm_controller::helmcharts::{HelmChart, HelmChartFailurePolicy, HelmChartSpec};
use zeabur_kube::k8s_openapi::api::batch::v1::Job;
use zeabur_kube::k8s_openapi::api::core::v1::{Namespace, Secret};
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_kube::k8s_openapi::jiff::Timestamp;
use zeabur_kube::k8s_openapi::{ByteString, Resource};
use zeabur_kube::{ClusterFacts, DynamicObject, ServedResource};
use zeabur_model::PodSecurityLevel;
use zeabur_model::kernel::isolation::PLATFORM_LABEL;
use zeabur_model::kernel::names::is_system_namespace;
use zeabur_model::readiness::{self, Explained, GenericStatus, Reason, Status};

use crate::api::{ComponentFile, Snapshot};
use crate::install::merge;
use crate::installed::semver;

#[expect(
    clippy::disallowed_types,
    reason = "a chart value, whose schema the chart owns"
)]
/// A value of a release's settings, whose schema the catalog owns.
pub type ChartValue = Value;

/// The label that marks what Zeabur installed, with [`MANAGED_BY_ZEABUR`].
pub const MANAGED_BY: &str = "app.kubernetes.io/managed-by";
/// Its value.
pub const MANAGED_BY_ZEABUR: &str = "zeabur";
/// The label naming the component an object belongs to.
pub const COMPONENT: &str = "catalog.zeabur.com/component";
/// The label naming the release an object belongs to.
pub const RELEASE: &str = "catalog.zeabur.com/release";
/// The annotation naming the component file's `sourceDigest` an object was written from.
pub const SOURCE_DIGEST: &str = "catalog.zeabur.com/source-digest";
/// The annotation naming the catalog release an object was written from.
pub const CATALOG_VERSION: &str = "catalog.zeabur.com/version";
/// Where `HelmChart`s go: the namespace K3s's and RKE2's helm-controller watch.
pub const CHART_NAMESPACE: &str = "kube-system";
/// The field manager Zeabur writes as.
pub const FIELD_MANAGER: &str = "zeabur";
/// The field manager of the person's layer: the `spec.values` of a release's `HelmChartConfig`.
///
/// It is not [`FIELD_MANAGER`], so a write of Zeabur's own fields, which never names
/// `spec.values`, keeps the person's keys there [ssa].
///
/// [ssa]: https://kubernetes.io/docs/reference/using-api/server-side-apply/#field-management
pub const SETTINGS_FIELD_MANAGER: &str = "zeabur-settings";
/// The annotation on each object of an inline release with inputs: a JSON object of input name to
/// the value the person gave, which a later install reads back.
pub const INPUTS: &str = "catalog.zeabur.com/inputs";
/// What a person sets for one component: the person's layer of each chart release, and the value
/// of each Secret key.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    /// The person's layer of each chart release, by release name: Helm values that
    /// helm-controller merges over the catalog's. A release given here replaces the layer on the
    /// cluster; a release left out keeps it.
    #[serde(default)]
    #[schema(value_type = BTreeMap<String, Object>)]
    pub releases: BTreeMap<String, Map<String, ChartValue>>,
    /// The value of each Secret key, by `namespace/name/key`. An empty text is no value.
    #[serde(default)]
    pub secrets: BTreeMap<String, String>,
}

/// What a person sets, by component.
pub type Values = BTreeMap<String, Settings>;

/// The values an install starts from.
#[derive(Debug, Clone, Copy)]
pub struct Inputs<'a> {
    /// What the person gives.
    pub given: &'a Values,
    /// What is on the cluster: the `HelmChartConfig` of each release Zeabur wrote, and the keys of
    /// the Secrets of each component.
    pub kept: &'a Values,
    /// The cluster's Service addresses, for a value that `generate: {type: clusterIP}`; `None`
    /// leaves such a value empty.
    pub addresses: Option<&'a ServiceAddresses>,
    /// The releases, as `component/release`, whose `HelmChart` still has the annotation of
    /// [`crate::migrate`]. Their kept layer holds the moved values, and a plan writes it.
    pub unmigrated: &'a BTreeSet<String>,
}

/// The cluster's Service CIDRs and the addresses Services hold in them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ServiceAddresses {
    /// The `spec.cidrs` of every `ServiceCIDR`, such as `10.43.0.0/16`.
    pub cidrs: Vec<String>,
    /// The name of every `IPAddress`: the addresses Services hold.
    pub taken: BTreeSet<IpAddr>,
}

impl ServiceAddresses {
    /// The lowest address of the first CIDR's static band that neither a Service nor `picked`
    /// holds. Kubernetes assigns addresses from the band above it first, so the band is for fixed
    /// `ClusterIP`s; it holds `min(max(16, size / 16), 256)` addresses after the first
    /// [cluster-ip-allocation].
    ///
    /// [cluster-ip-allocation]: https://kubernetes.io/docs/concepts/services-networking/cluster-ip-allocation/
    #[must_use]
    pub fn free(&self, picked: &BTreeSet<IpAddr>) -> Option<IpAddr> {
        let (base, host_bits) = self.cidrs.first().and_then(|c| cidr(c))?;
        let size = 1_u128
            .checked_shl(u32::from(host_bits))
            .unwrap_or(u128::MAX);
        let band = (size / 16).clamp(16, 256).min(size.saturating_sub(2));
        (1..=band)
            .filter_map(|offset| plus(base, offset))
            .find(|a| !self.taken.contains(a) && !picked.contains(a))
    }
}

/// The network address and the number of host bits of a CIDR such as `10.43.0.0/16`.
fn cidr(text: &str) -> Option<(IpAddr, u8)> {
    let (address, prefix) = text.split_once('/')?;
    let base: IpAddr = address.parse().ok()?;
    let bits = if base.is_ipv4() { 32 } else { 128 };
    Some((
        base,
        bits - prefix.parse::<u8>().ok().filter(|p| *p <= bits)?,
    ))
}

/// `base` plus `offset`.
fn plus(base: IpAddr, offset: u128) -> Option<IpAddr> {
    Some(match base {
        IpAddr::V4(v4) => IpAddr::V4(
            u32::from(v4)
                .checked_add(u32::try_from(offset).ok()?)?
                .into(),
        ),
        IpAddr::V6(v6) => IpAddr::V6(u128::from(v6).checked_add(offset)?.into()),
    })
}

/// Where the value of a Secret key comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum InputState {
    /// The person gives it.
    Given,
    /// The Secret on the cluster has it.
    Kept,
    /// Zeabur makes it: random bytes.
    Generated,
    /// None, and none is needed: the key is created empty.
    Empty,
    /// None, and the install needs one.
    Missing,
}

/// The name of a Secret key in [`Settings::secrets`]: `namespace/name/key`.
#[must_use]
pub fn secret_key(secret: &CatalogSecret) -> String {
    let at = &secret.secret_ref;
    format!(
        "{}/{}/{}",
        at.namespace.as_deref().unwrap_or_default(),
        at.name,
        at.key
    )
}

/// The person's layer of one chart release, as the plan writes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseSettings {
    /// The component.
    pub component: String,
    /// The release.
    pub release: String,
    /// The release's `settings`, or for an inline release the inputs as properties: the JSON
    /// Schema of the values a person may set.
    pub schema: Map<String, ChartValue>,
    /// An inline release, whose values are its inputs' and patch its objects.
    pub inline: bool,
    /// The catalog's layer: the release's values.
    pub catalog: Map<String, ChartValue>,
    /// The person's layer the plan writes.
    pub layer: Map<String, ChartValue>,
    /// The paths of the values Zeabur made in this plan.
    pub generated: Vec<String>,
    /// Where the values fail `schema`; the install is refused until there is none.
    pub problems: Vec<String>,
    /// The plan writes `layer`: the person gave it, Zeabur made a value in it, or it holds values
    /// that [`crate::migrate`] moved. Otherwise the plan does not write the person's layer.
    pub write: bool,
}

/// One Secret key of a component, with the value the plan writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretValue {
    /// The component.
    pub component: String,
    /// The key, as the catalog declares it.
    pub secret: CatalogSecret,
    /// Where the value comes from.
    pub state: InputState,
    /// The value; `None` when [`InputState::Missing`].
    pub value: Option<String>,
}

/// What a component's install writes from the person's settings.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Resolved {
    /// The person's layer of each chart release.
    pub releases: Vec<ReleaseSettings>,
    /// The Secret keys.
    pub secrets: Vec<SecretValue>,
}

/// A chart the distribution installs in `kube-system`.
#[derive(Debug, Clone)]
pub struct PackagedChart {
    name: String,
    config_owned_elsewhere: bool,
    upstream_version: Option<String>,
}

impl PackagedChart {
    /// Read the upstream version from the packaged version, if known.
    #[must_use]
    pub fn new(name: String, version: Option<&str>) -> Self {
        Self {
            name,
            config_owned_elsewhere: false,
            upstream_version: version
                .map(|v| v.split_once("+up").map_or(v, |(_, up)| up).to_owned()),
        }
    }

    /// The name of the packaged chart and its corresponding config.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Leave the existing `HelmChartConfig` in place because someone else wrote it.
    pub const fn keep_config(&mut self) {
        self.config_owned_elsewhere = true;
    }
}

/// The cluster an install is for.
#[derive(Debug, Clone, Copy)]
pub struct Target<'a> {
    /// `k3s`, `rke2` or `kubesolo`; `None` for any other cluster.
    pub distribution: Option<&'a str>,
    /// The nodes' platform, `linux/amd64`.
    pub platform: &'a str,
    /// The CPU architectures of the nodes, such as `amd64`; empty when the nodes are not known.
    pub architectures: &'a BTreeSet<String>,
    /// kube-apiserver's `gitVersion`, `v1.36.5+k3s1`.
    pub kube_version: &'a str,
    /// The capabilities the cluster has.
    pub capabilities: &'a BTreeSet<String>,
    /// The components the cluster has.
    pub components: &'a BTreeSet<String>,
    /// The components Zeabur wrote, finished or not; [`install`] plans them again so that one
    /// it began is finished.
    pub written: &'a BTreeSet<String>,
    /// The components the distribution packages, with their `HelmChart` in `kube-system`.
    pub packaged: &'a BTreeMap<String, PackagedChart>,
    /// The namespace Zeabur runs in, which [`crate::zeabur::objects`] admit.
    pub zeabur_namespace: &'a str,
}

/// One release to apply.
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    /// The component.
    pub component: String,
    /// The release's name in the component file.
    pub release: String,
    /// The objects to apply, in order.
    pub objects: Vec<Desired>,
    /// CRDs, as `plural.group`: when every one exists and Zeabur did not write it, the step is
    /// left out.
    pub skip_if_present: Vec<String>,
}

/// The text of each file of the manifest releases, by URL.
pub type Manifests = BTreeMap<String, std::sync::Arc<str>>;

/// One file of a manifest release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Download {
    /// Its URL.
    pub url: String,
    /// The hex SHA-256 the catalog lists for it.
    pub sha256: String,
}

/// One object to apply.
#[derive(Debug, Clone, PartialEq)]
#[expect(
    clippy::disallowed_types,
    reason = "chart values and component objects of any kind"
)]
pub struct Desired {
    /// The object; `types` is always set.
    pub object: DynamicObject,
    /// The namespace it goes in when its kind is namespaced and it names none.
    pub namespace: String,
    /// The field manager that writes it: [`FIELD_MANAGER`], or [`SETTINGS_FIELD_MANAGER`] for
    /// the person's layer.
    pub field_manager: &'static str,
}

/// What to know before installing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Warning {
    /// The catalog's e2e has not passed the component on this distribution and platform.
    Untested {
        /// The component.
        component: String,
    },
    /// The component's namespaces run pods with more than the `restricted` Pod Security level.
    Privileged {
        /// The component.
        component: String,
        /// `baseline` or `privileged`.
        level: PodSecurityLevel,
    },
    /// Another tool installed a component that the install adds values to, so Zeabur leaves
    /// it as it is.
    Unchanged {
        /// The component.
        component: String,
        /// Every value Zeabur's components add to it, as YAML, for the person to add.
        values: String,
    },
    /// The component runs on some of the nodes' architectures only.
    SomeNodes {
        /// The component.
        component: String,
        /// The architectures of nodes it does not run on.
        others: Vec<String>,
        /// Every chart release of it selects nodes by `kubernetes.io/arch`. When false, its pods
        /// can go to nodes it does not run on.
        selected: bool,
    },
}

/// An install.
#[derive(Debug, Clone, PartialEq)]
pub struct Install {
    /// The components it installs, in order: the ones needed, then the one asked for.
    pub components: Vec<String>,
    /// The releases, in order.
    pub steps: Vec<Step>,
    /// What to know.
    pub warnings: Vec<Warning>,
    /// The person's layer of each chart release of its components, in order.
    pub settings: Vec<ReleaseSettings>,
    /// The Secret keys of its components, in order.
    pub secrets: Vec<SecretValue>,
}

impl Install {
    /// The refusal of the first required Secret key without a value, else of the first release
    /// whose values fail its `settings`.
    #[must_use]
    pub fn missing(&self) -> Option<Refusal> {
        let secret = self
            .secrets
            .iter()
            .find(|s| s.state == InputState::Missing)
            .map(|s| Refusal::Missing {
                component: s.component.clone(),
                input: secret_key(&s.secret),
            });
        secret.or_else(|| {
            self.settings.iter().find_map(|r| {
                r.problems.first().map(|problem| Refusal::Invalid {
                    component: r.component.clone(),
                    release: r.release.clone(),
                    problem: problem.clone(),
                })
            })
        })
    }
}

/// What a component uses that Zeabur cannot install yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum Unsupported {
    /// It adds values to other components' releases and has no Helm chart: Zeabur knows the
    /// components it installed by their `HelmChart`s, so its values would leave their targets
    /// when they are written again.
    ContributesWithoutChart,
    /// It has a release type, a Pod Security level or a way to generate an input that this
    /// build does not know.
    NewerRelease,
    /// Its file in the catalog release Zeabur read does not decode.
    Unreadable,
}

impl std::fmt::Display for Unsupported {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::ContributesWithoutChart => {
                "adds values to other components but has no Helm chart"
            }
            Self::NewerRelease => "needs something this version does not know",
            Self::Unreadable => "has a catalog file this version cannot read",
        })
    }
}

/// What the component `id` of `snapshot` uses that Zeabur cannot install yet, wherever it is
/// installed; `None` for a component `snapshot` does not list.
#[must_use]
pub fn unsupported_in(snapshot: &Snapshot, id: &str) -> Option<Unsupported> {
    if snapshot.problems.contains_key(id) {
        return Some(Unsupported::Unreadable);
    }
    snapshot.components.get(id).and_then(unsupported)
}

/// The file of the component `id`, or why there is none to install.
fn file_of<'a>(snapshot: &'a Snapshot, id: &str) -> Result<&'a ComponentFile, Refusal> {
    snapshot.components.get(id).ok_or_else(|| {
        if snapshot.problems.contains_key(id) {
            Refusal::Unsupported {
                component: id.to_owned(),
                why: Unsupported::Unreadable,
            }
        } else {
            Refusal::Unknown(id.to_owned())
        }
    })
}

/// What `file` uses that Zeabur cannot install yet, wherever it is installed.
#[must_use]
pub fn unsupported(file: &ComponentFile) -> Option<Unsupported> {
    let d = &file.declaration;
    if !d.contributes.is_empty() && !d.releases.iter().any(|r| r.helm().is_some()) {
        return Some(Unsupported::ContributesWithoutChart);
    }
    (!d.known()).then_some(Unsupported::NewerRelease)
}

/// The Pod Security level of `component`'s namespaces; `None` for a level this build does not know,
/// which [`unsupported`] refuses.
#[must_use]
pub const fn pod_security(component: &Component) -> Option<PodSecurityLevel> {
    match component.security.pod_security {
        PodSecurity::Restricted => Some(PodSecurityLevel::Restricted),
        PodSecurity::Baseline => Some(PodSecurityLevel::Baseline),
        PodSecurity::Privileged => Some(PodSecurityLevel::Privileged),
        PodSecurity::Unknown => None,
    }
}

/// Why a component cannot be installed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    /// The catalog has no such component.
    #[error("Zeabur Catalog has no component {0}")]
    Unknown(String),
    /// Zeabur cannot install it yet.
    #[error("Zeabur cannot install {component} yet: it {why}")]
    Unsupported {
        /// The component.
        component: String,
        /// What it uses.
        why: Unsupported,
    },
    /// Its catalog file does not read.
    #[error("Zeabur Catalog's file of {component} does not read: {message}")]
    Broken {
        /// The component.
        component: String,
        /// Why.
        message: String,
    },
    /// A required Secret key has no value.
    #[error("{component} needs a value for the Secret key {input}.")]
    Missing {
        /// The component.
        component: String,
        /// The key, `namespace/name/key`.
        input: String,
    },
    /// The values of a release fail its `settings`.
    #[error("the {release} release of {component}: {problem}.")]
    Invalid {
        /// The component.
        component: String,
        /// The release.
        release: String,
        /// The first problem, `<path>: <what is wrong>`.
        problem: String,
    },
    /// The catalog does not offer it here.
    #[error("Zeabur Catalog does not offer {component} on {place}")]
    NotHere {
        /// The component.
        component: String,
        /// The distribution, Kubernetes version or architectures.
        place: String,
    },
    /// No component provides a capability it needs.
    #[error("no component of Zeabur Catalog provides {0}")]
    NoProvider(String),
    /// The packaged chart has a different or unknown major version.
    #[error(
        "The cluster packages {component} as chart {packaged}, and Zeabur Catalog writes its \
         values for chart {catalog}."
    )]
    PackagedChartVersion {
        /// The target component.
        component: String,
        /// The packaged chart's upstream version, or `unknown`.
        packaged: String,
        /// The catalog chart version.
        catalog: String,
    },
}

/// The components installing `id` on `target` installs, in order: the ones it needs and the
/// cluster lacks, then `id`.
///
/// # Errors
///
/// The component or one it needs is unknown, not offered here, or uses what Zeabur cannot
/// install yet.
pub fn components(
    snapshot: &Snapshot,
    id: &str,
    target: &Target<'_>,
) -> Result<Vec<String>, Refusal> {
    let mut order = Vec::new();
    install_order(snapshot, id, target, &mut order, &mut BTreeSet::new())?;
    for component in &order {
        let file = file_of(snapshot, component)?;
        check(file, target)?;
    }
    Ok(order)
}

/// How to install `id` on `target` with `inputs` and the files of its manifest releases.
///
/// A required Secret key without a value is [`InputState::Missing`], and values that fail a
/// release's `settings` are its `problems`. [`Install::missing`] refuses both, so a plan can
/// still show the form.
///
/// # Errors
///
/// What [`components`] refuses, a catalog file that does not read, a file of `manifests` is
/// missing, or a packaged chart's major does not match.
pub fn install(
    snapshot: &Snapshot,
    id: &str,
    target: &Target<'_>,
    manifests: &Manifests,
    inputs: Inputs<'_>,
) -> Result<Install, Refusal> {
    let order = components(snapshot, id, target)?;
    let version = &snapshot.index.catalog.version;
    let installed: BTreeSet<String> = target.written.iter().chain(&order).cloned().collect();
    let contributions = Contributions::of(snapshot, &installed);
    // A component installed in this plan is written again like one Zeabur wrote before.
    let after = Target {
        written: &installed,
        ..*target
    };
    let mut earlier: BTreeSet<String> = target
        .written
        .difference(&order.iter().cloned().collect())
        .cloned()
        .collect();
    let mut steps = Vec::new();
    let mut warnings = Vec::new();
    let mut settings = Vec::new();
    let mut secrets = Vec::new();
    let mut picked = fixed_addresses(snapshot, &order, inputs);
    for (i, component) in order.iter().enumerate() {
        let file = file_of(snapshot, component)?;
        if let Some(distribution) = target.distribution
            && !file.tested_on(&snapshot.index).iter().any(|t| {
                t.distribution.as_str() == distribution
                    && t.platforms.iter().any(|p| p == target.platform)
            })
        {
            warnings.push(Warning::Untested {
                component: component.clone(),
            });
        }
        let level = pod_security(&file.declaration).ok_or_else(|| Refusal::Unsupported {
            component: component.clone(),
            why: Unsupported::NewerRelease,
        })?;
        if level != PodSecurityLevel::Restricted {
            warnings.push(Warning::Privileged {
                component: component.clone(),
                level,
            });
        }
        let own = resolve(file, inputs, &mut picked)?;
        warnings.extend(some_nodes(component, file, &own, target.architectures));
        // Only the components before it add values: a contributor's objects are not there yet.
        steps.extend(steps_of(
            file,
            version,
            manifests,
            &own,
            &Contributions::of(snapshot, &earlier),
            target.zeabur_namespace,
        )?);
        earlier.insert(component.clone());
        for c in &file.declaration.contributes {
            let (to, release) = (&c.target.component, &c.target.release);
            let again = |id: &String| {
                snapshot.components.get(id).is_some_and(|f| {
                    f.declaration
                        .contributes
                        .iter()
                        .any(|o| o.target == c.target)
                })
            };
            // A target installed later has the values in its own step, and a later contributor
            // writes it again once for all.
            if order.iter().skip(i + 1).any(|o| o == to || again(o)) {
                continue;
            }
            let values = contributions.to(to, release);
            let rewritten = rewrite(
                snapshot,
                &after,
                to,
                release,
                manifests,
                &contributions,
                inputs,
            )?;
            if rewritten.is_empty()
                && (target.components.contains(to) || target.packaged.contains_key(to))
            {
                warnings.push(Warning::Unchanged {
                    component: to.clone(),
                    values: yaml_values(&values).map_err(broken(&file.id))?,
                });
            }
            steps.extend(rewritten);
        }
        settings.extend(own.releases);
        secrets.extend(own.secrets);
    }
    Ok(Install {
        components: order,
        steps,
        warnings,
        settings,
        secrets,
    })
}

/// The addresses that the generated `clusterIP` values of `order` already have, given or kept,
/// so that no generated address is the same.
fn fixed_addresses(snapshot: &Snapshot, order: &[String], inputs: Inputs<'_>) -> BTreeSet<IpAddr> {
    let mut fixed = BTreeSet::new();
    for file in order.iter().filter_map(|id| snapshot.components.get(id)) {
        for release in file.declaration.releases.iter().filter_map(Release::helm) {
            for generated in &release.generated {
                if generated.generate != Generate::ClusterIp {
                    continue;
                }
                let set = [inputs.given, inputs.kept].map(|values| {
                    values
                        .get(&file.id)
                        .and_then(|s| s.releases.get(&release.name))
                        .and_then(|layer| lookup(layer, &generated.path))
                });
                for value in set.into_iter().flatten() {
                    if let Some(address) = value.as_str().and_then(|t| t.parse().ok()) {
                        fixed.insert(address);
                    }
                }
            }
        }
    }
    fixed
}

/// The value of `layer` at `path`, unless it is absent, null or empty.
#[expect(
    clippy::disallowed_types,
    reason = "chart values and component objects of any kind"
)]
fn held<'a>(layer: &'a Map<String, Value>, path: &str) -> Option<&'a Value> {
    lookup(layer, path).filter(|v| !v.is_null() && v.as_str() != Some(""))
}

/// The person's layer of each chart release of `file` and the value of each Secret key.
///
/// A release's layer is the given one, else the kept one; each `generated` value it does not
/// hold is the kept one, else is made, and goes in. A Secret key is given, else kept, else
/// generated. An address it generates goes into `picked`, so no other value takes it.
fn resolve(
    file: &ComponentFile,
    inputs: Inputs<'_>,
    picked: &mut BTreeSet<IpAddr>,
) -> Result<Resolved, Refusal> {
    let given = inputs.given.get(&file.id);
    let kept = inputs.kept.get(&file.id);
    let mut resolved = Resolved::default();
    for release in file.declaration.releases.iter().filter_map(Release::helm) {
        let given_layer = given.and_then(|s| s.releases.get(&release.name));
        let kept_layer = kept.and_then(|s| s.releases.get(&release.name));
        let mut layer = given_layer.or(kept_layer).cloned().unwrap_or_default();
        let mut made = Vec::new();
        for generated in &release.generated {
            if held(&layer, &generated.path).is_some() {
                continue;
            }
            // A given layer that leaves a generated value out keeps the one made before.
            let value = if let Some(value) = kept_layer.and_then(|k| held(k, &generated.path)) {
                value.clone()
            } else {
                let Some(value) = generate(file, generated.generate, inputs.addresses, picked)?
                else {
                    continue;
                };
                made.push(generated.path.clone());
                Value::String(value)
            };
            set_path(&mut layer, &generated.path, value).map_err(|e| Refusal::Broken {
                component: file.id.clone(),
                message: format!("{}: {e}", generated.path),
            })?;
        }
        let mut values = release.values.clone();
        merge_values(&mut values, layer.clone());
        resolved.releases.push(ReleaseSettings {
            component: file.id.clone(),
            release: release.name.clone(),
            schema: release.settings.clone(),
            inline: false,
            catalog: release.values.clone(),
            problems: crate::settings::problems(&release.settings, &values),
            write: given_layer.is_some()
                || !made.is_empty()
                || inputs
                    .unmigrated
                    .contains(&format!("{}/{}", file.id, release.name)),
            layer,
            generated: made,
        });
    }
    for release in file
        .declaration
        .releases
        .iter()
        .filter_map(inline_with_inputs)
    {
        let given_layer = given.and_then(|s| s.releases.get(&release.name));
        let layer = given_layer
            .or_else(|| kept.and_then(|s| s.releases.get(&release.name)))
            .cloned()
            .unwrap_or_default();
        let schema = inputs_schema(&release.inputs);
        resolved.releases.push(ReleaseSettings {
            component: file.id.clone(),
            release: release.name.clone(),
            problems: input_problems(&release.inputs, &layer),
            schema,
            inline: true,
            catalog: Map::new(),
            write: given_layer.is_some(),
            layer,
            generated: Vec::new(),
        });
    }
    for secret in &file.declaration.secrets {
        let key = secret_key(secret);
        let of = |settings: Option<&Settings>| {
            settings
                .and_then(|s| s.secrets.get(&key))
                .filter(|v| !v.is_empty())
                .cloned()
        };
        let (state, value) = if let Some(value) = of(given) {
            (InputState::Given, Some(value))
        } else if let Some(value) = of(kept) {
            (InputState::Kept, Some(value))
        } else if let Some(value) = match secret.generate {
            Some(how) => generate(file, how, None, picked)?,
            None => None,
        } {
            (InputState::Generated, Some(value))
        } else if secret.required {
            (InputState::Missing, None)
        } else {
            (InputState::Empty, Some(String::new()))
        };
        resolved.secrets.push(SecretValue {
            component: file.id.clone(),
            secret: secret.clone(),
            state,
            value,
        });
    }
    Ok(resolved)
}

/// An inline release that has inputs.
const fn inline_with_inputs(release: &Release) -> Option<&InlineRelease> {
    match release {
        Release::Inline(inline) if !inline.inputs.is_empty() => Some(inline),
        Release::Helm(_) | Release::Inline(_) | Release::Manifest(_) | Release::Unknown => None,
    }
}

/// The JSON Schema of an inline release's values: an object with one property per input.
#[expect(
    clippy::disallowed_types,
    reason = "a JSON Schema the settings form reads"
)]
fn inputs_schema(inputs: &[input::Input]) -> Map<String, Value> {
    let properties: Map<String, Value> = inputs
        .iter()
        .map(|i| {
            let mut property = match serde_json::to_value(&i.schema) {
                Ok(Value::Object(schema)) => schema,
                _ => Map::new(),
            };
            property.extend(
                i.label
                    .clone()
                    .map(|l| ("title".to_owned(), Value::String(l))),
            );
            property.insert(
                "description".to_owned(),
                Value::String(i.description.clone()),
            );
            (i.name.clone(), Value::Object(property))
        })
        .collect();
    let required: Vec<Value> = inputs
        .iter()
        .filter(|i| i.required)
        .map(|i| Value::String(i.name.clone()))
        .collect();
    Map::from_iter([
        ("type".to_owned(), Value::from("object")),
        ("properties".to_owned(), Value::Object(properties)),
        ("required".to_owned(), Value::Array(required)),
        ("additionalProperties".to_owned(), Value::Bool(false)),
    ])
}

/// The first object of each inline release of `file` that has inputs, by release name: the
/// object whose [`INPUTS`] annotation a later install reads back.
#[must_use]
pub fn input_holders(file: &ComponentFile) -> Vec<(String, Desired)> {
    file.declaration
        .releases
        .iter()
        .filter_map(inline_with_inputs)
        .filter_map(|release| {
            let object = objects_of(&release.manifests).ok()?.into_iter().next()?;
            Some((
                release.name.clone(),
                Desired {
                    object,
                    namespace: release.namespace.clone(),
                    field_manager: FIELD_MANAGER,
                },
            ))
        })
        .collect()
}

/// Where `layer` does not fit `inputs`: a name no input has, a required input without a value,
/// or a value its schema refuses. An empty string is no value.
#[expect(
    clippy::disallowed_types,
    reason = "the values a person gives an inline release"
)]
fn input_problems(inputs: &[input::Input], layer: &Map<String, Value>) -> Vec<String> {
    let unknown = layer
        .keys()
        .filter(|name| !inputs.iter().any(|i| &i.name == *name))
        .map(|name| format!("{name}: is not an input"));
    let wrong = inputs.iter().filter_map(|i| {
        let name = &i.name;
        let given = layer
            .get(name)
            .map(|value| serde_json::from_value::<Scalar>(value.clone()))
            .filter(|scalar| !scalar.as_ref().is_ok_and(Scalar::is_empty));
        let Some(scalar) = given else {
            return i.required.then(|| format!("{name}: needs a value"));
        };
        scalar.map_or_else(
            |_| Some(format!("{name}: must be a string, an integer or a boolean")),
            |scalar| i.schema.problem(&scalar).map(|p| format!("{name}: {p}")),
        )
    });
    unknown.chain(wrong).collect()
}

/// The objects of an inline release, patched by the values `resolved` holds for it and annotated
/// with them. Without its values in `resolved`, as for a removal, or with values that have
/// problems, which [`Install::missing`] refuses, the objects as the file writes them.
#[expect(clippy::disallowed_types, reason = "component objects of any kind")]
fn inline_objects(
    file: &ComponentFile,
    release: &InlineRelease,
    resolved: &Resolved,
) -> Result<Vec<DynamicObject>, String> {
    let objects = objects_of(&release.manifests)?;
    let Some(settings) = resolved
        .releases
        .iter()
        .find(|r| r.component == file.id && r.release == release.name)
        .filter(|r| r.problems.is_empty())
    else {
        return Ok(objects);
    };
    let layer = settings.layer.clone();
    let values: BTreeMap<String, Scalar> =
        serde_json::from_value(Value::Object(layer.clone())).map_err(|e| e.to_string())?;
    let mut documents = objects
        .iter()
        .map(serde_json::to_value)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    input::apply(&mut documents, &release.inputs, &values).map_err(|e| e.to_string())?;
    let annotation = Value::Object(layer).to_string();
    documents
        .into_iter()
        .map(|document| {
            let mut object: DynamicObject =
                serde_json::from_value(document).map_err(|e| e.to_string())?;
            object
                .metadata
                .annotations
                .get_or_insert_default()
                .insert(INPUTS.to_owned(), annotation.clone());
            Ok(object)
        })
        .collect()
}

/// The value Zeabur makes, if it makes one: random bytes, or a free Service address that goes
/// into `picked`.
fn generate(
    file: &ComponentFile,
    how: Generate,
    addresses: Option<&ServiceAddresses>,
    picked: &mut BTreeSet<IpAddr>,
) -> Result<Option<String>, Refusal> {
    match how {
        Generate::Random { bytes, encoding } => {
            random(bytes, encoding)
                .map(Some)
                .map_err(|message| Refusal::Broken {
                    component: file.id.clone(),
                    message,
                })
        }
        Generate::ClusterIp => {
            let free = addresses.and_then(|a| a.free(picked));
            picked.extend(free);
            Ok(free.map(|a| a.to_string()))
        }
        Generate::Unknown => Ok(None),
    }
}

/// The value at a dotted `path` of `values`, where a number indexes a list.
#[must_use]
#[expect(
    clippy::disallowed_types,
    reason = "chart values and component objects of any kind"
)]
pub fn lookup<'a>(values: &'a Map<String, Value>, path: &str) -> Option<&'a Value> {
    let mut keys = path.split('.');
    let mut node = values.get(keys.next()?)?;
    for key in keys {
        node = match node {
            Value::Object(map) => map.get(key)?,
            Value::Array(list) => list.get(key.parse::<usize>().ok()?)?,
            Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => return None,
        };
    }
    Some(node)
}

/// `bytes` random bytes in `encoding`.
pub(crate) fn random(bytes: u8, encoding: Encoding) -> Result<String, String> {
    let mut buffer = vec![0; usize::from(bytes)];
    aws_lc_rs::rand::fill(&mut buffer).map_err(|_unspecified| "no random bytes".to_owned())?;
    Ok(match encoding {
        Encoding::Hex => hex::encode(buffer),
        Encoding::Base64url => {
            use base64::Engine as _;
            base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(buffer)
        }
    })
}

/// Appends what installing `id` installs: what it needs and the cluster lacks, then `id`.
fn install_order(
    snapshot: &Snapshot,
    id: &str,
    target: &Target<'_>,
    order: &mut Vec<String>,
    visiting: &mut BTreeSet<String>,
) -> Result<(), Refusal> {
    if order.iter().any(|c| c == id) || !visiting.insert(id.to_owned()) {
        return Ok(());
    }
    let file = file_of(snapshot, id)?;
    for reference in &file.declaration.requires {
        let needed = match reference {
            Reference::Component(component)
                if target.components.contains(component) && !target.written.contains(component) =>
            {
                continue;
            }
            Reference::Component(component) => component.clone(),
            Reference::Capability(capability) => {
                match written_provider(snapshot, target, capability) {
                    Some(id) => id,
                    None if target.capabilities.contains(capability) => continue,
                    None => snapshot
                        .provider(capability)
                        .map(|c| c.id.clone())
                        .ok_or_else(|| Refusal::NoProvider(capability.clone()))?,
                }
            }
        };
        install_order(snapshot, &needed, target, order, visiting)?;
    }
    order.push(id.to_owned());
    Ok(())
}

/// The component Zeabur wrote that provides `capability`.
fn written_provider(snapshot: &Snapshot, target: &Target<'_>, capability: &str) -> Option<String> {
    target
        .written
        .iter()
        .find(|id| {
            snapshot
                .components
                .get(*id)
                .is_some_and(|f| f.declaration.capability() == Some(capability))
        })
        .cloned()
}

/// Whether nodes of `architectures` can run something that lists `listed`: an empty list runs
/// on each architecture, and nodes that are not known pass.
#[must_use]
pub fn runs_on(listed: &[Architecture], architectures: &BTreeSet<String>) -> bool {
    listed.is_empty()
        || architectures.is_empty()
        || listed
            .iter()
            .filter(|a| **a != Architecture::Unknown)
            .any(|a| architectures.contains(a.as_str()))
}

/// The architectures of `nodes` that are not in `listed`, sorted; empty when `listed` is empty
/// (each architecture) or the nodes are not known.
#[must_use]
pub fn other_architectures<'a>(
    listed: impl IntoIterator<Item = &'a str>,
    nodes: &BTreeSet<String>,
) -> Vec<String> {
    let listed: BTreeSet<&str> = listed.into_iter().filter(|a| *a != "unknown").collect();
    if listed.is_empty() {
        return Vec::new();
    }
    nodes
        .iter()
        .filter(|a| !listed.contains(a.as_str()))
        .cloned()
        .collect()
}

/// The warning for `component` when it runs on some of `nodes` only.
fn some_nodes(
    component: &str,
    file: &ComponentFile,
    own: &Resolved,
    nodes: &BTreeSet<String>,
) -> Option<Warning> {
    let listed = file
        .declaration
        .architectures
        .iter()
        .copied()
        .map(Architecture::as_str);
    let others = other_architectures(listed, nodes);
    (!others.is_empty()).then(|| Warning::SomeNodes {
        component: component.to_owned(),
        others,
        selected: own.releases.iter().any(|r| helm(file, r))
            && own.releases.iter().filter(|r| helm(file, r)).all(|r| {
                selects_architecture(&Value::Object(r.catalog.clone()))
                    || selects_architecture(&Value::Object(r.layer.clone()))
            }),
    })
}

/// Whether `settings` are those of a chart release of `file`.
fn helm(file: &ComponentFile, settings: &ReleaseSettings) -> bool {
    file.declaration
        .release(&settings.release)
        .and_then(Release::helm)
        .is_some()
}

/// Whether every pod spec in `value` selects nodes by `kubernetes.io/arch`.
///
/// `value` is Helm values or an object with pod specs. A pod spec selects in a `nodeSelector` or
/// a node affinity. Values without a pod spec select when a `nodeSelector` anywhere in them names
/// the label.
#[must_use]
#[expect(
    clippy::disallowed_types,
    reason = "chart values and component objects of any kind"
)]
pub fn selects_architecture(value: &Value) -> bool {
    #[expect(
        clippy::disallowed_types,
        reason = "chart values and component objects of any kind"
    )]
    fn names_label(value: Option<&Value>) -> bool {
        value.is_some_and(|v| v.to_string().contains("\"kubernetes.io/arch\""))
    }
    #[expect(
        clippy::disallowed_types,
        reason = "chart values and component objects of any kind"
    )]
    fn pod_specs<'a>(value: &'a Value, found: &mut Vec<&'a Map<String, Value>>) {
        match value {
            Value::Object(map) if map.contains_key("containers") => found.push(map),
            Value::Object(map) => map.values().for_each(|v| pod_specs(v, found)),
            Value::Array(items) => items.iter().for_each(|v| pod_specs(v, found)),
            Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
        }
    }
    #[expect(
        clippy::disallowed_types,
        reason = "chart values and component objects of any kind"
    )]
    fn selectors(value: &Value) -> bool {
        match value {
            Value::Object(map) => map
                .iter()
                .any(|(key, v)| (key == "nodeSelector" && names_label(Some(v))) || selectors(v)),
            Value::Array(items) => items.iter().any(selectors),
            Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => false,
        }
    }
    let mut specs = Vec::new();
    pod_specs(value, &mut specs);
    if specs.is_empty() {
        return selectors(value);
    }
    specs
        .iter()
        .all(|spec| names_label(spec.get("nodeSelector")) || names_label(spec.get("affinity")))
}

/// Refuses what the catalog does not offer here and what Zeabur cannot install yet.
fn check(file: &ComponentFile, target: &Target<'_>) -> Result<(), Refusal> {
    let d = &file.declaration;
    if let Some(distribution) = target.distribution
        && !d.distributions.iter().any(|x| x.as_str() == distribution)
    {
        return Err(Refusal::NotHere {
            component: file.id.clone(),
            place: distribution.to_owned(),
        });
    }
    if !runs_on(&d.architectures, target.architectures) {
        return Err(Refusal::NotHere {
            component: file.id.clone(),
            place: format!(
                "nodes of {}: it runs on {} nodes only",
                target
                    .architectures
                    .iter()
                    .map(String::as_str)
                    .collect::<Vec<_>>()
                    .join(", "),
                d.architectures
                    .iter()
                    .map(|a| a.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        });
    }
    if !crate::kube_version::admits(&d.kube_version, target.kube_version).unwrap_or(false) {
        return Err(Refusal::NotHere {
            component: file.id.clone(),
            place: format!("Kubernetes {}", target.kube_version),
        });
    }
    unsupported(file).map_or(Ok(()), |why| {
        Err(Refusal::Unsupported {
            component: file.id.clone(),
            why,
        })
    })
}

/// What components add to other components' releases. Each is a map of Helm values, untyped: a
/// chart's own shape, an edge.
#[derive(Debug, Clone, Default)]
#[expect(
    clippy::disallowed_types,
    reason = "chart values and component objects of any kind"
)]
pub struct Contributions(BTreeMap<(String, String), Value>);

impl Contributions {
    /// What `contributors` add, each release's merged in id order, so the later id wins a key
    /// both set.
    #[must_use]
    pub fn of(snapshot: &Snapshot, contributors: &BTreeSet<String>) -> Self {
        let mut added = BTreeMap::new();
        for id in contributors {
            let Some(file) = snapshot.components.get(id) else {
                continue;
            };
            for c in &file.declaration.contributes {
                let values = Value::Object(c.values.clone());
                let key = (c.target.component.clone(), c.target.release.clone());
                merge(
                    added
                        .entry(key)
                        .or_insert_with(|| Value::Object(Map::new())),
                    values,
                );
            }
        }
        Self(added)
    }

    /// What is added to `component`'s `release`; an empty map when nothing is.
    #[must_use]
    #[expect(
        clippy::disallowed_types,
        reason = "chart values and component objects of any kind"
    )]
    pub fn to(&self, component: &str, release: &str) -> Value {
        self.0
            .get(&(component.to_owned(), release.to_owned()))
            .cloned()
            .unwrap_or_else(|| Value::Object(Map::new()))
    }
}

/// The steps that write again what removing `id` takes its values out of.
///
/// Rewrite each managed chart or packaged chart config. Write a packaged chart's prerequisites
/// before a config that still has values.
///
/// # Errors
///
/// A release or contribution does not read, a manifest file is missing, or a packaged chart's
/// major does not match.
pub fn without(
    snapshot: &Snapshot,
    id: &str,
    target: &Target<'_>,
    manifests: &Manifests,
    inputs: Inputs<'_>,
) -> Result<Vec<Step>, Refusal> {
    let Some(file) = snapshot.components.get(id) else {
        return Ok(Vec::new());
    };
    let rest = target
        .written
        .iter()
        .filter(|c| *c != id)
        .cloned()
        .collect();
    let contributions = Contributions::of(snapshot, &rest);
    let mut steps: Vec<Step> = Vec::new();
    for c in &file.declaration.contributes {
        let (to, release) = (&c.target.component, &c.target.release);
        if steps
            .iter()
            .any(|s| &s.component == to && &s.release == release)
        {
            continue;
        }
        steps.extend(rewrite(
            snapshot,
            target,
            to,
            release,
            manifests,
            &contributions,
            inputs,
        )?);
    }
    Ok(steps)
}

/// Rewrite a managed chart, or write a packaged chart's config after its prerequisites. Neither
/// write names `spec.values`, the person's layer. A release in `inputs.unmigrated` also gets its
/// kept layer, before the `HelmChart` loses the annotation of [`crate::migrate`].
fn rewrite(
    snapshot: &Snapshot,
    target: &Target<'_>,
    component: &str,
    release: &str,
    manifests: &Manifests,
    contributions: &Contributions,
    inputs: Inputs<'_>,
) -> Result<Vec<Step>, Refusal> {
    let version = &snapshot.index.catalog.version;
    let Some(file) = snapshot.components.get(component) else {
        return Ok(Vec::new());
    };
    if target.written.contains(component) {
        return rewrite_chart(file, version, release, contributions, inputs);
    }
    let Some(chart) = target.packaged.get(component) else {
        return Ok(Vec::new());
    };
    if chart.config_owned_elsewhere {
        return Ok(Vec::new());
    }
    let added = contributions.to(component, release);
    let values_content = if added.as_object().is_some_and(Map::is_empty) {
        String::new()
    } else {
        let r = file
            .declaration
            .release(release)
            .and_then(Release::helm)
            .ok_or_else(|| broken(component)(format!("{release} is not a Helm release")))?;
        let upstream = chart.upstream_version.as_deref();
        let packaged_major = upstream.and_then(semver).map(|(major, ..)| major);
        let catalog_major = semver(&r.version).map(|(major, ..)| major);
        if packaged_major.is_none() || packaged_major != catalog_major {
            return Err(Refusal::PackagedChartVersion {
                component: component.to_owned(),
                packaged: upstream
                    .filter(|v| !v.is_empty())
                    .unwrap_or("unknown")
                    .to_owned(),
                catalog: r.version.clone(),
            });
        }
        let mut values = Value::Object(r.values.clone());
        merge(&mut values, added);
        values_content(&values)
            .map_err(broken(component))?
            .unwrap_or_default()
    };
    let mut steps = if values_content.is_empty() {
        Vec::new()
    } else {
        let prerequisites = file
            .declaration
            .releases
            .iter()
            .take_while(|r| r.name() != Some(release))
            .filter(|r| matches!(r, Release::Manifest(_) | Release::Inline(_)));
        release_steps(
            file,
            version,
            prerequisites,
            manifests,
            &Resolved::default(),
            |_| Ok(Vec::new()),
        )?
    };
    let mut config = HelmChartConfig {
        metadata: ObjectMeta {
            name: Some(chart.name.clone()),
            namespace: Some(CHART_NAMESPACE.to_owned()),
            ..ObjectMeta::default()
        },
        spec: HelmChartConfigSpec {
            values_content: Some(values_content),
            ..HelmChartConfigSpec::default()
        },
    };
    label_release(&mut config.metadata, component, release);
    config
        .metadata
        .annotations
        .get_or_insert_default()
        .insert(CATALOG_VERSION.to_owned(), version.clone());
    steps.push(Step {
        component: component.to_owned(),
        release: release.to_owned(),
        objects: vec![Desired {
            object: dynamic(&config).map_err(broken(component))?,
            namespace: CHART_NAMESPACE.to_owned(),
            field_manager: FIELD_MANAGER,
        }],
        skip_if_present: Vec::new(),
    });
    Ok(steps)
}

/// The step that writes again the `HelmChart` of `release`, which Zeabur wrote.
fn rewrite_chart(
    file: &ComponentFile,
    version: &str,
    release: &str,
    contributions: &Contributions,
    inputs: Inputs<'_>,
) -> Result<Vec<Step>, Refusal> {
    let Some(r) = file.declaration.release(release).and_then(Release::helm) else {
        return Ok(Vec::new());
    };
    let mut objects = Vec::new();
    if inputs
        .unmigrated
        .contains(&format!("{}/{release}", file.id))
    {
        let layer = inputs
            .kept
            .get(&file.id)
            .and_then(|s| s.releases.get(release))
            .cloned()
            .unwrap_or_default();
        let mut config = config_of(r, &layer).map_err(broken(&file.id))?;
        mark(&mut config.metadata, file, &r.name, version);
        objects.push(Desired {
            object: config,
            namespace: r.namespace.clone(),
            field_manager: SETTINGS_FIELD_MANAGER,
        });
    }
    let mut object = chart_of(file, r, contributions).map_err(broken(&file.id))?;
    mark(&mut object.metadata, file, &r.name, version);
    objects.push(Desired {
        object,
        namespace: r.namespace.clone(),
        field_manager: FIELD_MANAGER,
    });
    Ok(vec![Step {
        component: file.id.clone(),
        release: release.to_owned(),
        objects,
        skip_if_present: Vec::new(),
    }])
}

fn broken(component: &str) -> impl Fn(String) -> Refusal + Copy {
    move |message| Refusal::Broken {
        component: component.to_owned(),
        message,
    }
}

/// The files the manifest releases of `file` install.
///
/// # Errors
///
/// The catalog lists no `sha256` digest for a URL.
pub fn downloads(file: &ComponentFile) -> Result<Vec<Download>, Refusal> {
    let mut downloads = Vec::new();
    for release in &file.declaration.releases {
        let Release::Manifest(release) = release else {
            continue;
        };
        for (index, url) in release.resolved_urls().into_iter().enumerate() {
            let Some(sha256) = release
                .url_digests
                .get(index)
                .and_then(|d| d.strip_prefix("sha256:"))
            else {
                return Err(Refusal::Broken {
                    component: file.id.clone(),
                    message: format!("it lists no sha256 digest for {url}"),
                });
            };
            downloads.push(Download {
                url,
                sha256: sha256.to_ascii_lowercase(),
            });
        }
    }
    Ok(downloads)
}

/// The text of a downloaded file when its SHA-256 is the catalog's.
///
/// # Errors
///
/// The digest differs, or the file is not UTF-8.
pub fn verify(download: &Download, bytes: Vec<u8>) -> Result<String, String> {
    let got = hex::encode(Sha256::digest(&bytes));
    if got != download.sha256 {
        return Err(format!(
            "{} has sha256 {got}, and Zeabur Catalog lists {}",
            download.url, download.sha256
        ));
    }
    String::from_utf8(bytes).map_err(|_e| format!("{} is not UTF-8 text", download.url))
}

/// The steps of one component alone, with the files of its manifest releases and the person's
/// settings in `inputs`.
///
/// A chart release writes the person's layer as a `HelmChartConfig` with the name of its
/// `HelmChart`, before the chart, so the first install has it. A removal deletes the objects of
/// [`removal_steps_of`] in reverse; the Secrets stay.
///
/// The last step holds the objects Zeabur adds to the component ([`crate::zeabur`]) for a Zeabur
/// in `zeabur_namespace`.
///
/// Each Secret goes in the step of the first release in its namespace, or the first step, after
/// the namespace and before the release, so a chart finds it.
///
/// # Errors
///
/// A release does not read, or a file of `manifests` is missing.
pub fn steps_of(
    file: &ComponentFile,
    catalog_version: &str,
    manifests: &Manifests,
    inputs: &Resolved,
    contributions: &Contributions,
    zeabur_namespace: &str,
) -> Result<Vec<Step>, Refusal> {
    let mut steps = release_steps(
        file,
        catalog_version,
        file.declaration.releases.iter(),
        manifests,
        inputs,
        |chart| {
            let mut objects = Vec::new();
            if let Some(own) = inputs
                .releases
                .iter()
                .find(|r| r.release == chart.name && r.write)
            {
                objects.push((config_of(chart, &own.layer)?, SETTINGS_FIELD_MANAGER));
            }
            objects.push((chart_of(file, chart, contributions)?, FIELD_MANAGER));
            Ok(objects)
        },
    )?;
    steps.extend(zeabur_step(file, zeabur_namespace).map_err(broken(&file.id))?);
    Ok(steps)
}

/// The steps of `file` that a removal deletes.
///
/// They are those of [`steps_of`] with no settings and no contributions, and the
/// `HelmChartConfig` of each chart release's layer, which a later install would otherwise read
/// back. A config that is not on the cluster is not deleted.
///
/// # Errors
///
/// A release does not read, or a file of `manifests` is missing.
pub fn removal_steps_of(
    file: &ComponentFile,
    catalog_version: &str,
    manifests: &Manifests,
    zeabur_namespace: &str,
) -> Result<Vec<Step>, Refusal> {
    let mut steps = release_steps(
        file,
        catalog_version,
        file.declaration.releases.iter(),
        manifests,
        &Resolved::default(),
        |chart| {
            Ok(vec![
                (config_of(chart, &Map::new())?, SETTINGS_FIELD_MANAGER),
                (
                    chart_of(file, chart, &Contributions::default())?,
                    FIELD_MANAGER,
                ),
            ])
        },
    )?;
    steps.extend(zeabur_step(file, zeabur_namespace).map_err(broken(&file.id))?);
    Ok(steps)
}

/// The steps of the given releases, in declaration order. `chart_objects` gives the objects of a
/// Helm release, each with its field manager.
#[expect(
    clippy::disallowed_types,
    reason = "chart values and component objects of any kind"
)]
fn release_steps<'a>(
    file: &ComponentFile,
    catalog_version: &str,
    releases: impl Iterator<Item = &'a Release> + Clone,
    manifests: &Manifests,
    inputs: &Resolved,
    chart_objects: impl Fn(&HelmRelease) -> Result<Vec<(DynamicObject, &'static str)>, String>,
) -> Result<Vec<Step>, Refusal> {
    let broken = broken(&file.id);
    let level = pod_security(&file.declaration)
        .ok_or_else(|| broken("its Pod Security level is unknown".to_owned()))?;
    let release_namespaces: Vec<&str> = releases.clone().filter_map(Release::namespace).collect();
    let mut secrets = secrets(&inputs.secrets);
    let mut namespaces = BTreeSet::new();
    let mut steps = Vec::new();
    for (index, release) in releases.enumerate() {
        let (Some(name), Some(release_namespace)) = (release.name(), release.namespace()) else {
            return Err(broken(
                "it has a release of a type this version does not know".to_owned(),
            ));
        };
        let mut objects = Vec::new();
        if namespaces.insert(release_namespace.to_owned())
            && let Some(namespace) = namespace(release_namespace, level)
        {
            objects.push(Desired {
                object: dynamic(&namespace).map_err(broken)?,
                namespace: String::new(),
                field_manager: FIELD_MANAGER,
            });
        }
        let here: Vec<Secret> = if index == 0 {
            let homeless = |s: &Secret| {
                !release_namespaces
                    .iter()
                    .any(|r| Some(*r) == s.metadata.namespace.as_deref())
            };
            let (here, rest) = secrets.into_iter().partition(|s| {
                s.metadata.namespace.as_deref() == Some(release_namespace) || homeless(s)
            });
            secrets = rest;
            here
        } else {
            let (here, rest) = secrets
                .into_iter()
                .partition(|s| s.metadata.namespace.as_deref() == Some(release_namespace));
            secrets = rest;
            here
        };
        let mut made = here
            .iter()
            .map(|s| dynamic(s).map(|o| (o, FIELD_MANAGER)))
            .collect::<Result<Vec<_>, _>>()
            .map_err(broken)?;
        match release {
            Release::Helm(chart) => made.extend(chart_objects(chart).map_err(broken)?),
            Release::Inline(inline) => made.extend(
                inline_objects(file, inline, inputs)
                    .map_err(broken)?
                    .into_iter()
                    .map(|o| (o, FIELD_MANAGER)),
            ),
            Release::Manifest(manifest) => made.extend(
                manifest_objects(&release_namespaces, &manifest.resolved_urls(), manifests)
                    .map_err(broken)?
                    .into_iter()
                    .map(|o| (o, FIELD_MANAGER)),
            ),
            Release::Unknown => {}
        }
        objects.extend(made.into_iter().map(|(mut object, field_manager)| {
            mark(&mut object.metadata, file, name, catalog_version);
            Desired {
                object,
                namespace: release_namespace.to_owned(),
                field_manager,
            }
        }));
        steps.push(Step {
            component: file.id.clone(),
            release: name.to_owned(),
            objects,
            skip_if_present: release.skip_if_present().to_vec(),
        });
    }
    Ok(steps)
}

/// The step with the objects Zeabur adds to `file`'s component, if it adds any.
fn zeabur_step(file: &ComponentFile, zeabur_namespace: &str) -> Result<Option<Step>, String> {
    let objects = crate::zeabur::objects(&file.id, zeabur_namespace)?;
    Ok((!objects.is_empty()).then(|| Step {
        component: file.id.clone(),
        release: crate::zeabur::RELEASE.to_owned(),
        objects: objects
            .into_iter()
            .map(|object| Desired {
                namespace: object.metadata.namespace.clone().unwrap_or_default(),
                object,
                field_manager: FIELD_MANAGER,
            })
            .collect(),
        skip_if_present: Vec::new(),
    }))
}

/// The objects of a manifest release's files at `urls`, without the component's namespaces
/// (`namespaces`): each is written once, with its Pod Security level.
#[expect(
    clippy::disallowed_types,
    reason = "chart values and component objects of any kind"
)]
fn manifest_objects(
    namespaces: &[&str],
    urls: &[String],
    manifests: &Manifests,
) -> Result<Vec<DynamicObject>, String> {
    let mut objects = Vec::new();
    for url in urls {
        let text = manifests
            .get(url)
            .ok_or_else(|| format!("{url} was not downloaded"))?;
        objects.extend(objects_of(text)?);
    }
    objects.retain(|o| {
        o.types.as_ref().is_none_or(|t| t.kind != Namespace::KIND)
            || !namespaces
                .iter()
                .any(|n| o.metadata.name.as_deref() == Some(*n))
    });
    Ok(objects)
}

/// The Secrets of the keys that have a value: the keys that share a Secret are its keys.
fn secrets(keys: &[SecretValue]) -> Vec<Secret> {
    let mut secrets: Vec<Secret> = Vec::new();
    for r in keys {
        let (at, Some(value)) = (&r.secret.secret_ref, &r.value) else {
            continue;
        };
        let namespace = at.namespace.clone().unwrap_or_default();
        let index = secrets
            .iter()
            .position(|s| {
                s.metadata.name.as_ref() == Some(&at.name)
                    && s.metadata.namespace.as_ref() == Some(&namespace)
            })
            .unwrap_or_else(|| {
                secrets.push(Secret {
                    metadata: ObjectMeta {
                        name: Some(at.name.clone()),
                        namespace: Some(namespace.clone()),
                        ..ObjectMeta::default()
                    },
                    ..Secret::default()
                });
                secrets.len() - 1
            });
        if let Some(secret) = secrets.get_mut(index) {
            secret
                .data
                .get_or_insert_default()
                .insert(at.key.clone(), ByteString(value.clone().into_bytes()));
        }
    }
    secrets
}

/// The Secrets of a component's `secrets`, as `namespace/name`; a removal leaves them, since a
/// new install reads their keys back.
#[must_use]
pub fn input_secrets(file: &ComponentFile) -> Vec<String> {
    let mut names: Vec<String> = file
        .declaration
        .secrets
        .iter()
        .map(|s| {
            let at = &s.secret_ref;
            format!(
                "{}/{}",
                at.namespace.as_deref().unwrap_or_default(),
                at.name
            )
        })
        .collect();
    names.dedup();
    names
}

/// Whether `found` already holds what `desired` writes.
///
/// The kinds whose content a setting or a catalog release changes are compared: the `spec` of a
/// `HelmChart` or `HelmChartConfig`, and a Secret's `data`. A `HelmChart` that still has the
/// annotation of [`crate::migrate`] is written again. Other
/// kinds hold it once they exist with the [`SOURCE_DIGEST`] `desired` has, so an object from
/// another catalog file or another Zeabur version is written again. A step with an object that
/// does not hold it is written again.
#[must_use]
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "chart values and component objects of any kind"
)]
pub fn holds(desired: &DynamicObject, found: &DynamicObject) -> bool {
    let field = match desired.types.as_ref().map(|t| t.kind.as_str()) {
        Some(HelmChart::KIND) if old_inputs(found).is_some() => return false,
        // The person's layer: a key that the layer leaves out is removed.
        Some(HelmChartConfig::KIND)
            if desired
                .data
                .get("spec")
                .and_then(|s| s.get("values"))
                .is_some() =>
        {
            return layer_holds(desired, found);
        }
        Some(HelmChart::KIND | HelmChartConfig::KIND) => "spec",
        Some(Secret::KIND) => "data",
        _ => return source_digest(desired).is_none_or(|d| source_digest(found) == Some(d)),
    };
    let empty = Value::Null;
    covers(
        found.data.get(field).unwrap_or(&empty),
        desired.data.get(field).unwrap_or(&empty),
    )
}

/// Whether the cluster's `spec.values` holds the person's layer: every key of the layer, with its
/// value, and no other key that [`SETTINGS_FIELD_MANAGER`] owns. A key that another field manager
/// set (`kubectl`) stays after an apply that leaves it out [ssa], so it does not count. An object
/// without field managers holds only the same values.
///
/// [ssa]: https://kubernetes.io/docs/reference/using-api/server-side-apply/#field-management
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "chart values and component objects of any kind"
)]
fn layer_holds(desired: &DynamicObject, found: &DynamicObject) -> bool {
    let values = |o: &DynamicObject| {
        o.data
            .get("spec")
            .and_then(|s| s.get("values"))
            .cloned()
            .unwrap_or_else(|| Value::Object(Map::new()))
    };
    let (desired_values, found_values) = (values(desired), values(found));
    let Some(entries) = found.metadata.managed_fields.as_ref() else {
        return found_values == desired_values;
    };
    if !covers(&found_values, &desired_values) {
        return false;
    }
    let mut owned = Vec::new();
    for entry in entries
        .iter()
        .filter(|e| e.manager.as_deref() == Some(SETTINGS_FIELD_MANAGER))
    {
        if let Some(fields) = entry
            .fields_v1
            .as_ref()
            .and_then(|f| f.0.get("f:spec"))
            .and_then(|s| s.get("f:values"))
        {
            owned_paths(fields, &mut Vec::new(), &mut owned);
        }
    }
    owned.iter().all(|path| {
        path.iter()
            .try_fold(&desired_values, |v, key| v.get(key.as_str()))
            .is_some()
    })
}

/// The paths of the leaves of a `fieldsV1` set: the keys under which it lists no field.
#[expect(
    clippy::disallowed_types,
    reason = "chart values and component objects of any kind"
)]
fn owned_paths(fields: &Value, path: &mut Vec<String>, out: &mut Vec<Vec<String>>) {
    let children: Vec<(&str, &Value)> = fields
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(k, v)| k.strip_prefix("f:").map(|k| (k, v)))
        .collect();
    if children.is_empty() {
        if !path.is_empty() {
            out.push(path.clone());
        }
        return;
    }
    for (key, child) in children {
        path.push(key.to_owned());
        owned_paths(child, path, out);
        path.pop();
    }
}

#[expect(
    clippy::disallowed_types,
    reason = "chart values and component objects of any kind"
)]
fn old_inputs(chart: &DynamicObject) -> Option<&String> {
    chart
        .metadata
        .annotations
        .as_ref()?
        .get(crate::migrate::INPUTS)
}

#[expect(
    clippy::disallowed_types,
    reason = "chart values and component objects of any kind"
)]
fn source_digest(object: &DynamicObject) -> Option<&String> {
    object.metadata.annotations.as_ref()?.get(SOURCE_DIGEST)
}

/// Whether every field of `desired` is in `found` with the same value. The `spec` or `data` of
/// any kind a step writes, compared by shape, an untyped edge.
#[expect(
    clippy::disallowed_types,
    reason = "chart values and component objects of any kind"
)]
fn covers(found: &Value, desired: &Value) -> bool {
    match (found, desired) {
        (Value::Object(found), Value::Object(desired)) => desired
            .iter()
            .all(|(k, v)| found.get(k).is_some_and(|f| covers(f, v))),
        (_, Value::Null) => true,
        _ => found == desired,
    }
}

/// The `HelmChart` of a Helm release: the catalog's layer, its values with the contributions.
#[expect(
    clippy::disallowed_types,
    reason = "chart values and component objects of any kind"
)]
fn chart_of(
    file: &ComponentFile,
    release: &HelmRelease,
    contributions: &Contributions,
) -> Result<DynamicObject, String> {
    let mut values = Value::Object(release.values.clone());
    merge(&mut values, contributions.to(&file.id, &release.name));
    dynamic(&helm_chart(release, &values)?)
}

/// The person's layer of a Helm release: the `spec.values` of a `HelmChartConfig` with the name
/// of its `HelmChart`, which helm-controller applies over the chart's values [k3s-config]. Only
/// [`SETTINGS_FIELD_MANAGER`] writes it.
///
/// [k3s-config]: https://docs.k3s.io/add-ons/helm#customizing-packaged-components-with-helmchartconfig
#[expect(
    clippy::disallowed_types,
    reason = "chart values and component objects of any kind"
)]
fn config_of(release: &HelmRelease, layer: &Map<String, Value>) -> Result<DynamicObject, String> {
    dynamic(&HelmChartConfig {
        metadata: ObjectMeta {
            name: Some(release.helm_name().to_owned()),
            namespace: Some(CHART_NAMESPACE.to_owned()),
            ..ObjectMeta::default()
        },
        spec: HelmChartConfigSpec {
            values: Some(Value::Object(layer.clone())),
            ..HelmChartConfigSpec::default()
        },
    })
}

/// `object` as a [`DynamicObject`], with its `apiVersion` and `kind`: the plan's working object,
/// an untyped edge that holds a step's object of any kind.
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "chart values and component objects of any kind"
)]
pub(crate) fn dynamic<K: Resource + Serialize>(object: &K) -> Result<DynamicObject, String> {
    let mut value = serde_json::to_value(object).map_err(|e| e.to_string())?;
    if let Some(fields) = value.as_object_mut() {
        fields.insert("apiVersion".to_owned(), K::API_VERSION.into());
        fields.insert("kind".to_owned(), K::KIND.into());
    }
    serde_json::from_value(value).map_err(|e| e.to_string())
}

/// The namespace labels of the Pod Security modes.
pub(crate) const POD_SECURITY_MODES: [&str; 3] = [
    PodSecurityLevel::ENFORCE,
    PodSecurityLevel::AUDIT,
    PodSecurityLevel::WARN,
];

/// A namespace with its Pod Security level in every mode [pss], labelled as the platform's. `audit`
/// and `warn` also check workload objects, so a cluster default stricter than the level would flag
/// each one. A project's policy admits the platform's namespaces, so an operator reaches the
/// databases it runs in a project.
///
/// `None` for a namespace Kubernetes keeps for itself, such as `kube-system`: it exists, and its
/// pods need more than a component's level.
///
/// [pss]: https://kubernetes.io/docs/concepts/security/pod-security-admission/#pod-security-admission-labels-for-namespaces
pub(crate) fn namespace(name: &str, level: PodSecurityLevel) -> Option<Namespace> {
    if is_system_namespace(name) {
        return None;
    }
    Some(Namespace {
        metadata: ObjectMeta {
            name: Some(name.to_owned()),
            labels: Some(
                POD_SECURITY_MODES
                    .into_iter()
                    .map(|mode| (mode.to_owned(), level.as_str().to_owned()))
                    .chain([(PLATFORM_LABEL.to_owned(), "true".to_owned())])
                    .collect(),
            ),
            ..ObjectMeta::default()
        },
        ..Namespace::default()
    })
}

/// What a chart release installs.
pub(crate) struct ChartRelease<'a> {
    /// The Helm release name.
    pub name: &'a str,
    /// The chart's name in `repo`, or an OCI reference.
    pub chart: &'a str,
    /// The HTTP chart repository.
    pub repo: Option<&'a str>,
    /// The chart version.
    pub version: &'a str,
    /// The release's namespace.
    pub namespace: &'a str,
}

/// A chart release as a `HelmChart` with `values`. `failurePolicy: abort` keeps a failed install
/// or upgrade as it is, for a person to see, rather than helm-controller's default of
/// uninstalling and installing again.
#[expect(
    clippy::disallowed_types,
    reason = "chart values and component objects of any kind"
)]
pub(crate) fn chart_object(chart: &ChartRelease<'_>, values: &Value) -> Result<HelmChart, String> {
    let values_content = values_content(values)?;
    Ok(HelmChart {
        metadata: ObjectMeta {
            name: Some(chart.name.to_owned()),
            namespace: Some(CHART_NAMESPACE.to_owned()),
            ..ObjectMeta::default()
        },
        spec: HelmChartSpec {
            chart: Some(chart.chart.to_owned()),
            repo: chart.repo.map(str::to_owned),
            version: Some(chart.version.to_owned()),
            target_namespace: Some(chart.namespace.to_owned()),
            failure_policy: Some(HelmChartFailurePolicy::Abort),
            values_content,
            ..HelmChartSpec::default()
        },
        status: None,
    })
}

/// `values` as YAML; `None` for no values.
#[expect(
    clippy::disallowed_types,
    reason = "chart values and component objects of any kind"
)]
fn values_content(values: &Value) -> Result<Option<String>, String> {
    if values.as_object().is_some_and(Map::is_empty) {
        return Ok(None);
    }
    yaml_values(values).map(Some)
}

#[expect(
    clippy::disallowed_types,
    reason = "chart values and component objects of any kind"
)]
fn yaml_values(values: &Value) -> Result<String, String> {
    serde_saphyr::to_string(values).map_err(|e| e.to_string())
}

#[expect(
    clippy::disallowed_types,
    reason = "chart values and component objects of any kind"
)]
fn helm_chart(release: &HelmRelease, values: &Value) -> Result<HelmChart, String> {
    chart_object(
        &ChartRelease {
            name: release.helm_name(),
            chart: &release.chart,
            repo: release.repo.as_deref(),
            version: &release.version,
            namespace: &release.namespace,
        },
        values,
    )
}

/// The objects of a YAML stream: a manifest release's files, which hold any kind. The documents
/// are read as values, an untyped edge, then become the plan's [`DynamicObject`]s.
#[expect(
    clippy::disallowed_types,
    reason = "chart values and component objects of any kind"
)]
fn objects_of(text: &str) -> Result<Vec<DynamicObject>, String> {
    let documents: Vec<Value> = serde_saphyr::from_multiple(text).map_err(|e| e.to_string())?;
    let mut objects = Vec::new();
    for document in documents.into_iter().filter(|d| !d.is_null()) {
        let object: DynamicObject = serde_json::from_value(document).map_err(|e| e.to_string())?;
        if object.types.is_none() || object.metadata.name.is_none() {
            return Err("an object has no kind or name".to_owned());
        }
        objects.push(object);
    }
    Ok(objects)
}

/// Labels an object as the release's.
pub(crate) fn label_release(metadata: &mut ObjectMeta, component: &str, release: &str) {
    metadata.labels.get_or_insert_default().extend([
        (MANAGED_BY.to_owned(), MANAGED_BY_ZEABUR.to_owned()),
        (COMPONENT.to_owned(), component.to_owned()),
        (RELEASE.to_owned(), release.to_owned()),
    ]);
}

/// Labels an object as the release's and annotates it with the catalog file it came from.
fn mark(metadata: &mut ObjectMeta, file: &ComponentFile, release: &str, catalog_version: &str) {
    label_release(metadata, &file.id, release);
    metadata.annotations.get_or_insert_default().extend([
        (SOURCE_DIGEST.to_owned(), file.source_digest.clone()),
        (CATALOG_VERSION.to_owned(), catalog_version.to_owned()),
    ]);
}

/// The components with a `HelmChart` Zeabur wrote, as `namespace/name` → component. Each is
/// installed or being installed by Zeabur, whatever detection finds.
#[must_use]
pub fn written(facts: &ClusterFacts) -> BTreeMap<String, String> {
    facts
        .k3s_helm_chart_labels
        .iter()
        .filter(|(_, labels)| {
            labels
                .get(MANAGED_BY)
                .is_some_and(|m| m == MANAGED_BY_ZEABUR)
        })
        .filter_map(|(key, labels)| Some((key.clone(), labels.get(COMPONENT)?.clone())))
        .collect()
}

/// The steps of the component that have not started: its chart releases with no `HelmChart`
/// Zeabur wrote for them.
///
/// A release whose `skipIfPresent` CRDs all exist is left out, as the install leaves it out.
#[must_use]
pub fn unstarted(file: &ComponentFile, facts: &ClusterFacts) -> Vec<String> {
    let started: BTreeSet<&str> = facts
        .k3s_helm_chart_labels
        .values()
        .filter(|labels| {
            labels
                .get(MANAGED_BY)
                .is_some_and(|m| m == MANAGED_BY_ZEABUR)
                && labels.get(COMPONENT).is_some_and(|c| *c == file.id)
        })
        .filter_map(|labels| labels.get(RELEASE).map(String::as_str))
        .collect();
    file.declaration
        .releases
        .iter()
        .filter(|r| r.helm().is_some())
        .filter(|r| {
            let skip = r.skip_if_present();
            skip.is_empty() || !skip.iter().all(|crd| facts.crds.contains(crd))
        })
        .filter_map(Release::name)
        .filter(|name| !started.contains(name))
        .map(str::to_owned)
        .collect()
}

/// The objects of each inline release of the component, by release name, as the file writes them.
///
/// A release whose `skipIfPresent` CRDs all exist is left out, as the install leaves it out. If
/// none of a release's objects exist, it has not started: [`unstarted`] reads only charts.
///
/// # Errors
///
/// A release's objects do not read.
#[expect(clippy::disallowed_types, reason = "component objects of any kind")]
pub fn inline_releases<'a>(
    file: &'a ComponentFile,
    facts: &ClusterFacts,
) -> Result<Vec<(&'a InlineRelease, Vec<DynamicObject>)>, String> {
    file.declaration
        .releases
        .iter()
        .filter_map(|r| match r {
            Release::Inline(inline) => Some(inline),
            Release::Helm(_) | Release::Manifest(_) | Release::Unknown => None,
        })
        .filter(|r| {
            r.skip_if_present.is_empty()
                || !r.skip_if_present.iter().all(|crd| facts.crds.contains(crd))
        })
        .map(|r| Ok((r, objects_of(&r.manifests)?)))
        .collect()
}

/// The installed components that need `id`, which keep it from being removed. An installed
/// component whose file does not read may need it too, so it also keeps `id`.
#[must_use]
pub fn needed_by<'a>(
    snapshot: &'a Snapshot,
    id: &str,
    installed: &BTreeSet<String>,
) -> Vec<&'a str> {
    snapshot
        .needed_by(id)
        .into_iter()
        .chain(snapshot.problems.keys().map(String::as_str))
        .filter(|c| *c != id && installed.contains(*c))
        .collect()
}

/// How far one step, or one check, has come.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Progress {
    /// Not written yet.
    Pending,
    /// Written; the controller works on it.
    Waiting,
    /// Done.
    Ready,
    /// It will not get ready without a change: why.
    Failed(String),
}

/// When Zeabur last wrote the object, as [`FIELD_MANAGER`] or [`SETTINGS_FIELD_MANAGER`].
fn written_at(metadata: &ObjectMeta) -> Option<Timestamp> {
    metadata
        .managed_fields
        .iter()
        .flatten()
        .filter(|m| {
            matches!(
                m.manager.as_deref(),
                Some(FIELD_MANAGER | SETTINGS_FIELD_MANAGER)
            )
        })
        .filter_map(|m| m.time.as_ref().map(|t| t.0))
        .max()
}

/// Whether a `HelmChart` is installed as last written.
///
/// `job`, the Job its status names, must be created at or after Zeabur's last write and complete,
/// and the `Failed` condition must not be `True`. The condition has no time, so a failure counts
/// only while its Job is not older than the write.
#[must_use]
pub fn chart_progress(chart: &HelmChart, job: Option<&Job>) -> Progress {
    progress_since(written_at(&chart.metadata), chart, job)
}

/// Whether the `HelmChart` a `HelmChartConfig` changes is installed with it: as
/// [`chart_progress`], with the Job created at or after Zeabur's last write of the config.
#[must_use]
pub fn config_progress(config: &ObjectMeta, chart: &HelmChart, job: Option<&Job>) -> Progress {
    progress_since(written_at(config), chart, job)
}

fn progress_since(written: Option<Timestamp>, chart: &HelmChart, job: Option<&Job>) -> Progress {
    let conditions = chart
        .status
        .as_ref()
        .and_then(|s| s.conditions.as_deref())
        .unwrap_or_default();
    let current = job.map(|job| {
        let created = job.metadata.creation_timestamp.as_ref().map(|t| t.0);
        match (written, created) {
            (Some(written), Some(created)) => created >= truncate(written),
            (None, Some(_)) => true,
            (_, None) => false,
        }
    });
    if current != Some(false)
        && let Some(failed) = conditions
            .iter()
            .find(|c| c.r#type == "Failed" && c.status == "True")
    {
        return Progress::Failed(failed.message.clone().unwrap_or_default());
    }
    let Some(job) = job else {
        return Progress::Waiting;
    };
    if current != Some(true) {
        return Progress::Waiting;
    }
    let state = readiness::job(job);
    match (state.status, state.reason) {
        (Status::Current, Reason::JobComplete) => Progress::Ready,
        (Status::Failed, _) => Progress::Failed(format!(
            "the Helm Job {} failed",
            job.metadata.name.as_deref().unwrap_or_default()
        )),
        _ => Progress::Waiting,
    }
}

/// Kubernetes keeps timestamps to the second, so a Job created in the second of the write
/// counts as after it.
fn truncate(t: Timestamp) -> Timestamp {
    Timestamp::from_second(t.as_second()).unwrap_or(t)
}

/// Whether an inline object of `group` and `kind` is ready, by kstatus.
///
/// The built-in kinds that `zeabur_model::readiness` knows follow the rule of their kind, a CRD
/// follows `Established`, and the rest follow the generic rule. A failure names the object and
/// its reason or condition.
#[must_use]
#[expect(
    clippy::disallowed_types,
    reason = "chart values and component objects of any kind"
)]
pub fn object_progress(
    group: &str,
    kind: &str,
    object: Option<&DynamicObject>,
    now: Timestamp,
) -> Progress {
    let Some(object) = object else {
        return Progress::Pending;
    };
    kstatus(group, kind, object, now).unwrap_or(Progress::Waiting)
}

/// The kstatus answer for `object`; `None` when it does not parse as its kind.
#[expect(
    clippy::disallowed_types,
    reason = "chart values and component objects of any kind"
)]
fn kstatus(group: &str, kind: &str, object: &DynamicObject, now: Timestamp) -> Option<Progress> {
    let name = object.metadata.name.as_deref().unwrap_or_default();
    let answer = |explained: Explained<'_>| progress(kind, name, explained);
    Some(match (group, kind) {
        ("apps", "Deployment") => answer(readiness::deployment(&parsed(object)?).into()),
        ("apps", "StatefulSet") => answer(readiness::stateful_set(&parsed(object)?).into()),
        ("apps", "DaemonSet") => answer(readiness::daemon_set(&parsed(object)?).into()),
        ("", "Pod") => answer(readiness::pod(&parsed(object)?, now).into()),
        ("batch", "Job") => answer(readiness::job(&parsed(object)?).into()),
        ("apiextensions.k8s.io", "CustomResourceDefinition") => {
            answer(readiness::custom_resource_definition(&parsed(object)?))
        }
        _ => answer(readiness::generic(&object.metadata, &status_of(object)?)),
    })
}

fn progress(kind: &str, name: &str, explained: Explained<'_>) -> Progress {
    match explained.readiness.status {
        Status::Current => Progress::Ready,
        Status::InProgress => Progress::Waiting,
        Status::Failed => Progress::Failed(explained.cause.map_or_else(
            || format!("{kind} {name}: {}", explained.readiness.reason),
            |cause| format!("{kind} {name}: {cause}"),
        )),
    }
}

/// `object` as its typed kind `K`.
#[expect(
    clippy::disallowed_types,
    reason = "chart values and component objects of any kind"
)]
fn parsed<K: serde::de::DeserializeOwned>(object: &DynamicObject) -> Option<K> {
    serde_json::to_value(object)
        .and_then(serde_json::from_value)
        .ok()
}

/// The `status` fields the generic rule reads, from an object of a kind not known here: the
/// `data` of the [`DynamicObject`] is an untyped edge.
#[expect(
    clippy::disallowed_types,
    reason = "chart values and component objects of any kind"
)]
fn status_of(object: &DynamicObject) -> Option<GenericStatus> {
    #[derive(Deserialize)]
    struct Body {
        #[serde(default)]
        status: GenericStatus,
    }
    serde_json::from_value::<Body>(object.data.clone())
        .ok()
        .map(|body| body.status)
}

/// The served resource of a health check's objects: the one of its `apiVersion` and `kind`.
#[must_use]
pub fn health_resource<'a>(
    resource: &HealthResource,
    served: &'a [ServedResource],
) -> Option<&'a ServedResource> {
    served.iter().find(|r| {
        r.group == resource.group() && r.version == resource.version() && r.kind == resource.kind
    })
}

/// Whether a health check passes on `objects` of `resource`, the objects it names.
///
/// Without a `condition`, each object is `Current` by kstatus. With one, each object passes the
/// generic rule's checks of deletion, generation, `Reconciling` and `Stalled`, and has the
/// condition `True`. No object yet is waiting. A failure names the object and its reason or
/// condition.
#[must_use]
#[expect(
    clippy::disallowed_types,
    reason = "chart values and component objects of any kind"
)]
pub fn check_progress(
    check: &Health,
    resource: &ServedResource,
    objects: &[DynamicObject],
    now: Timestamp,
) -> Progress {
    if objects.is_empty() {
        return Progress::Waiting;
    }
    let (group, kind) = (resource.group.as_str(), resource.kind.as_str());
    let mut waiting = false;
    for object in objects {
        let progress = check.condition.as_deref().map_or_else(
            || kstatus(group, kind, object, now).unwrap_or(Progress::Waiting),
            |condition| condition_progress(kind, object, condition),
        );
        match progress {
            Progress::Ready => {}
            Progress::Failed(why) => return Progress::Failed(why),
            Progress::Pending | Progress::Waiting => waiting = true,
        }
    }
    if waiting {
        Progress::Waiting
    } else {
        Progress::Ready
    }
}

/// `condition` of `object` is `True`, once the generic rule finds the object observed, not
/// reconciling and not stalled.
#[expect(
    clippy::disallowed_types,
    reason = "chart values and component objects of any kind"
)]
fn condition_progress(kind: &str, object: &DynamicObject, condition: &str) -> Progress {
    let Some(status) = status_of(object) else {
        return Progress::Waiting;
    };
    let explained = readiness::generic(&object.metadata, &status);
    let reason = explained.readiness.reason;
    if explained.readiness.status == Status::Failed {
        let name = object.metadata.name.as_deref().unwrap_or_default();
        return progress(kind, name, explained);
    }
    let unsettled = [
        Reason::Terminating,
        Reason::LatestGenerationNotObserved,
        Reason::Reconciling,
    ];
    let holds = status
        .conditions
        .iter()
        .any(|c| c.type_ == condition && c.status == "True");
    if holds && !unsettled.contains(&reason) {
        Progress::Ready
    } else {
        Progress::Waiting
    }
}

/// A check's `timeout`, such as `60s` or `5m`, in seconds; 300 when it does not read.
#[must_use]
pub fn timeout_seconds(text: &str) -> i64 {
    let (number, unit) = text.split_at(
        text.find(|c: char| !c.is_ascii_digit())
            .unwrap_or(text.len()),
    );
    let n: i64 = number.parse().unwrap_or(0);
    match unit {
        "s" | "" if n > 0 => n,
        "m" if n > 0 => n * 60,
        "h" if n > 0 => n * 3600,
        _ => 300,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use serde_json::json;
    use zeabur_catalog_format::component::{self, Contribution, HealthResource, ReleaseRef};
    use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::{
        FieldsV1, ManagedFieldsEntry,
    };

    use super::*;
    use crate::api;

    const FILES: &[&str] = &[
        "cert-manager",
        "cloudnative-pg",
        "crowdsec",
        "falco",
        "keda",
        "keda-http-add-on",
        "system-upgrade-controller",
        "tailscale-operator",
        "traefik",
        "velero",
        "victoria-logs",
        "victoria-metrics-operator",
    ];

    const SUC: &str =
        "https://github.com/rancher/system-upgrade-controller/releases/download/v0.21.1";

    /// Short stand-ins for the files of the manifest releases of `FILES`.
    fn manifests() -> Manifests {
        let crd = |name: &str| {
            format!(
                "apiVersion: apiextensions.k8s.io/v1\nkind: CustomResourceDefinition\nmetadata:\n  name: {name}\n"
            )
        };
        [
            (
                "https://github.com/kubernetes-sigs/gateway-api/releases/download/v1.7.0/standard-install.yaml".to_owned(),
                crd("httproutes.gateway.networking.k8s.io"),
            ),
            (format!("{SUC}/crd.yaml"), crd("plans.upgrade.cattle.io")),
            (
                format!("{SUC}/system-upgrade-controller.yaml"),
                "apiVersion: v1\nkind: Namespace\nmetadata:\n  name: system-upgrade\n---\n\
                 apiVersion: apps/v1\nkind: Deployment\nmetadata:\n  name: system-upgrade-controller\n  \
                 namespace: system-upgrade\n"
                    .to_owned(),
            ),
        ]
        .into_iter()
        .map(|(url, text)| (url, text.into()))
        .collect()
    }

    /// Zeabur Catalog v0.6.1 with the components of `FILES` only.
    fn snapshot() -> Snapshot {
        let mut index = api::index(&api::fixture_file("catalog.json").unwrap()).unwrap();
        index.components.retain(|c| FILES.contains(&c.id.as_str()));
        index.templates.clear();
        let fetched = api::Fetched {
            components: FILES
                .iter()
                .map(|id| {
                    let file = api::fixture_file(&format!("components/{id}.json")).unwrap();
                    ((*id).to_owned(), api::component(&index, id, &file).unwrap())
                })
                .collect(),
            ..api::Fetched::default()
        };
        Snapshot::assemble(index, fetched, None, Timestamp::UNIX_EPOCH).unwrap()
    }

    static NO_VALUES: Values = BTreeMap::new();

    static NO_RELEASES: BTreeSet<String> = BTreeSet::new();

    const fn none() -> Inputs<'static> {
        Inputs {
            given: &NO_VALUES,
            kept: &NO_VALUES,
            addresses: None,
            unmigrated: &NO_RELEASES,
        }
    }

    fn set(items: &[&str]) -> BTreeSet<String> {
        items.iter().map(|s| (*s).to_owned()).collect()
    }

    fn kind(object: &DynamicObject) -> &str {
        object.types.as_ref().map_or("", |t| t.kind.as_str())
    }

    fn label<'a>(object: &'a DynamicObject, key: &str) -> Option<&'a str> {
        object
            .metadata
            .labels
            .as_ref()?
            .get(key)
            .map(String::as_str)
    }

    fn map(value: Value) -> Map<String, Value> {
        let Value::Object(m) = value else {
            unreachable!()
        };
        m
    }

    /// What a person sets for `component`: the layer of each release and the Secret keys.
    fn settings_of(
        component: &str,
        releases: &[(&str, Value)],
        secrets: &[(&str, &str)],
    ) -> Values {
        Values::from([(
            component.to_owned(),
            Settings {
                releases: releases
                    .iter()
                    .map(|(r, v)| ((*r).to_owned(), map(v.clone())))
                    .collect(),
                secrets: secrets
                    .iter()
                    .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                    .collect(),
            },
        )])
    }

    fn bare<'a>(
        empty: &'a BTreeSet<String>,
        packaged: &'a BTreeMap<String, PackagedChart>,
    ) -> Target<'a> {
        Target {
            distribution: Some("k3s"),
            platform: "linux/amd64",
            architectures: empty,
            kube_version: "v1.36.5+k3s1",
            capabilities: empty,
            components: empty,
            written: empty,
            packaged,
            zeabur_namespace: "zeabur",
        }
    }

    fn with_inputs(id: &str, given: &Values, kept: &Values) -> Result<Install, Refusal> {
        let (empty, packaged) = (BTreeSet::new(), BTreeMap::new());
        let inputs = Inputs {
            given,
            kept,
            ..none()
        };
        install(
            &snapshot(),
            id,
            &bare(&empty, &packaged),
            &manifests(),
            inputs,
        )
    }

    /// Velero's layer with a store: the catalog's list item with a bucket and an S3 URL, since
    /// Helm replaces a list as a whole.
    /// A location in Velero's layer, which the catalog leaves out.
    fn velero_layer(bucket: &str) -> Value {
        json!({"configuration": {"backupStorageLocation": [{
            "name": "default",
            "annotations": {"helm.sh/resource-policy": "keep"},
            "provider": "aws",
            "default": true,
            "caCertRef": {"name": "velero-ca", "key": "ca.crt"},
            "bucket": bucket,
            "config": {
                "region": "us-east-1",
                "s3ForcePathStyle": "true",
                "customerKeyEncryptionSecret": "velero-backup-key/key",
                "s3Url": "https://minio.example.com",
            },
        }]}})
    }

    const CLOUD: &str = "velero/velero-credentials/cloud";

    fn velero_given() -> Values {
        settings_of(
            "velero",
            &[("velero", velero_layer("backups"))],
            &[(CLOUD, "[default]\naws_access_key_id=a\n")],
        )
    }

    /// The objects of an install, by `kind/name`.
    fn objects(install: &Install) -> Vec<String> {
        install
            .steps
            .iter()
            .flat_map(|s| &s.objects)
            .map(|d| {
                format!(
                    "{}/{}",
                    kind(&d.object),
                    d.object.metadata.name.clone().unwrap_or_default()
                )
            })
            .collect()
    }

    fn secret(install: &Install, name: &str) -> BTreeMap<String, String> {
        let object = install
            .steps
            .iter()
            .flat_map(|s| &s.objects)
            .find(|d| {
                kind(&d.object) == "Secret" && d.object.metadata.name.as_deref() == Some(name)
            })
            .unwrap();
        let secret: Secret = object.object.clone().try_parse().unwrap();
        secret
            .data
            .unwrap_or_default()
            .into_iter()
            .map(|(k, v)| (k, String::from_utf8(v.0).unwrap()))
            .collect()
    }

    fn desired_of<'a>(install: &'a Install, kind_name: &str) -> Option<&'a Desired> {
        install
            .steps
            .iter()
            .flat_map(|s| &s.objects)
            .find(|d| kind(&d.object) == kind_name)
    }

    fn chart_of(install: &Install) -> HelmChart {
        desired_of(install, HelmChart::KIND)
            .unwrap()
            .object
            .clone()
            .try_parse()
            .unwrap()
    }

    fn chart_values(install: &Install) -> Value {
        serde_saphyr::from_str(chart_of(install).spec.values_content.as_deref().unwrap()).unwrap()
    }

    /// The `spec.values` of the install's `HelmChartConfig`, the person's layer, and its field
    /// manager.
    fn layer_written(install: &Install) -> Option<(Value, &'static str)> {
        let d = desired_of(install, HelmChartConfig::KIND)?;
        let config: HelmChartConfig = d.object.clone().try_parse().ok()?;
        Some((config.spec.values?, d.field_manager))
    }

    fn state(install: &Install, key: &str) -> InputState {
        install
            .secrets
            .iter()
            .find(|s| secret_key(&s.secret) == key)
            .unwrap()
            .state
    }

    fn addresses(cidr: &str, taken: &[&str]) -> ServiceAddresses {
        ServiceAddresses {
            cidrs: vec![cidr.to_owned()],
            taken: taken.iter().map(|a| a.parse().unwrap()).collect(),
        }
    }

    #[test]
    fn a_free_address_is_the_lowest_of_the_static_band_that_nobody_holds() {
        let k3s = addresses("10.43.0.0/16", &["10.43.0.1", "10.43.0.2", "10.43.0.10"]);
        assert_eq!(
            k3s.free(&BTreeSet::new()),
            Some("10.43.0.3".parse().unwrap())
        );
        let picked = BTreeSet::from(["10.43.0.3".parse().unwrap()]);
        assert_eq!(k3s.free(&picked), Some("10.43.0.4".parse().unwrap()));
        // A /24 keeps 16 addresses after the network address for fixed ClusterIPs.
        let full: Vec<String> = (1..=16).map(|i| format!("10.96.0.{i}")).collect();
        let full: Vec<&str> = full.iter().map(String::as_str).collect();
        assert_eq!(
            addresses("10.96.0.0/24", &full).free(&BTreeSet::new()),
            None
        );
        assert_eq!(
            addresses("fd00:10:96::/112", &["fd00:10:96::1"]).free(&BTreeSet::new()),
            Some("fd00:10:96::2".parse().unwrap())
        );
        assert_eq!(ServiceAddresses::default().free(&BTreeSet::new()), None);
    }

    /// Velero with two values that `generate: {type: clusterIP}`, as Zeabur Builder's zot does.
    fn with_cluster_ips(given: &Values, kept: &Values, at: Option<&ServiceAddresses>) -> Install {
        let mut snapshot = snapshot();
        let velero = snapshot.components.get_mut("velero").unwrap();
        let Some(Release::Helm(release)) = velero.declaration.releases.first_mut() else {
            unreachable!()
        };
        for path in ["service.clusterIP", "other.clusterIP"] {
            release.generated.push(component::Generated {
                path: path.to_owned(),
                generate: Generate::ClusterIp,
            });
        }
        let (empty, packaged) = (BTreeSet::new(), BTreeMap::new());
        let inputs = Inputs {
            given,
            kept,
            addresses: at,
            ..none()
        };
        install(
            &snapshot,
            "velero",
            &bare(&empty, &packaged),
            &manifests(),
            inputs,
        )
        .unwrap()
    }

    fn velero_settings(install: &Install) -> &ReleaseSettings {
        install
            .settings
            .iter()
            .find(|r| r.release == "velero")
            .unwrap()
    }

    #[test]
    fn a_generated_cluster_ip_goes_into_the_layer_once_and_the_next_install_keeps_it() {
        let k3s = addresses("10.43.0.0/16", &["10.43.0.1", "10.43.0.10"]);
        let install = with_cluster_ips(&velero_given(), &Values::new(), Some(&k3s));
        let own = velero_settings(&install);
        assert_eq!(own.generated, ["service.clusterIP", "other.clusterIP"]);
        assert_eq!(own.layer["service"]["clusterIP"], "10.43.0.2");
        // Two values never take the same address.
        assert_eq!(own.layer["other"]["clusterIP"], "10.43.0.3");
        let (layer, manager) = layer_written(&install).unwrap();
        assert_eq!(layer["service"]["clusterIP"], "10.43.0.2");
        assert_eq!(manager, SETTINGS_FIELD_MANAGER);
        // The catalog's layer does not have it.
        assert!(chart_values(&install).get("service").is_none());

        // Once on the cluster, the address stays, and the plan does not write the layer.
        let held = addresses("10.43.0.0/16", &["10.43.0.1", "10.43.0.2", "10.43.0.10"]);
        let mut kept = velero_layer("backups");
        kept["service"] = json!({"clusterIP": "10.43.0.2"});
        kept["other"] = json!({"clusterIP": "10.43.0.3"});
        let kept = settings_of("velero", &[("velero", kept)], &[(CLOUD, "c")]);
        let again = with_cluster_ips(&Values::new(), &kept, Some(&held));
        let own = velero_settings(&again);
        assert_eq!(own.generated, Vec::<String>::new());
        assert_eq!(own.layer["service"]["clusterIP"], "10.43.0.2");
        assert!(!own.write);
        assert_eq!(layer_written(&again), None);
        // The same request again, whose layer has no address, keeps the kept ones and makes none.
        let again = with_cluster_ips(&velero_given(), &kept, None);
        let own = velero_settings(&again);
        assert_eq!(own.generated, Vec::<String>::new());
        assert_eq!(own.layer["service"]["clusterIP"], "10.43.0.2");
        assert_eq!(own.layer["other"]["clusterIP"], "10.43.0.3");

        // A given address that no Service holds yet is not generated for another value.
        let mut layer = velero_layer("backups");
        layer["other"] = json!({"clusterIP": "10.43.0.2"});
        let given = settings_of("velero", &[("velero", layer)], &[(CLOUD, "c")]);
        let install = with_cluster_ips(&given, &Values::new(), Some(&k3s));
        assert_eq!(
            velero_settings(&install).layer["service"]["clusterIP"],
            "10.43.0.3"
        );
    }

    #[test]
    fn a_cluster_ip_stays_unset_without_the_clusters_addresses() {
        let install = with_cluster_ips(&velero_given(), &Values::new(), None);
        assert_eq!(velero_settings(&install).generated, Vec::<String>::new());
        let full = ServiceAddresses {
            taken: (1..=14)
                .map(|i| format!("10.96.0.{i}").parse().unwrap())
                .collect(),
            ..addresses("10.96.0.0/28", &[])
        };
        let install = with_cluster_ips(&velero_given(), &Values::new(), Some(&full));
        assert_eq!(velero_settings(&install).generated, Vec::<String>::new());
    }

    #[test]
    fn the_layer_goes_into_a_helm_chart_config_and_the_secrets_before_the_chart() {
        let install = with_inputs("velero", &velero_given(), &Values::new()).unwrap();
        assert_eq!(install.missing(), None);
        assert_eq!(
            objects(&install),
            [
                "Namespace/velero",
                "Secret/velero-credentials",
                "Secret/velero-ca",
                "Secret/velero-backup-key",
                "HelmChartConfig/velero",
                "HelmChart/velero",
            ]
        );
        let (layer, manager) = layer_written(&install).unwrap();
        assert_eq!(manager, SETTINGS_FIELD_MANAGER);
        assert_eq!(layer, velero_layer("backups"));
        // The chart has the catalog's layer only.
        let values = chart_values(&install);
        assert_eq!(
            values["configuration"]["backupStorageLocation"][0].get("bucket"),
            None
        );
        assert_eq!(values["deployNodeAgent"], false);
        let chart = desired_of(&install, HelmChart::KIND).unwrap();
        assert_eq!(chart.field_manager, FIELD_MANAGER);
        assert!(
            !chart
                .object
                .metadata
                .annotations
                .clone()
                .unwrap_or_default()
                .contains_key(crate::migrate::INPUTS)
        );

        assert_eq!(state(&install, CLOUD), InputState::Given);
        assert_eq!(
            secret(&install, "velero-credentials")["cloud"],
            "[default]\naws_access_key_id=a\n"
        );
        // A key that is neither required nor generated is created empty.
        assert_eq!(
            state(&install, "velero/velero-ca/ca.crt"),
            InputState::Empty
        );
        assert_eq!(secret(&install, "velero-ca")["ca.crt"], "");
        let key = &secret(&install, "velero-backup-key")["key"];
        assert_eq!(key.len(), 32);
        assert_eq!(
            state(&install, "velero/velero-backup-key/key"),
            InputState::Generated
        );
    }

    #[test]
    fn a_required_key_without_a_value_or_a_layer_that_fails_settings_is_refused() {
        const SECRET: &str = "tailscale/operator-oauth/client_secret";
        let id = ("tailscale/operator-oauth/client_id", "id");
        let given = settings_of("tailscale-operator", &[], &[id]);
        let install = with_inputs("tailscale-operator", &given, &Values::new()).unwrap();
        assert_eq!(state(&install, SECRET), InputState::Missing);
        assert_eq!(
            install.missing(),
            Some(Refusal::Missing {
                component: "tailscale-operator".to_owned(),
                input: SECRET.to_owned(),
            })
        );
        // An empty text is no value.
        let given = settings_of("tailscale-operator", &[], &[id, (SECRET, "")]);
        let install = with_inputs("tailscale-operator", &given, &Values::new()).unwrap();
        assert_eq!(state(&install, SECRET), InputState::Missing);

        let mut layer = velero_layer("backups");
        layer["configuration"]["backupStorageLocation"][0]["bucket"] = json!(7);
        let given = settings_of("velero", &[("velero", layer)], &[(CLOUD, "c")]);
        let install = with_inputs("velero", &given, &Values::new()).unwrap();
        let Some(Refusal::Invalid {
            component, release, ..
        }) = install.missing()
        else {
            panic!("velero's settings are not refused as invalid");
        };
        assert_eq!((component.as_str(), release.as_str()), ("velero", "velero"));
    }

    #[test]
    fn a_kept_layer_and_kept_keys_are_reused_and_never_generated_again() {
        let kept = settings_of(
            "velero",
            &[("velero", velero_layer("old"))],
            &[(CLOUD, "old credentials")],
        );
        let install = with_inputs("velero", &Values::new(), &kept).unwrap();
        assert_eq!(install.missing(), None);
        assert_eq!(state(&install, CLOUD), InputState::Kept);
        assert_eq!(velero_settings(&install).layer, map(velero_layer("old")));
        assert_eq!(layer_written(&install), None);

        // A given layer replaces the kept one; a key left out is kept.
        let given = settings_of("velero", &[("velero", velero_layer("new"))], &[]);
        let install = with_inputs("velero", &given, &kept).unwrap();
        assert_eq!(layer_written(&install).unwrap().0, velero_layer("new"));
        assert_eq!(state(&install, CLOUD), InputState::Kept);
    }

    #[test]
    fn keys_that_share_a_secret_are_its_keys() {
        let given = settings_of(
            "tailscale-operator",
            &[],
            &[
                ("tailscale/operator-oauth/client_id", "id"),
                ("tailscale/operator-oauth/client_secret", "secret"),
            ],
        );
        let install = with_inputs("tailscale-operator", &given, &Values::new()).unwrap();
        assert_eq!(
            objects(&install),
            [
                "Namespace/tailscale",
                "Secret/operator-oauth",
                "HelmChart/tailscale-operator",
            ]
        );
        assert_eq!(
            secret(&install, "operator-oauth"),
            BTreeMap::from([
                ("client_id".to_owned(), "id".to_owned()),
                ("client_secret".to_owned(), "secret".to_owned()),
            ])
        );
    }

    #[test]
    fn a_removal_writes_no_secrets() {
        let velero = &snapshot().components["velero"];
        let steps = steps_of(
            velero,
            "0.7.0",
            &Manifests::new(),
            &Resolved::default(),
            &Contributions::default(),
            "zeabur",
        )
        .unwrap();
        assert!(
            steps
                .iter()
                .flat_map(|s| &s.objects)
                .all(|d| kind(&d.object) != "Secret")
        );
        assert_eq!(
            input_secrets(velero),
            [
                "velero/velero-credentials",
                "velero/velero-ca",
                "velero/velero-backup-key",
            ]
        );
    }

    #[test]
    fn what_zeabur_cannot_install_yet_says_why() {
        let snapshot = snapshot();
        assert_eq!(unsupported(&snapshot.components["crowdsec"]), None);
        assert_eq!(unsupported(&snapshot.components["traefik"]), None);
        assert_eq!(unsupported(&snapshot.components["velero"]), None);
    }

    #[test]
    fn an_object_with_other_content_is_written_again() {
        let install = with_inputs("velero", &velero_given(), &Values::new()).unwrap();
        let desired: Vec<&DynamicObject> = install
            .steps
            .iter()
            .flat_map(|s| &s.objects)
            .map(|d| &d.object)
            .collect();
        let chart = desired.iter().find(|o| kind(o) == HelmChart::KIND).unwrap();
        // The cluster adds fields; what Zeabur writes is still there.
        let mut found = (*chart).clone();
        found.data["spec"]["bootstrap"] = json!(false);
        found.data["status"] = json!({"jobName": "helm-install-velero"});
        assert!(holds(chart, &found));
        // A chart with the annotation of Zeabur v0.3.x is written again.
        let mut old = found.clone();
        old.metadata
            .annotations
            .get_or_insert_default()
            .insert(crate::migrate::INPUTS.to_owned(), "{}".to_owned());
        assert!(!holds(chart, &old));

        // The person's layer holds only when it is the same: a key it leaves out is removed.
        let config = desired
            .iter()
            .find(|o| kind(o) == HelmChartConfig::KIND)
            .unwrap();
        let mut more = (*config).clone();
        more.data["spec"]["values"]["extra"] = json!(1);
        assert!(!holds(config, &more));
        assert!(holds(config, config));
        // With field managers: a key that `kubectl` set holds, one Zeabur still owns does not.
        let managed = |owned: Value| {
            let mut found = more.clone();
            found.metadata.managed_fields = Some(vec![
                ManagedFieldsEntry {
                    manager: Some(SETTINGS_FIELD_MANAGER.to_owned()),
                    operation: Some("Apply".to_owned()),
                    fields_v1: Some(FieldsV1(json!({"f:spec": {"f:values": owned}}))),
                    ..ManagedFieldsEntry::default()
                },
                ManagedFieldsEntry {
                    manager: Some("kubectl".to_owned()),
                    operation: Some("Apply".to_owned()),
                    fields_v1: Some(FieldsV1(json!({"f:spec": {"f:values": {"f:extra": {}}}}))),
                    ..ManagedFieldsEntry::default()
                },
            ]);
            found
        };
        let layer = config.data["spec"]["values"].as_object().unwrap();
        let ours: Map<String, Value> = layer
            .keys()
            .map(|k| (format!("f:{k}"), json!({})))
            .collect();
        assert!(holds(config, &managed(Value::Object(ours.clone()))));
        let mut stale = ours;
        stale.insert("f:extra".to_owned(), json!({}));
        assert!(!holds(config, &managed(Value::Object(stale))));

        let credentials = desired
            .iter()
            .find(|o| o.metadata.name.as_deref() == Some("velero-credentials"))
            .unwrap();
        let mut other = (*credentials).clone();
        other.data["data"]["cloud"] = json!("b3RoZXI=");
        assert!(!holds(credentials, &other));
        assert!(holds(credentials, credentials));
        let namespace = desired.first().unwrap();
        assert!(holds(
            namespace,
            &object(
                json!({"apiVersion": "v1", "kind": "Namespace", "metadata": {"name": "velero"}})
            )
        ));
    }

    fn plan(id: &str, capabilities: &[&str], components: &[&str]) -> Result<Install, Refusal> {
        plan_written(id, capabilities, components, &[])
    }

    fn plan_written(
        id: &str,
        capabilities: &[&str],
        components: &[&str],
        written: &[&str],
    ) -> Result<Install, Refusal> {
        let capabilities = set(capabilities);
        let components = set(components);
        let written = set(written);
        let target = Target {
            distribution: Some("k3s"),
            platform: "linux/amd64",
            architectures: &NO_RELEASES,
            kube_version: "v1.36.5+k3s1",
            capabilities: &capabilities,
            components: &components,
            written: &written,
            packaged: &BTreeMap::new(),
            zeabur_namespace: "zeabur",
        };
        install(&snapshot(), id, &target, &manifests(), none())
    }

    #[test]
    fn cert_manager_installs_its_chart_then_its_issuers() {
        let install = plan("cert-manager", &["ingress"], &[]).unwrap();
        assert_eq!(install.components, ["cert-manager"]);
        let releases: Vec<&str> = install.steps.iter().map(|s| s.release.as_str()).collect();
        assert_eq!(releases, ["cert-manager", "issuers"]);

        let chart = &install.steps[0].objects;
        let namespace = &chart[0].object;
        assert_eq!(kind(namespace), "Namespace");
        assert_eq!(
            label(namespace, PodSecurityLevel::ENFORCE),
            Some("restricted")
        );
        let helm: HelmChart = chart[1].object.clone().try_parse().unwrap();
        assert_eq!(kind(&chart[1].object), HelmChart::KIND);
        assert_eq!(helm.metadata.namespace.as_deref(), Some(CHART_NAMESPACE));
        assert_eq!(
            helm.spec.chart.as_deref(),
            Some("oci://quay.io/jetstack/charts/cert-manager")
        );
        assert_eq!(helm.spec.version.as_deref(), Some("v1.21.3"));
        assert_eq!(helm.spec.target_namespace.as_deref(), Some("cert-manager"));
        assert_eq!(
            helm.spec.failure_policy,
            Some(HelmChartFailurePolicy::Abort)
        );
        assert_eq!(label(&chart[1].object, COMPONENT), Some("cert-manager"));
        assert_eq!(label(&chart[1].object, MANAGED_BY), Some(MANAGED_BY_ZEABUR));
        assert_eq!(
            helm.metadata.annotations.unwrap_or_default()[CATALOG_VERSION],
            snapshot().index.catalog.version
        );

        // The release's values are the chart's values.
        let values: Value =
            serde_saphyr::from_str(helm.spec.values_content.as_deref().unwrap()).unwrap();
        assert_eq!(values["crds"]["keep"], true);
        assert_eq!(values["resources"]["limits"]["memory"], "128Mi");
        assert_eq!(values["webhook"]["resources"]["limits"]["memory"], "64Mi");
        assert!(
            values["webhook"]["image"]["tag"]
                .as_str()
                .unwrap()
                .contains("@sha256:")
        );

        // The issuers' namespace is already written by the step before.
        let issuers: Vec<&str> = install.steps[1]
            .objects
            .iter()
            .map(|d| d.object.metadata.name.as_deref().unwrap())
            .collect();
        assert_eq!(issuers, ["letsencrypt-staging", "letsencrypt"]);
        assert_eq!(
            label(&install.steps[1].objects[0].object, RELEASE),
            Some("issuers")
        );
    }

    #[test]
    fn a_needed_capability_the_cluster_lacks_comes_first() {
        let install = plan("cert-manager", &[], &[]).unwrap();
        assert_eq!(install.components, ["traefik", "cert-manager"]);

        let install = plan("cloudnative-pg", &["ingress"], &[]).unwrap();
        assert_eq!(install.components, ["cert-manager", "cloudnative-pg"]);
    }

    #[test]
    fn a_needed_component_comes_first_unless_installed() {
        let install = plan("keda-http-add-on", &[], &[]).unwrap();
        assert_eq!(install.components, ["keda", "keda-http-add-on"]);
        let install = plan("keda-http-add-on", &[], &["keda"]).unwrap();
        assert_eq!(install.components, ["keda-http-add-on"]);
    }

    #[test]
    fn a_needed_component_zeabur_began_stays_in_the_plan_once_detected() {
        // cert-manager's chart is written and its CRDs make it detected, but its issuers are not
        // written yet.
        let install = plan_written(
            "cloudnative-pg",
            &["ingress", "certificates"],
            &["cert-manager"],
            &["cert-manager"],
        )
        .unwrap();
        assert_eq!(install.components, ["cert-manager", "cloudnative-pg"]);
        let install = plan_written("keda-http-add-on", &[], &["keda"], &["keda"]).unwrap();
        assert_eq!(install.components, ["keda", "keda-http-add-on"]);
    }

    #[test]
    fn an_unknown_component_is_refused() {
        assert!(matches!(
            plan("nothing", &[], &[]),
            Err(Refusal::Unknown(_))
        ));
    }

    #[test]
    fn a_distribution_the_component_does_not_list_is_refused() {
        let capabilities = set(&["ingress"]);
        let components = set(&[]);
        let target = Target {
            distribution: Some("minikube"),
            platform: "linux/amd64",
            architectures: &NO_RELEASES,
            kube_version: "v1.36.5+k3s1",
            capabilities: &capabilities,
            components: &components,
            written: &BTreeSet::new(),
            packaged: &BTreeMap::new(),
            zeabur_namespace: "zeabur",
        };
        let refusal =
            install(&snapshot(), "cert-manager", &target, &manifests(), none()).unwrap_err();
        assert!(matches!(refusal, Refusal::NotHere { place, .. } if place == "minikube"));
    }

    #[test]
    fn a_kubernetes_version_outside_the_components_range_is_refused() {
        let capabilities = set(&["ingress"]);
        let components = set(&[]);
        let target = Target {
            distribution: Some("k3s"),
            platform: "linux/amd64",
            architectures: &NO_RELEASES,
            kube_version: "v1.33.4+k3s1",
            capabilities: &capabilities,
            components: &components,
            written: &BTreeSet::new(),
            packaged: &BTreeMap::new(),
            zeabur_namespace: "zeabur",
        };
        let refusal =
            install(&snapshot(), "victoria-logs", &target, &manifests(), none()).unwrap_err();
        assert!(
            matches!(refusal, Refusal::NotHere { component, place } if component == "victoria-logs" && place == "Kubernetes v1.33.4+k3s1")
        );
        assert!(install(&snapshot(), "cert-manager", &target, &manifests(), none()).is_ok());
    }

    #[test]
    fn a_namespace_kubernetes_keeps_is_not_written() {
        let traefik = &snapshot().components["traefik"];
        let namespaces: Vec<String> = steps_of(
            traefik,
            "0.7.0",
            &manifests(),
            &Resolved::default(),
            &Contributions::default(),
            "zeabur",
        )
        .unwrap()
        .into_iter()
        .flat_map(|s| s.objects)
        .filter(|d| kind(&d.object) == "Namespace")
        .filter_map(|d| d.object.metadata.name)
        .collect();
        assert_eq!(namespaces, ["traefik"]);
    }

    #[test]
    fn a_manifest_release_writes_the_objects_of_its_files() {
        let install = plan("system-upgrade-controller", &[], &[]).unwrap();
        let steps: Vec<(&str, Vec<&str>)> = install
            .steps
            .iter()
            .map(|s| {
                (
                    s.release.as_str(),
                    s.objects.iter().map(|d| kind(&d.object)).collect(),
                )
            })
            .collect();
        // The controller file's own Namespace is left out: the first step writes it with the
        // component's Pod Security level.
        assert_eq!(
            steps,
            [
                ("crds", vec!["Namespace", "CustomResourceDefinition"]),
                ("controller", vec!["Deployment"]),
            ]
        );
        let namespace = &install.steps[0].objects[0].object;
        assert_eq!(
            label(namespace, PodSecurityLevel::ENFORCE),
            Some("privileged")
        );
        let deployment = &install.steps[1].objects[0];
        assert_eq!(label(&deployment.object, RELEASE), Some("controller"));
        assert_eq!(
            label(&deployment.object, COMPONENT),
            Some("system-upgrade-controller")
        );

        let traefik = plan("traefik", &[], &[]).unwrap();
        assert_eq!(
            traefik.steps[0].skip_if_present,
            ["httproutes.gateway.networking.k8s.io"]
        );
    }

    #[test]
    fn a_manifest_release_without_its_files_is_refused() {
        let file = &snapshot().components["system-upgrade-controller"];
        let refusal = steps_of(
            file,
            "0.7.0",
            &Manifests::new(),
            &Resolved::default(),
            &Contributions::default(),
            "zeabur",
        )
        .unwrap_err();
        assert!(refusal.to_string().contains(&format!("{SUC}/crd.yaml")));
    }

    #[test]
    fn each_file_of_a_manifest_release_has_the_catalogs_digest() {
        let snapshot = snapshot();
        let file = &snapshot.components["system-upgrade-controller"];
        assert_eq!(
            downloads(file).unwrap(),
            [
                Download {
                    url: format!("{SUC}/crd.yaml"),
                    sha256: "1393ba034e7691273fc519b721a7f72a0cdbef8c7b051c9e408be96090b8478d"
                        .to_owned(),
                },
                Download {
                    url: format!("{SUC}/system-upgrade-controller.yaml"),
                    sha256: "5b46172058b198f8297c9966aacdcd9da2604f740254f0beae74e61b1ad84eac"
                        .to_owned(),
                },
            ]
        );

        let mut unlisted = file.clone();
        if let Release::Manifest(release) = &mut unlisted.declaration.releases[1] {
            release.url_digests.clear();
        }
        let refusal = downloads(&unlisted).unwrap_err();
        assert!(refusal.to_string().contains(&format!(
            "no sha256 digest for {SUC}/system-upgrade-controller.yaml"
        )));
    }

    #[test]
    fn a_download_is_used_only_when_its_digest_matches() {
        let empty = Download {
            url: "https://example.com/empty.yaml".to_owned(),
            sha256: "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855".to_owned(),
        };
        assert_eq!(verify(&empty, Vec::new()).unwrap(), "");
        let changed = verify(&empty, b"kind: Namespace".to_vec()).unwrap_err();
        assert!(
            changed.contains("https://example.com/empty.yaml"),
            "{changed}"
        );
    }

    #[test]
    fn an_inline_only_component_writes_its_objects() {
        let install = plan(
            "victoria-logs",
            &["certificates"],
            &["victoria-metrics-operator"],
        )
        .unwrap();
        assert_eq!(install.components, ["victoria-logs"]);
        let kinds: Vec<&str> = install.steps[0]
            .objects
            .iter()
            .map(|d| kind(&d.object))
            .collect();
        assert_eq!(kinds[0], "Namespace");
        assert!(kinds[1..].iter().all(|k| *k != HelmChart::KIND));
    }

    #[test]
    fn an_inline_release_input_patches_its_object_and_is_kept_in_an_annotation() {
        let (capabilities, components) =
            (set(&["certificates"]), set(&["victoria-metrics-operator"]));
        let (written, packaged) = (BTreeSet::new(), BTreeMap::new());
        let target = Target {
            distribution: Some("k3s"),
            platform: "linux/amd64",
            architectures: &NO_RELEASES,
            kube_version: "v1.36.5+k3s1",
            capabilities: &capabilities,
            components: &components,
            written: &written,
            packaged: &packaged,
            zeabur_namespace: "zeabur",
        };
        let values = |logs: Value| -> Values {
            let Value::Object(layer) = logs else {
                unreachable!()
            };
            BTreeMap::from([(
                "victoria-logs".to_owned(),
                Settings {
                    releases: BTreeMap::from([("logs".to_owned(), layer)]),
                    ..Settings::default()
                },
            )])
        };
        let plan = |given: &Values, kept: &Values| {
            let inputs = Inputs {
                given,
                kept,
                ..none()
            };
            install(&snapshot(), "victoria-logs", &target, &manifests(), inputs).unwrap()
        };
        let single = |install: &Install| {
            install.steps[0]
                .objects
                .iter()
                .find(|d| kind(&d.object) == "VLSingle")
                .map(|d| d.object.clone())
                .unwrap()
        };

        let given = values(json!({"storageClass": "fast"}));
        let install = plan(&given, &NO_VALUES);
        assert_eq!(install.missing(), None);
        let object = single(&install);
        assert_eq!(object.data["spec"]["storage"]["storageClassName"], "fast");
        let annotation = &object.metadata.annotations.as_ref().unwrap()[INPUTS];
        assert_eq!(annotation, r#"{"storageClass":"fast"}"#);

        // A later install without the input keeps the one given before.
        let install = plan(&NO_VALUES, &given);
        assert_eq!(
            single(&install).data["spec"]["storage"]["storageClassName"],
            "fast"
        );

        let install = plan(&NO_VALUES, &NO_VALUES);
        assert!(
            single(&install).data["spec"]["storage"]
                .get("storageClassName")
                .is_none()
        );

        let install = plan(&values(json!({"storageClass": "Fast!"})), &NO_VALUES);
        assert!(matches!(
            install.missing(),
            Some(Refusal::Invalid { release, .. }) if release == "logs"
        ));
    }

    #[test]
    fn a_component_another_installed_one_needs_is_kept() {
        let snapshot = snapshot();
        let installed = set(&["keda", "keda-http-add-on"]);
        assert_eq!(
            needed_by(&snapshot, "keda", &installed),
            ["keda-http-add-on"]
        );
        assert_eq!(
            needed_by(&snapshot, "keda", &set(&["keda"])),
            Vec::<&str>::new()
        );
        // Needed through its capability.
        let installed = set(&["cert-manager", "cloudnative-pg"]);
        assert_eq!(
            needed_by(&snapshot, "cert-manager", &installed),
            ["cloudnative-pg"]
        );
        // An installed component whose file does not read may need it.
        let mut unread = snapshot;
        let file = unread.components.remove("keda-http-add-on").unwrap();
        unread.problems.insert(file.id, "too new".to_owned());
        assert_eq!(
            needed_by(&unread, "keda", &set(&["keda", "keda-http-add-on"])),
            ["keda-http-add-on"]
        );
    }

    fn chart(written: &str, conditions: &Value) -> HelmChart {
        serde_json::from_value(json!({
            "metadata": {
                "name": "cert-manager",
                "managedFields": [
                    {"manager": "zeabur", "operation": "Apply", "time": written},
                    {"manager": "helm-controller", "operation": "Update", "time": "2030-01-01T00:00:00Z"},
                ],
            },
            "spec": {"chart": "cert-manager"},
            "status": {"jobName": "helm-install-cert-manager", "conditions": conditions},
        }))
        .unwrap()
    }

    fn job(created: &str, conditions: &Value) -> Job {
        serde_json::from_value(json!({
            "metadata": {"name": "helm-install-cert-manager", "creationTimestamp": created},
            "status": {"conditions": conditions},
        }))
        .unwrap()
    }

    fn complete() -> Value {
        json!([
            {"type": "SuccessCriteriaMet", "status": "True"},
            {"type": "Complete", "status": "True"},
        ])
    }

    #[test]
    fn a_chart_is_ready_when_the_job_after_the_last_write_completed() {
        let written = "2026-11-19T10:00:00.400Z";
        let c = chart(written, &json!([]));
        assert_eq!(chart_progress(&c, None), Progress::Waiting);
        // The Job of the write before.
        let old = job("2026-11-19T09:00:00Z", &complete());
        assert_eq!(chart_progress(&c, Some(&old)), Progress::Waiting);
        // Created in the same second as the write.
        let now = job("2026-11-19T10:00:00Z", &complete());
        assert_eq!(chart_progress(&c, Some(&now)), Progress::Ready);
        let running = job("2026-11-19T10:00:01Z", &json!([]));
        assert_eq!(chart_progress(&c, Some(&running)), Progress::Waiting);
    }

    #[test]
    fn a_failed_chart_or_job_is_a_failure() {
        let failed = chart(
            "2026-11-19T10:00:00Z",
            &json!([{"type": "Failed", "status": "True", "message": "chart not found"}]),
        );
        assert_eq!(
            chart_progress(&failed, None),
            Progress::Failed("chart not found".to_owned())
        );

        let c = chart("2026-11-19T10:00:00Z", &json!([]));
        let j = job(
            "2026-11-19T10:00:02Z",
            &json!([{"type": "Failed", "status": "True", "reason": "BackoffLimitExceeded"}]),
        );
        assert!(matches!(chart_progress(&c, Some(&j)), Progress::Failed(_)));
    }

    #[test]
    fn a_failure_of_the_job_before_the_last_write_waits_for_the_next_job() {
        let failed = chart(
            "2026-11-19T10:00:00Z",
            &json!([{"type": "Failed", "status": "True", "message": "the old values"}]),
        );
        let before = job(
            "2026-11-19T09:59:00Z",
            &json!([{"type": "Failed", "status": "True", "reason": "BackoffLimitExceeded"}]),
        );
        assert_eq!(chart_progress(&failed, Some(&before)), Progress::Waiting);
        let after = job(
            "2026-11-19T10:00:01Z",
            &json!([{"type": "Failed", "status": "True", "reason": "BackoffLimitExceeded"}]),
        );
        assert!(matches!(
            chart_progress(&failed, Some(&after)),
            Progress::Failed(_)
        ));
    }

    fn object(v: Value) -> DynamicObject {
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn an_inline_object_is_ready_by_the_kstatus_rule_of_its_kind() {
        let now = Timestamp::from_second(2_000_000_000).unwrap();
        let progress = |group, kind, v: Value| object_progress(group, kind, Some(&object(v)), now);
        assert_eq!(
            object_progress("", "ConfigMap", None, now),
            Progress::Pending
        );
        let plain = json!({"kind": "ConfigMap", "apiVersion": "v1", "metadata": {}});
        let issuer = |status: &str| {
            json!({"metadata": {"name": "letsencrypt", "generation": 1},
                "status": {"conditions": [{"type": "Ready", "status": status}]}})
        };
        let unobserved = json!({"metadata": {"name": "letsencrypt", "generation": 2},
            "status": {"observedGeneration": 1,
                "conditions": [{"type": "Ready", "status": "True"}]}});
        let crd = |conditions: Value| {
            json!({"metadata": {"name": "issuers.cert-manager.io"},
                "spec": {"group": "cert-manager.io", "scope": "Namespaced",
                    "names": {"plural": "issuers", "kind": "Issuer"}, "versions": []},
                "status": {"conditions": conditions}})
        };
        let fresh_deployment = json!({"metadata": {"name": "webhook", "generation": 1},
            "spec": {"replicas": 1, "selector": {}, "template": {}}});
        let cases = [
            ("a ConfigMap", "", "ConfigMap", plain, Progress::Ready),
            (
                "not ready",
                "cert-manager.io",
                "Issuer",
                issuer("False"),
                Progress::Waiting,
            ),
            (
                "ready",
                "cert-manager.io",
                "Issuer",
                issuer("True"),
                Progress::Ready,
            ),
            (
                "an older generation",
                "cert-manager.io",
                "Issuer",
                unobserved,
                Progress::Waiting,
            ),
            (
                "a CRD not established",
                "apiextensions.k8s.io",
                "CustomResourceDefinition",
                crd(json!([])),
                Progress::Waiting,
            ),
            (
                "an established CRD",
                "apiextensions.k8s.io",
                "CustomResourceDefinition",
                crd(json!([{"type": "Established", "status": "True"}])),
                Progress::Ready,
            ),
            (
                "a Deployment with no replica yet",
                "apps",
                "Deployment",
                fresh_deployment,
                Progress::Waiting,
            ),
        ];
        for (name, group, kind, v, expected) in cases {
            assert_eq!(progress(group, kind, v), expected, "{name}");
        }
    }

    #[test]
    fn a_failed_object_says_its_reason_and_condition() {
        let now = Timestamp::from_second(2_000_000_000).unwrap();
        let stalled = object(
            json!({"metadata": {"name": "pg"}, "status": {"conditions": [
            {"type": "Stalled", "status": "True", "reason": "BadSpec",
             "message": "no such storage class"}]}}),
        );
        assert_eq!(
            object_progress("postgresql.cnpg.io", "Cluster", Some(&stalled), now),
            Progress::Failed("Cluster pg: Stalled: BadSpec: no such storage class".to_owned())
        );
        let past_deadline = object(json!({"metadata": {"name": "webhook"},
            "spec": {"selector": {}, "template": {}, "progressDeadlineSeconds": 600},
            "status": {"conditions": [{"type": "Progressing", "status": "False",
                "reason": "ProgressDeadlineExceeded"}]}}));
        assert_eq!(
            object_progress("apps", "Deployment", Some(&past_deadline), now),
            Progress::Failed("Deployment webhook: ProgressDeadlineExceeded".to_owned())
        );
    }

    fn served(group: &str, kind: &str) -> ServedResource {
        let lower = kind.to_ascii_lowercase();
        ServedResource {
            group: group.to_owned(),
            version: if group == "longhorn.io" {
                "v1beta2"
            } else {
                "v1"
            }
            .to_owned(),
            resource: if lower.ends_with('s') {
                format!("{lower}es")
            } else {
                format!("{lower}s")
            },
            kind: kind.to_owned(),
            namespaced: true,
            verbs: Vec::new(),
            other_versions: Vec::new(),
        }
    }

    #[test]
    fn a_health_check_kind_is_found_in_discovery() {
        let all = [
            served("", "Node"),
            served("", "Pod"),
            served("apps", "Deployment"),
            served("longhorn.io", "Node"),
            served("gateway.networking.k8s.io", "GatewayClass"),
        ];
        let found = |api_version: &str, kind: &str| {
            let resource = HealthResource {
                api_version: api_version.to_owned(),
                kind: kind.to_owned(),
                namespace: None,
                name: None,
                selector: None,
            };
            health_resource(&resource, &all).map(|r| r.group.clone())
        };
        assert_eq!(found("apps/v1", "Deployment").as_deref(), Some("apps"));
        assert_eq!(found("v1", "Pod").as_deref(), Some(""));
        assert_eq!(
            found("longhorn.io/v1beta2", "Node").as_deref(),
            Some("longhorn.io")
        );
        assert_eq!(found("v1", "Node").as_deref(), Some(""));
        // The version must be served too.
        assert_eq!(found("apps/v2", "Deployment"), None);
        assert_eq!(found("apiregistration.k8s.io/v1", "APIService"), None);
    }

    #[test]
    fn a_health_check_reads_its_workloads_by_kstatus() {
        let file = &snapshot().components["cert-manager"];
        let check = &file.declaration.health[0];
        let resource = served("apps", "Deployment");
        let now = Timestamp::from_second(2_000_000_000).unwrap();
        assert_eq!(
            check_progress(check, &resource, &[], now),
            Progress::Waiting
        );

        let deployment = |available: i32| {
            object(json!({
                "apiVersion": "apps/v1",
                "kind": "Deployment",
                "metadata": {"name": "cert-manager", "generation": 1},
                "spec": {"replicas": 1, "selector": {}, "template": {}},
                "status": {
                    "observedGeneration": 1,
                    "replicas": 1,
                    "updatedReplicas": 1,
                    "readyReplicas": available,
                    "availableReplicas": available,
                    "conditions": [{"type": "Available", "status": if available > 0 { "True" } else { "False" }}],
                },
            }))
        };
        assert_eq!(
            check_progress(check, &resource, &[deployment(0)], now),
            Progress::Waiting
        );
        assert_eq!(
            check_progress(check, &resource, &[deployment(1)], now),
            Progress::Ready
        );
    }

    #[test]
    fn a_health_check_condition_counts_once_the_generation_is_observed() {
        let check = Health {
            name: "nodes-ready".to_owned(),
            resource: HealthResource {
                api_version: "longhorn.io/v1beta2".to_owned(),
                kind: "Node".to_owned(),
                namespace: Some("longhorn-system".to_owned()),
                name: None,
                selector: None,
            },
            condition: Some("Ready".to_owned()),
            timeout: "60s".to_owned(),
            advice: String::new(),
        };
        let resource = served("longhorn.io", "Node");
        let now = Timestamp::from_second(2_000_000_000).unwrap();
        let node = |observed: i64| {
            object(json!({"metadata": {"name": "n1", "generation": 2},
                "status": {"observedGeneration": observed,
                    "conditions": [{"type": "Ready", "status": "True"}]}}))
        };
        assert_eq!(
            check_progress(&check, &resource, &[node(1)], now),
            Progress::Waiting
        );
        assert_eq!(
            check_progress(&check, &resource, &[node(2)], now),
            Progress::Ready
        );
    }

    #[test]
    fn a_check_timeout_reads_seconds_and_minutes() {
        assert_eq!(timeout_seconds("60s"), 60);
        assert_eq!(timeout_seconds("5m"), 300);
        assert_eq!(timeout_seconds("soon"), 300);
    }

    /// The test snapshot where `from` adds `values` to keda's release.
    fn contributing(snapshot: &mut Snapshot, from: &str, values: &str) {
        let file = snapshot.components.get_mut(from).unwrap();
        file.declaration.contributes.push(Contribution {
            target: ReleaseRef {
                component: "keda".to_owned(),
                release: "keda".to_owned(),
            },
            values: serde_saphyr::from_str(values).unwrap(),
        });
    }

    struct Cluster {
        components: BTreeSet<String>,
        written: BTreeSet<String>,
        packaged: BTreeMap<String, PackagedChart>,
        capabilities: BTreeSet<String>,
    }

    impl Cluster {
        fn new(components: &[&str], written: &[&str]) -> Self {
            Self {
                components: set(components),
                written: set(written),
                packaged: BTreeMap::new(),
                capabilities: set(&["ingress", "certificates"]),
            }
        }

        fn target(&self) -> Target<'_> {
            Target {
                distribution: Some("k3s"),
                platform: "linux/amd64",
                architectures: &NO_RELEASES,
                kube_version: "v1.36.5+k3s1",
                capabilities: &self.capabilities,
                components: &self.components,
                written: &self.written,
                packaged: &self.packaged,
                zeabur_namespace: "zeabur",
            }
        }
    }

    fn values_of(step: &Step) -> Value {
        let content = step
            .objects
            .iter()
            .find_map(|d| d.object.data["spec"]["valuesContent"].as_str())
            .unwrap_or("{}");
        serde_saphyr::from_str(content).unwrap()
    }

    #[test]
    fn a_contributor_without_a_helm_chart_is_refused() {
        let mut snapshot = snapshot();
        contributing(&mut snapshot, "system-upgrade-controller", "a: 1");
        let cluster = Cluster::new(&[], &[]);
        let refusal = install(
            &snapshot,
            "system-upgrade-controller",
            &cluster.target(),
            &manifests(),
            none(),
        )
        .unwrap_err();
        assert!(
            refusal.to_string().contains("has no Helm chart"),
            "{refusal}"
        );
    }

    #[test]
    fn contributions_merge_over_the_release_values_in_id_order() {
        let mut snapshot = snapshot();
        contributing(&mut snapshot, "keda-http-add-on", "a: http\nonly: http");
        contributing(&mut snapshot, "cloudnative-pg", "a: cnpg");
        let cluster = Cluster::new(&[], &["keda-http-add-on", "cloudnative-pg"]);
        let install = install(&snapshot, "keda", &cluster.target(), &manifests(), none()).unwrap();
        let values = values_of(&install.steps[0]);
        // keda-http-add-on comes after cloudnative-pg by id, so its value wins.
        assert_eq!(values["a"], "http");
        assert_eq!(values["only"], "http");
        let own = values_of(
            &steps_of(
                &snapshot.components["keda"],
                "0.7.0",
                &manifests(),
                &Resolved::default(),
                &Contributions::default(),
                "zeabur",
            )
            .unwrap()[0],
        );
        for (key, value) in own.as_object().unwrap() {
            assert_eq!(&values[key], value, "{key}");
        }
    }

    #[test]
    fn a_rewrite_never_names_the_persons_layer_but_moves_an_old_annotation_first() {
        let mut snapshot = snapshot();
        snapshot
            .components
            .get_mut("keda")
            .unwrap()
            .declaration
            .contributes
            .push(Contribution {
                target: ReleaseRef {
                    component: "velero".to_owned(),
                    release: "velero".to_owned(),
                },
                values: map(json!({"added": "keda"})),
            });
        let cluster = Cluster::new(&["velero"], &["velero"]);
        let kept = settings_of(
            "velero",
            &[("velero", velero_layer("old"))],
            &[(CLOUD, "old credentials")],
        );
        let inputs = Inputs {
            kept: &kept,
            ..none()
        };
        let install = install(&snapshot, "keda", &cluster.target(), &manifests(), inputs).unwrap();
        let velero = install.steps.last().unwrap();
        assert_eq!(velero.component, "velero");
        let kinds = |step: &Step| {
            step.objects
                .iter()
                .map(|d| (kind(&d.object).to_owned(), d.field_manager))
                .collect::<Vec<_>>()
        };
        assert_eq!(kinds(velero), [("HelmChart".to_owned(), FIELD_MANAGER)]);
        let values = values_of(velero);
        assert_eq!(values["added"], "keda");
        assert_eq!(
            values["configuration"]["backupStorageLocation"][0].get("bucket"),
            None
        );
        assert!(install.settings.iter().all(|r| r.component != "velero"));

        // A chart that still has the annotation gets its moved layer before the chart.
        let unmigrated = set(&["velero/velero"]);
        let inputs = Inputs {
            kept: &kept,
            unmigrated: &unmigrated,
            ..none()
        };
        let install =
            super::install(&snapshot, "keda", &cluster.target(), &manifests(), inputs).unwrap();
        let velero = install.steps.last().unwrap();
        assert_eq!(
            kinds(velero),
            [
                ("HelmChartConfig".to_owned(), SETTINGS_FIELD_MANAGER),
                ("HelmChart".to_owned(), FIELD_MANAGER)
            ]
        );
        assert_eq!(
            velero.objects[0].object.data["spec"]["values"],
            velero_layer("old")
        );
    }

    #[test]
    fn a_target_installed_with_its_contributor_gets_the_values_after_the_contributor() {
        let install = plan("crowdsec", &["certificates"], &[]).unwrap();
        let steps: Vec<(&str, &str)> = install
            .steps
            .iter()
            .map(|s| (s.component.as_str(), s.release.as_str()))
            .collect();
        let traefik = |s: &Step| s.component == "traefik";
        let first = install.steps.iter().position(traefik).unwrap();
        let last = install.steps.iter().rposition(traefik).unwrap();
        let middleware = install
            .steps
            .iter()
            .position(|s| s.release == "bouncer-middleware")
            .unwrap();
        // Traefik does not use the bouncer before CrowdSec's middleware is there.
        assert!(first < middleware && middleware < last, "{steps:?}");
        assert!(
            values_of(&install.steps[first])["experimental"]["plugins"]
                .get("crowdsec-bouncer")
                .is_none()
        );
        assert!(
            values_of(&install.steps[last])["experimental"]["plugins"]["crowdsec-bouncer"]
                .is_object()
        );
    }

    #[test]
    fn installing_a_contributor_writes_the_chart_zeabur_installed_again() {
        let mut snapshot = snapshot();
        contributing(&mut snapshot, "keda-http-add-on", "a: http");
        let cluster = Cluster::new(&["keda"], &["keda"]);
        let install = install(
            &snapshot,
            "keda-http-add-on",
            &cluster.target(),
            &manifests(),
            none(),
        )
        .unwrap();
        let steps: Vec<(&str, &str)> = install
            .steps
            .iter()
            .map(|s| (s.component.as_str(), s.release.as_str()))
            .collect();
        // keda-http-add-on needs keda, so keda comes first without the value, and is written
        // again with it once the add-on's objects are there.
        assert_eq!(
            steps,
            [
                ("keda", "keda"),
                ("keda-http-add-on", "http-add-on"),
                ("keda", "keda")
            ]
        );
        assert!(values_of(&install.steps[0]).get("a").is_none());
        assert_eq!(values_of(&install.steps[2])["a"], "http");

        // cloudnative-pg does not need keda: its own steps, then keda's chart again.
        contributing(&mut snapshot, "cloudnative-pg", "b: cnpg");
        let install = super::install(
            &snapshot,
            "cloudnative-pg",
            &cluster.target(),
            &manifests(),
            none(),
        )
        .unwrap();
        let last = install.steps.last().unwrap();
        assert_eq!(
            (last.component.as_str(), last.release.as_str()),
            ("keda", "keda")
        );
        assert_eq!(last.objects.len(), 1);
        assert_eq!(kind(&last.objects[0].object), HelmChart::KIND);
        assert_eq!(values_of(last)["b"], "cnpg");
    }

    #[test]
    fn a_packaged_target_of_the_same_major_gets_merged_values() {
        let mut snapshot = snapshot();
        contributing(
            &mut snapshot,
            "cloudnative-pg",
            "resources: {operator: {requests: {cpu: 30m}}}",
        );
        let mut cluster = Cluster::new(&["keda"], &[]);
        cluster.packaged.insert(
            "keda".to_owned(),
            PackagedChart::new("rke2-keda".to_owned(), Some("100.21.101+up2.21.1")),
        );
        let install = install(
            &snapshot,
            "cloudnative-pg",
            &cluster.target(),
            &manifests(),
            none(),
        )
        .unwrap();
        let last = install.steps.last().unwrap();
        let config: HelmChartConfig = last.objects[0].object.clone().try_parse().unwrap();
        assert_eq!(config.metadata.name.as_deref(), Some("rke2-keda"));
        assert_eq!(config.metadata.namespace.as_deref(), Some(CHART_NAMESPACE));
        assert_eq!(label(&last.objects[0].object, COMPONENT), Some("keda"));
        assert_eq!(
            label(&last.objects[0].object, MANAGED_BY),
            Some(MANAGED_BY_ZEABUR)
        );
        let values = values_of(last);
        assert_eq!(
            values["image"]["keda"]["repository"],
            "ghcr.io/kedacore/keda"
        );
        let requests = &values["resources"]["operator"]["requests"];
        assert_eq!(requests["memory"], "64Mi");
        assert_eq!(requests["cpu"], "30m");
        // Zeabur's write never names the person's layer.
        assert_eq!(config.spec.values, None);
        assert_eq!(last.objects[0].field_manager, FIELD_MANAGER);
    }

    #[test]
    fn a_packaged_target_gets_its_prerequisites_before_its_config() {
        let mut snapshot = snapshot();
        snapshot
            .components
            .get_mut("cert-manager")
            .unwrap()
            .declaration
            .contributes
            .push(Contribution {
                target: ReleaseRef {
                    component: "traefik".to_owned(),
                    release: "traefik".to_owned(),
                },
                values: serde_saphyr::from_str("accessLog: {enabled: true}").unwrap(),
            });
        let mut cluster = Cluster::new(&["traefik", "cert-manager"], &["cert-manager"]);
        cluster.packaged.insert(
            "traefik".to_owned(),
            PackagedChart::new("traefik".to_owned(), Some("43.0.0")),
        );
        let install = install(
            &snapshot,
            "cert-manager",
            &cluster.target(),
            &manifests(),
            none(),
        )
        .unwrap();
        let steps: Vec<_> = install
            .steps
            .iter()
            .filter(|s| s.component == "traefik")
            .collect();
        let [prerequisite, config] = steps.as_slice() else {
            panic!("expected Traefik's prerequisite and config");
        };
        assert_eq!(prerequisite.release, "gateway-api-crds");
        assert_eq!(
            prerequisite.skip_if_present,
            ["httproutes.gateway.networking.k8s.io"]
        );
        let crd = &prerequisite.objects[0].object;
        assert_eq!(kind(crd), "CustomResourceDefinition");
        assert_eq!(label(crd, COMPONENT), Some("traefik"));
        assert_eq!(kind(&config.objects[0].object), HelmChartConfig::KIND);
        assert_eq!(values_of(config)["gatewayClass"]["enabled"], true);

        let steps = without(
            &snapshot,
            "cert-manager",
            &cluster.target(),
            &Manifests::new(),
            none(),
        )
        .unwrap();
        let [config] = steps.as_slice() else {
            panic!("expected only Traefik's empty config");
        };
        let config: HelmChartConfig = config.objects[0].object.clone().try_parse().unwrap();
        assert_eq!(config.spec.values_content.as_deref(), Some(""));
    }

    #[test]
    fn a_packaged_target_with_a_different_or_unknown_major_refuses_contributions() {
        let mut snapshot = snapshot();
        contributing(&mut snapshot, "cloudnative-pg", "b: cnpg");
        let mut cluster = Cluster::new(&["keda"], &[]);
        for (version, expected) in [
            (Some("2.20.101+up1.20.1"), "1.20.1"),
            (Some("invalid"), "invalid"),
            (None, "unknown"),
        ] {
            cluster.packaged.insert(
                "keda".to_owned(),
                PackagedChart::new("rke2-keda".to_owned(), version),
            );
            let refusal = install(
                &snapshot,
                "cloudnative-pg",
                &cluster.target(),
                &manifests(),
                none(),
            )
            .unwrap_err();
            assert!(
                matches!(&refusal, Refusal::PackagedChartVersion { component, packaged, catalog }
                    if component == "keda" && packaged == expected && catalog == "2.21.1"),
                "{refusal}"
            );
        }
    }

    #[test]
    fn removing_the_last_contributor_clears_a_packaged_targets_values() {
        let mut snapshot = snapshot();
        contributing(&mut snapshot, "cloudnative-pg", "b: cnpg");
        let mut cluster = Cluster::new(&["keda", "cloudnative-pg"], &["cloudnative-pg"]);
        cluster.packaged.insert(
            "keda".to_owned(),
            PackagedChart::new("rke2-keda".to_owned(), None),
        );
        let without = without(
            &snapshot,
            "cloudnative-pg",
            &cluster.target(),
            &Manifests::new(),
            none(),
        )
        .unwrap();
        let config: HelmChartConfig = without[0].objects[0].object.clone().try_parse().unwrap();
        // An empty config stays, so the removal waits for the chart without the values.
        assert_eq!(config.spec.values_content.as_deref(), Some(""));
    }

    #[test]
    fn a_contribution_to_a_component_not_installed_waits() {
        let mut snapshot = snapshot();
        contributing(&mut snapshot, "cloudnative-pg", "b: cnpg");
        let cluster = Cluster::new(&[], &[]);
        let install = install(
            &snapshot,
            "cloudnative-pg",
            &cluster.target(),
            &manifests(),
            none(),
        )
        .unwrap();
        assert!(install.steps.iter().all(|s| s.component != "keda"));
        assert!(
            install
                .warnings
                .iter()
                .all(|w| !matches!(w, Warning::Unchanged { .. }))
        );

        // Installing keda later picks it up.
        let cluster = Cluster::new(&["cloudnative-pg"], &["cloudnative-pg"]);
        let install =
            super::install(&snapshot, "keda", &cluster.target(), &manifests(), none()).unwrap();
        assert_eq!(values_of(&install.steps[0])["b"], "cnpg");
    }

    #[test]
    fn a_target_another_tool_installed_is_left_with_a_warning() {
        let mut snapshot = snapshot();
        contributing(&mut snapshot, "cloudnative-pg", "b: cnpg");
        let cluster = Cluster::new(&["keda"], &[]);
        let install = install(
            &snapshot,
            "cloudnative-pg",
            &cluster.target(),
            &manifests(),
            none(),
        )
        .unwrap();
        assert!(install.steps.iter().all(|s| s.component != "keda"));
        assert!(install.warnings.contains(&Warning::Unchanged {
            component: "keda".to_owned(),
            values: "b: cnpg\n".to_owned(),
        }));
    }

    #[test]
    fn removing_a_contributor_writes_its_target_without_it() {
        let mut snapshot = snapshot();
        contributing(&mut snapshot, "cloudnative-pg", "b: cnpg");
        contributing(&mut snapshot, "keda-http-add-on", "a: http");
        let cluster = Cluster::new(
            &["keda", "keda-http-add-on", "cloudnative-pg"],
            &["keda", "keda-http-add-on", "cloudnative-pg"],
        );
        let steps = without(
            &snapshot,
            "cloudnative-pg",
            &cluster.target(),
            &Manifests::new(),
            none(),
        )
        .unwrap();
        assert_eq!(steps.len(), 1);
        assert_eq!(kind(&steps[0].objects[0].object), HelmChart::KIND);
        let values = values_of(&steps[0]);
        assert_eq!(values["a"], "http");
        assert!(values.get("b").is_none());
    }

    /// Installs cert-manager, listed for amd64 only, on nodes of `nodes`.
    fn on_nodes(nodes: &[&str]) -> Result<Install, Refusal> {
        let mut snapshot = snapshot();
        if let Some(file) = snapshot.components.get_mut("cert-manager") {
            file.declaration.architectures = vec![Architecture::Amd64];
        }
        let (empty, packaged) = (BTreeSet::new(), BTreeMap::new());
        let nodes: BTreeSet<String> = nodes.iter().map(|&n| n.to_owned()).collect();
        let target = Target {
            architectures: &nodes,
            ..bare(&empty, &packaged)
        };
        install(&snapshot, "cert-manager", &target, &manifests(), none())
    }

    #[test]
    fn a_component_for_other_architectures_is_refused_and_for_some_is_a_warning() {
        let refused = on_nodes(&["arm64"]).unwrap_err();
        assert!(
            matches!(&refused, Refusal::NotHere { place, .. } if place == "nodes of arm64: it runs on amd64 nodes only"),
            "{refused:?}"
        );
        let install = on_nodes(&["amd64", "arm64"]).unwrap();
        assert!(install.warnings.contains(&Warning::SomeNodes {
            component: "cert-manager".to_owned(),
            others: vec!["arm64".to_owned()],
            selected: false,
        }));
        let install = on_nodes(&["amd64"]).unwrap();
        assert!(
            !install
                .warnings
                .iter()
                .any(|w| matches!(w, Warning::SomeNodes { .. })),
            "{:?}",
            install.warnings
        );
    }

    #[test]
    fn values_select_an_architecture_when_every_pod_spec_names_the_label() {
        let selector = json!({"kubernetes.io/arch": "amd64"});
        assert!(selects_architecture(&json!({"nodeSelector": selector})));
        assert!(selects_architecture(
            &json!({"webhook": {"nodeSelector": selector}})
        ));
        assert!(!selects_architecture(
            &json!({"nodeSelector": {"kubernetes.io/os": "linux"}})
        ));
        let pod = |spec: Value| json!({"spec": {"template": {"spec": spec}}});
        let affinity = json!({"nodeAffinity": {"requiredDuringSchedulingIgnoredDuringExecution":
            {"nodeSelectorTerms": [{"matchExpressions": [{"key": "kubernetes.io/arch",
                "operator": "In", "values": ["amd64"]}]}]}}});
        assert!(selects_architecture(&pod(
            json!({"containers": [], "nodeSelector": selector})
        )));
        assert!(selects_architecture(&pod(
            json!({"containers": [], "affinity": affinity})
        )));
        let both = json!([
            pod(json!({"containers": [], "nodeSelector": selector})),
            pod(json!({"containers": []})),
        ]);
        assert!(!selects_architecture(&both));
        assert_eq!(
            other_architectures(
                ["amd64"],
                &BTreeSet::from(["amd64".to_owned(), "arm64".to_owned()])
            ),
            ["arm64"]
        );
        assert_eq!(
            other_architectures([], &BTreeSet::from(["arm64".to_owned()])),
            Vec::<String>::new()
        );
    }
}
