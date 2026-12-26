//! The services of the whole cluster with a finding: `GET /cluster/security`.
//!
//! It joins what Trivy Operator found in the images ([`crate::vulnerabilities`]) with what Falco
//! saw at run time ([`crate::alerts`]). Both are read as the person, across all namespaces, and
//! either can be missing or refused: `scans` and `alerts` say so, and the findings of the other
//! still show. The counts come from the Table rendering, so no report of an image is read whole.

use std::cmp::Reverse;
use std::collections::BTreeMap;

use axum::extract::State;
use serde::Serialize;
use utoipa::ToSchema;
use zeabur_core::problem::Status;
use zeabur_kube::Cluster;
use zeabur_kube::k8s_openapi::jiff::Timestamp;
use zeabur_model::WorkloadRef;
use zeabur_modules::falco::{self, Severity};
use zeabur_modules::trivy_operator::{self as trivy, Counts};

use crate::error::{ApiError, Problems};
use crate::extract::Json;
use crate::handlers::Person;
use crate::vulnerabilities::Reports;
use crate::{AppState, alerts};

/// The services with a finding, and how far each source could be read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ClusterSecurity {
    /// The most serious first.
    pub items: Vec<ServiceFindings>,
    /// The scans of the images.
    pub scans: ImageScans,
    /// The alerts of what runs.
    pub alerts: AlertReports,
}

/// What was found in one service.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ServiceFindings {
    /// Its project.
    pub namespace: String,
    /// The service; absent for a pod of no service.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workload: Option<WorkloadRef>,
    /// The pod, when it is of no service.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pod: Option<String>,
    /// Known vulnerabilities.
    pub vulnerabilities: Counts,
    /// Exposed secrets.
    pub secrets: Counts,
    /// What Falco saw it do; absent for nothing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub alerts: Option<AlertCount>,
}

/// How many different alerts, and how serious the worst is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AlertCount {
    /// How many; one that repeats counts once.
    pub count: u32,
    /// Whether one is of the last 7 days.
    pub recent: bool,
    /// The most serious one's: of the last 7 days when there are such.
    pub severity: Severity,
}

/// How far the scans of the images could be read.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ImageScans {
    /// Why nothing could be read: `404 NotFound` when the reports are not served, the refusal when
    /// the person may not read them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<Status>,
    /// What could not be read, so its findings are not known.
    pub errors: Vec<Status>,
    /// The services whose images were scanned.
    pub services: usize,
    /// When the newest report was written; absent before the first.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scanned_at: Option<Timestamp>,
}

/// How far the alerts could be read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AlertReports {
    /// Why nothing could be read, as in `ImageScans`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<Status>,
    /// What could not be read, so its alerts, or the services they are of, are not known.
    pub errors: Vec<Status>,
}

type Found = BTreeMap<(String, Result<WorkloadRef, String>), ServiceFindings>;

/// The findings in `found` of a service, or of the pod of no service.
fn entry(
    found: &mut Found,
    namespace: String,
    of: Result<WorkloadRef, String>,
) -> &mut ServiceFindings {
    found
        .entry((namespace.clone(), of.clone()))
        .or_insert_with(|| ServiceFindings {
            namespace,
            workload: of.as_ref().ok().cloned(),
            pod: of.err(),
            vulnerabilities: Counts::default(),
            secrets: Counts::default(),
            alerts: None,
        })
}

async fn scans(cluster: &dyn Cluster, found: &mut Found) -> Result<ImageScans, ApiError> {
    let reports = match Reports::read(cluster, None).await? {
        Ok(reports) => reports,
        Err(status) => {
            return Ok(ImageScans {
                error: Some(status),
                ..ImageScans::default()
            });
        }
    };
    for of in trivy::by_workload(&reports.vulnerabilities, &reports.secrets, &reports.current) {
        let service = entry(found, of.namespace, Ok(of.workload));
        service.vulnerabilities = of.vulnerabilities;
        service.secrets = of.secrets;
    }
    let (services, scanned_at) = trivy::scanned(&reports.vulnerabilities, &reports.current);
    Ok(ImageScans {
        error: None,
        errors: reports.errors,
        services,
        scanned_at,
    })
}

/// The findings, the most serious first. An alert of the last 7 days is at least as serious as a
/// high vulnerability: it happened. An older one counts little.
fn worst_first(found: Found) -> Vec<ServiceFindings> {
    let mut items: Vec<_> = found.into_values().collect();
    items.sort_by_key(|item| {
        let mut all = item.vulnerabilities;
        all.add(item.secrets);
        if let Some(alerts) = item.alerts {
            let mut counts = Counts::default();
            *match alerts {
                AlertCount { recent: false, .. } => &mut counts.low,
                AlertCount { severity, .. } if severity >= Severity::High => &mut counts.critical,
                AlertCount { .. } => &mut counts.high,
            } = alerts.count;
            all.add(counts);
        }
        Reverse(all)
    });
    items
}

/// The services of the cluster with a finding in their images or in what they did, the most serious
/// first, read as the person.
#[utoipa::path(get, path = "/api/v1/cluster/security", tag = "cluster",
    operation_id = "getClusterSecurity",
    responses((status = 200, body = ClusterSecurity), Problems<401>))]
pub(crate) async fn cluster(
    State(state): State<AppState>,
    Person(cluster): Person,
) -> Result<Json<ClusterSecurity>, ApiError> {
    let cluster = cluster.as_ref();
    let mut found = Found::new();
    let (scans, alerts) = tokio::join!(scans(cluster, &mut found), async {
        let mut alerts = alerts::read(
            cluster,
            &falco::POLICY_REPORTS,
            None,
            falco::alerts,
            (state.clock)(),
        )
        .await?;
        alerts::name_services(cluster, None, &mut alerts).await?;
        Ok::<_, ApiError>(alerts)
    });
    let (scans, alerts) = (scans?, alerts?);
    for alert in alerts.items {
        let of = match alert.workload {
            Some(workload) => Ok(workload),
            None => Err(alert.pod.unwrap_or_default()),
        };
        let service = entry(&mut found, alert.origin.namespace.unwrap_or_default(), of);
        let known = service.alerts.get_or_insert(AlertCount {
            count: 0,
            recent: alert.recent,
            severity: alert.severity,
        });
        known.count += 1;
        (known.recent, known.severity) =
            (known.recent, known.severity).max((alert.recent, alert.severity));
    }
    Ok(Json(ClusterSecurity {
        items: worst_first(found),
        scans,
        alerts: AlertReports {
            error: alerts.error,
            errors: alerts.errors,
        },
    }))
}
