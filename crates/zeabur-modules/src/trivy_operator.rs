//! Trivy Operator: the known vulnerabilities and exposed secrets in the images that services run
//! [trivy-operator].
//!
//! The operator writes one report of each kind per container, in the workload's namespace. The
//! report's controller is the workload, or the `ReplicaSet` for a Deployment [trivy-builder]. The
//! reports of an earlier `ReplicaSet` stay until they expire, so [`current_replica_sets`] tells the
//! Deployment's newest one from the others.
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

use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use k8s_openapi::jiff::Timestamp;
use serde::Serialize;
use utoipa::ToSchema;
use zeabur_graph::controller_of;
use zeabur_model::table::{RowController, Table, TableRow};
use zeabur_model::{WorkloadKind, WorkloadRef};

use self::crd::{ExposedSecretReport, Severity, VulnerabilityReport};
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

/// Where a report table has each count.
struct Columns {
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

/// The `ReplicaSet` each Deployment uses now, by namespace and name.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CurrentReplicaSets(BTreeMap<(String, String), String>);

/// The newest of each Deployment's `replica_sets`: the one with the highest revision.
#[must_use]
pub fn current_replica_sets(replica_sets: &[ObjectMeta]) -> CurrentReplicaSets {
    let mut newest: BTreeMap<(&str, &str), (i64, &str)> = BTreeMap::new();
    for replica_set in replica_sets {
        let (Some(namespace), Some(name)) = (&replica_set.namespace, &replica_set.name) else {
            continue;
        };
        let Some(deployment) =
            controller_of(replica_set).filter(|owner| owner.kind == "Deployment")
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
    CurrentReplicaSets(
        newest
            .into_iter()
            .map(|((namespace, deployment), (_, name))| {
                (
                    (namespace.to_owned(), name.to_owned()),
                    deployment.to_owned(),
                )
            })
            .collect(),
    )
}

impl CurrentReplicaSets {
    /// The workload that `controller` in `namespace` runs for now; `None` for an earlier
    /// `ReplicaSet`, and for a kind that is no service.
    #[must_use]
    pub fn workload(&self, namespace: &str, controller: &RowController) -> Option<WorkloadRef> {
        if controller.kind == "ReplicaSet" {
            let key = (namespace.to_owned(), controller.name.clone());
            return Some(WorkloadRef {
                kind: WorkloadKind::Deployment,
                name: self.0.get(&key)?.clone(),
            });
        }
        Some(WorkloadRef {
            kind: WorkloadKind::parse(&controller.kind)?,
            name: controller.name.clone(),
        })
    }
}

/// The workloads `current` or their own controller runs whose images `vulnerabilities` has a report
/// of, and when the newest one was written.
#[must_use]
pub fn scanned(
    vulnerabilities: &Table,
    current: &CurrentReplicaSets,
) -> (usize, Option<Timestamp>) {
    let mut workloads = BTreeSet::new();
    let mut at = None;
    for row in &vulnerabilities.rows {
        if let (Some(namespace), Some(controller)) = (&row.namespace, &row.controller)
            && let Some(workload) = current.workload(namespace, controller)
        {
            workloads.insert((namespace, workload));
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
    current: &CurrentReplicaSets,
) -> Vec<WorkloadFindings> {
    let mut found: BTreeMap<(String, WorkloadRef), (Counts, Counts)> = BTreeMap::new();
    let mut add = |table: &Table, to: fn(&mut (Counts, Counts)) -> &mut Counts| {
        let columns = Columns::of(table);
        for row in &table.rows {
            let counts = Counts::of(&columns, row);
            let (Some(namespace), Some(controller)) = (&row.namespace, &row.controller) else {
                continue;
            };
            if counts == Counts::default() {
                continue;
            }
            if let Some(workload) = current.workload(namespace, controller) {
                to(found.entry((namespace.clone(), workload)).or_default()).add(counts);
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
pub fn reports_of(
    table: &Table,
    workload: &WorkloadRef,
    current: &CurrentReplicaSets,
) -> Vec<String> {
    table
        .rows
        .iter()
        .filter(|row| {
            row.namespace
                .as_deref()
                .zip(row.controller.as_ref())
                .and_then(|(namespace, controller)| current.workload(namespace, controller))
                .is_some_and(|of| of == *workload)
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
