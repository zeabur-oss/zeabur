//! Trivy Operator: the known vulnerabilities and exposed secrets in the images that services run
//! [trivy-operator].
//!
//! The operator writes one report of each kind per container, in the workload's namespace. The
//! report's controller is the workload, or the `ReplicaSet` for a Deployment [trivy-builder]. The
//! reports of an earlier `ReplicaSet` stay until they expire, and those of any other workload stay
//! after a new image until its scan ends. [`Current`] tells which ones still count.
//!
//! A report holds up to hundreds of findings. The CRDs print the counts by severity as columns, so
//! [`by_workload`] reads the Table rendering and no report.
//!
//! The chart lets everyone who may view a namespace read its reports. Zeabur reads as the person.
//!
//! The fields read are in [`crd`].
//!
//! [trivy-operator]: https://aquasecurity.github.io/trivy-operator/
//! [trivy-builder]: https://github.com/aquasecurity/trivy-operator/blob/v0.37.0/pkg/vulnerabilityreport/builder.go

pub mod crd;

use std::collections::{BTreeMap, BTreeSet};

use k8s_openapi::Resource as _;
use k8s_openapi::api::apps::v1::{Deployment, ReplicaSet};
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use k8s_openapi::jiff::Timestamp;
use serde::Serialize;
use utoipa::ToSchema;
use zeabur_graph::controller_of;
use zeabur_model::image::{self, Reference, registry_name};
use zeabur_model::kernel::object::owned_by;
use zeabur_model::table::{Table, TableRow};
use zeabur_model::{WorkloadKind, WorkloadRef};

use self::crd::{Artifact, ExposedSecretReport, Registry, Severity, VulnerabilityReport};
use crate::{Module, Read};

/// The module.
pub static MODULE: Module = Module {
    id: "trivy-operator",
    component: Some("trivy-operator"),
    capability: "vulnerability-scanning",
    reads: &[VULNERABILITY_REPORTS, EXPOSED_SECRET_REPORTS, REPLICA_SETS],
    http: &[],
};

/// `aquasecurity.github.io/v1alpha1` `VulnerabilityReport`.
pub const VULNERABILITY_REPORTS: Read = Read {
    group: "aquasecurity.github.io",
    version: "v1alpha1",
    resource: "vulnerabilityreports",
    kind: "VulnerabilityReport",
};

/// `aquasecurity.github.io/v1alpha1` `ExposedSecretReport`.
pub const EXPOSED_SECRET_REPORTS: Read = Read {
    group: "aquasecurity.github.io",
    version: "v1alpha1",
    resource: "exposedsecretreports",
    kind: "ExposedSecretReport",
};

/// `apps/v1` `ReplicaSet`: which one is a Deployment's newest.
pub const REPLICA_SETS: Read = Read {
    group: "apps",
    version: "v1",
    resource: "replicasets",
    kind: "ReplicaSet",
};

/// The label of a report that names its container.
pub const CONTAINER: &str = "trivy-operator.container.name";

/// The annotation that numbers a Deployment's ReplicaSets.
const REVISION: &str = "deployment.kubernetes.io/revision";

/// How many findings of each severity, compared by the most serious one first.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = TrivyCounts)]
pub struct Counts {
    /// Critical.
    pub critical: u32,
    /// High.
    pub high: u32,
    /// Medium.
    pub medium: u32,
    /// Low.
    pub low: u32,
    /// Without a severity.
    pub unknown: u32,
}

impl Counts {
    /// The counts in `row` of a report table with these `columns`.
    fn of(columns: &Columns, row: &TableRow) -> Self {
        let count = |column: Option<usize>| {
            column
                .and_then(|i| row.cells.get(i)?.as_deref()?.parse().ok())
                .unwrap_or_default()
        };
        Self {
            critical: count(columns.critical),
            high: count(columns.high),
            medium: count(columns.medium),
            low: count(columns.low),
            unknown: count(columns.unknown),
        }
    }

    /// Adds the counts of `other`.
    pub const fn add(&mut self, other: Self) {
        self.critical += other.critical;
        self.high += other.high;
        self.medium += other.medium;
        self.low += other.low;
        self.unknown += other.unknown;
    }
}

/// Where a report table has the image and each count.
struct Columns {
    repository: Option<usize>,
    tag: Option<usize>,
    critical: Option<usize>,
    high: Option<usize>,
    medium: Option<usize>,
    low: Option<usize>,
    unknown: Option<usize>,
}

impl Columns {
    fn of(table: &Table) -> Self {
        let named = |name: &str| table.column_definitions.iter().position(|c| c.name == name);
        Self {
            repository: named("Repository"),
            tag: named("Tag"),
            critical: named("Critical"),
            high: named("High"),
            medium: named("Medium"),
            low: named("Low"),
            unknown: named("Unknown"),
        }
    }
}

/// What the images of one workload hold.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = TrivyWorkload)]
pub struct WorkloadFindings {
    /// Its project.
    pub namespace: String,
    /// The workload.
    pub workload: WorkloadRef,
    /// Known vulnerabilities.
    pub vulnerabilities: Counts,
    /// Exposed secrets.
    pub secrets: Counts,
}

/// The image a report is about, as the report names it [trivy-image].
///
/// [trivy-image]: https://github.com/aquasecurity/trivy-operator/blob/v0.37.0/pkg/plugins/trivy/plugin.go
#[derive(Debug, Clone, Copy)]
pub struct ScannedImage<'a> {
    /// The registry's host; `None` when it is not known.
    registry: Option<&'a str>,
    repository: &'a str,
    /// Empty for an image by digest alone.
    tag: &'a str,
    /// `None` when it is not known.
    digest: Option<&'a str>,
}

impl<'a> ScannedImage<'a> {
    /// The image of a whole report.
    #[must_use]
    pub fn of(registry: &'a Registry, artifact: &'a Artifact) -> Self {
        Self {
            registry: registry.server.as_deref(),
            repository: &artifact.repository,
            tag: &artifact.tag,
            digest: artifact.digest.as_deref(),
        }
    }

    /// The image of a report's `row`, which has no registry and no digest; `None` when the table
    /// does not name it.
    fn in_row(columns: &Columns, row: &'a TableRow) -> Option<Self> {
        let cell =
            |column: Option<usize>| Some(row.cells.get(column?)?.as_deref().unwrap_or_default());
        Some(Self {
            registry: None,
            repository: cell(columns.repository)?,
            tag: cell(columns.tag)?,
            digest: None,
        })
    }

    /// Whether this is the image that a container names `image`.
    #[must_use]
    pub fn is(&self, image: &str) -> bool {
        let Some(named) = Reference::parse(image) else {
            return false;
        };
        let registry = self.registry.map(registry_name);
        if registry.is_some_and(|registry| registry != registry_name(&named.registry))
            || self.repository != named.repository
        {
            return false;
        }
        let (_, tag, digest) = image::split(image.trim());
        match (digest, self.digest) {
            (Some(digest), Some(scanned)) => scanned == digest,
            // The operator leaves the name before the tag of a short name with a digest.
            (Some(_), None) => {
                self.tag == tag.unwrap_or_default()
                    || image.trim().split('@').next() == Some(self.tag)
            }
            (None, _) => Some(self.tag) == named.tag.as_deref(),
        }
    }
}

/// What the workloads run now, to tell their reports from those of earlier images.
///
/// A new `ReplicaSet` has reports of its own. The reports of another workload keep their names:
/// after a new image they are about the old one until the next scan ends.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Current {
    /// The Deployment of each newest `ReplicaSet`, by namespace and the `ReplicaSet`'s name.
    replica_sets: BTreeMap<(String, String), String>,
    /// The images of each workload, by namespace.
    images: BTreeMap<(String, WorkloadRef), Vec<String>>,
}

impl Current {
    /// The newest of each Deployment's `replica_sets`, the one with the highest revision, and the
    /// `images` of the other workloads. Every report of a workload without images here counts.
    #[must_use]
    pub fn new(
        replica_sets: &[ObjectMeta],
        images: BTreeMap<(String, WorkloadRef), Vec<String>>,
    ) -> Self {
        let mut newest: BTreeMap<(&str, &str), (i64, &str)> = BTreeMap::new();
        for replica_set in replica_sets {
            let (Some(namespace), Some(name)) = (&replica_set.namespace, &replica_set.name) else {
                continue;
            };
            let Some(deployment) =
                controller_of(replica_set).filter(|owner| owned_by::<Deployment>(owner))
            else {
                continue;
            };
            let revision = replica_set
                .annotations
                .as_ref()
                .and_then(|annotations| annotations.get(REVISION)?.parse().ok())
                .unwrap_or_default();
            let entry = newest
                .entry((namespace, &deployment.name))
                .or_insert((revision, name));
            if revision > entry.0 {
                *entry = (revision, name);
            }
        }
        let replica_sets = newest
            .into_iter()
            .map(|((namespace, deployment), (_, name))| {
                (
                    (namespace.to_owned(), name.to_owned()),
                    deployment.to_owned(),
                )
            })
            .collect();
        Self {
            replica_sets,
            images,
        }
    }

    /// The namespace and the workload that the report in `row` is about; `None` for one of an
    /// earlier image, and for a kind that is no service.
    fn reported(&self, columns: &Columns, row: &TableRow) -> Option<(String, WorkloadRef)> {
        let namespace = row.namespace.clone()?;
        let controller = row.controller.as_ref()?;
        if (controller.group.as_str(), controller.kind.as_str())
            == (ReplicaSet::GROUP, ReplicaSet::KIND)
        {
            let key = (namespace, controller.name.clone());
            let name = self.replica_sets.get(&key)?.clone();
            let kind = WorkloadKind::Deployment;
            return Some((key.0, WorkloadRef { kind, name }));
        }
        let workload = WorkloadRef {
            kind: WorkloadKind::of(&controller.group, &controller.kind)?,
            name: controller.name.clone(),
        };
        let key = (namespace, workload);
        let earlier = self
            .images
            .get(&key)
            .zip(ScannedImage::in_row(columns, row))
            .is_some_and(|(images, scanned)| !images.iter().any(|image| scanned.is(image)));
        (!earlier).then_some(key)
    }
}

/// How many workloads have a report of an image they run now in `vulnerabilities`, and when the
/// newest one was written.
#[must_use]
pub fn scanned(vulnerabilities: &Table, current: &Current) -> (usize, Option<Timestamp>) {
    let columns = Columns::of(vulnerabilities);
    let mut workloads = BTreeSet::new();
    let mut at = None;
    for row in &vulnerabilities.rows {
        if let Some(workload) = current.reported(&columns, row) {
            workloads.insert(workload);
            at = at.max(row.written_at);
        }
    }
    (workloads.len(), at)
}

/// The workloads with a finding, from the tables of both report kinds.
#[must_use]
pub fn by_workload(
    vulnerabilities: &Table,
    secrets: &Table,
    current: &Current,
) -> Vec<WorkloadFindings> {
    let mut found: BTreeMap<(String, WorkloadRef), (Counts, Counts)> = BTreeMap::new();
    let mut add = |table: &Table, to: fn(&mut (Counts, Counts)) -> &mut Counts| {
        let columns = Columns::of(table);
        for row in &table.rows {
            let counts = Counts::of(&columns, row);
            if counts == Counts::default() {
                continue;
            }
            if let Some(workload) = current.reported(&columns, row) {
                to(found.entry(workload).or_default()).add(counts);
            }
        }
    };
    add(vulnerabilities, |(vulnerabilities, _)| vulnerabilities);
    add(secrets, |(_, secrets)| secrets);
    found
        .into_iter()
        .map(
            |((namespace, workload), (vulnerabilities, secrets))| WorkloadFindings {
                namespace,
                workload,
                vulnerabilities,
                secrets,
            },
        )
        .collect()
}

/// The names of `workload`'s reports in `table`, the table of one namespace.
#[must_use]
pub fn reports_of(table: &Table, workload: &WorkloadRef, current: &Current) -> Vec<String> {
    let columns = Columns::of(table);
    table
        .rows
        .iter()
        .filter(|row| {
            current
                .reported(&columns, row)
                .is_some_and(|(_, of)| of == *workload)
        })
        .map(|row| row.name.clone())
        .collect()
}

/// A known vulnerability of a package in a service's image.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = TrivyVulnerability)]
pub struct Vulnerability {
    /// How serious it is.
    pub severity: Severity,
    /// Its number (`CVE-2026-1234`).
    pub id: String,
    /// The package.
    pub package: String,
    /// The package's version in the image.
    pub installed_version: String,
    /// The versions that have the fix; absent while there is none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fixed_version: Option<String>,
    /// What it is about, in the advisory's words.
    pub title: String,
    /// The advisory; an `https` address.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    /// The container whose image has it.
    pub container: String,
}

/// A password, key or token in a file of a service's image.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = TrivySecret)]
pub struct Secret {
    /// How serious it is.
    pub severity: Severity,
    /// What it is (`AWS Access Key ID`).
    pub title: String,
    /// The file in the image.
    pub file: String,
    /// The container whose image has it.
    pub container: String,
}

/// When `report` was made, and its findings; a package that is in the image twice counts once.
#[must_use]
pub fn vulnerabilities(
    container: &str,
    VulnerabilityReport { report }: VulnerabilityReport,
) -> (Timestamp, BTreeSet<Vulnerability>) {
    let found = report.vulnerabilities.into_iter().map(|v| Vulnerability {
        severity: v.severity,
        id: v.vulnerability_id,
        package: v.resource,
        installed_version: v.installed_version,
        fixed_version: Some(v.fixed_version).filter(|version| !version.is_empty()),
        title: v.title,
        link: v.primary_link.filter(|link| link.starts_with("https://")),
        container: container.to_owned(),
    });
    (report.update_timestamp, found.collect())
}

/// The findings of `report`.
#[must_use]
pub fn secrets(
    container: &str,
    ExposedSecretReport { report }: ExposedSecretReport,
) -> BTreeSet<Secret> {
    report
        .secrets
        .into_iter()
        .map(|s| Secret {
            severity: s.severity,
            title: s.title,
            file: s.target,
            container: container.to_owned(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const NEW: &str = "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const OLD: &str = "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

    /// What the operator writes for each name.
    #[test]
    fn a_report_is_of_the_image_that_its_container_names() {
        let is = |(server, repository, tag, digest): (&str, &str, &str, &str), image: &str| {
            let registry = Registry {
                server: Some(server.to_owned()),
            };
            let artifact = Artifact {
                repository: repository.to_owned(),
                tag: tag.to_owned(),
                digest: Some(digest.to_owned()),
            };
            ScannedImage::of(&registry, &artifact).is(image)
        };
        let alpine = ("index.docker.io", "library/alpine", "3.17.0", OLD);
        assert!(is(alpine, "alpine:3.17.0"));
        assert!(is(alpine, "docker.io/library/alpine:3.17.0"));
        assert!(!is(alpine, "registry-1.docker.io/alpine:3.17.0"));
        assert!(is(
            ("registry-1.docker.io", "alpine", "3.17.0", OLD),
            "registry-1.docker.io/alpine:3.17.0"
        ));
        assert!(!is(alpine, "alpine:3.17.10"));
        assert!(!is(alpine, "alpine"));
        assert!(!is(alpine, "busybox:3.17.0"));
        assert!(!is(alpine, "ghcr.io/library/alpine:3.17.0"));
        assert!(!is(alpine, ""));

        let latest = ("index.docker.io", "acme/web", "latest", OLD);
        assert!(is(latest, "acme/web"));

        let port = ("registry.local:5000", "web", "1", OLD);
        assert!(is(port, "registry.local:5000/web:1"));
        assert!(!is(port, "registry.local:5001/web:1"));

        let pinned = ("index.docker.io", "library/alpine", "alpine:3.17.0", OLD);
        assert!(is(pinned, &format!("alpine:3.17.0@{OLD}")));
        assert!(!is(pinned, &format!("alpine:3.17.0@{NEW}")));
    }

    #[test]
    fn a_row_has_only_the_repository_and_the_tag() {
        let is = |repository: &str, tag: &str, image: &str| {
            let scanned = ScannedImage {
                registry: None,
                repository,
                tag,
                digest: None,
            };
            scanned.is(image)
        };
        assert!(is("library/alpine", "3.17.0", "alpine:3.17.0"));
        assert!(!is("library/alpine", "3.17.0", "alpine:3.17.10"));
        let pinned = |name: &str| format!("{name}@{NEW}");
        assert!(is("library/alpine", "alpine:3", &pinned("alpine:3")));
        assert!(is("acme/web", "2", &pinned("ghcr.io/acme/web:2")));
        assert!(!is("acme/web", "1", &pinned("ghcr.io/acme/web:2")));
        assert!(is("acme/web", "", &pinned("ghcr.io/acme/web")));
    }
}
