//! What Trivy Operator found in the images that services run, from the reports it writes (see
//! `zeabur_modules::trivy_operator`).
//!
//! `GET /projects/{p}/services/{kind}/{name}/vulnerabilities` lists one service's findings.
//! The counts of every service are in `GET /cluster/security` (see [`crate::security`]). Only the
//! reports of the opened service are read whole.

use std::cmp::Reverse;
use std::collections::BTreeMap;

use futures_util::{StreamExt, TryStreamExt};
use serde::Serialize;
use serde::de::DeserializeOwned;
use utoipa::ToSchema;
use zeabur_core::problem::Status;
use zeabur_kube::k8s_openapi::Metadata;
use zeabur_kube::k8s_openapi::api::apps::v1::{DaemonSet, Deployment, StatefulSet};
use zeabur_kube::k8s_openapi::api::batch::v1::{CronJob, Job};
use zeabur_kube::k8s_openapi::api::core::v1::PodSpec;
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_kube::k8s_openapi::jiff::Timestamp;
use zeabur_kube::{Cluster, ClusterError, ClusterExt as _, ResourceRef};
use zeabur_model::table::Table;
use zeabur_model::{WorkloadKind, WorkloadRef};
use zeabur_modules::Read;
use zeabur_modules::trivy_operator::crd::{ExposedSecretReport, VulnerabilityReport};
use zeabur_modules::trivy_operator::{
    self as trivy, CONTAINER, Current, EXPOSED_SECRET_REPORTS, REPLICA_SETS, ScannedImage, Secret,
    VULNERABILITY_REPORTS, Vulnerability,
};

use crate::error::{ApiError, Problems};
use crate::extract::{Json, Path};
use crate::handlers::Person;
use crate::problems::allowed;
use crate::projects::not_found;

/// How many reports of a service are read at once.
const CONCURRENCY: usize = 4;

/// What the images of a service hold.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ServiceVulnerabilities {
    /// `projects/{project}/services/{kind}/{name}/vulnerabilities`.
    pub id: String,
    /// Why nothing could be read: `404 NotFound` when the reports are not served, the refusal when
    /// the person may not read them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<Status>,
    /// When its images were last scanned; absent while the first scan has not finished.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scanned_at: Option<Timestamp>,
    /// The containers whose image has no report yet, so their vulnerabilities are not known.
    pub unscanned: Vec<String>,
    /// Every container has a report and all of them were read. Only then does an empty list mean
    /// that nothing was found.
    pub complete: bool,
    /// The known vulnerabilities, the most serious first.
    pub vulnerabilities: Vec<Vulnerability>,
    /// The secrets in the images' files, the most serious first.
    pub secrets: Vec<Secret>,
    /// What could not be read, so its findings are not known.
    pub errors: Vec<Status>,
}

/// The tables of both report kinds, and what the workloads run now.
pub(crate) struct Reports {
    pub(crate) vulnerabilities: Table,
    pub(crate) secrets: Table,
    pub(crate) current: Current,
    pub(crate) errors: Vec<Status>,
}

/// `answer`, or why it was not read: `404` when `None`, else the refusal.
fn or_status<T>(
    read: &Read,
    namespace: Option<&str>,
    answer: Result<Option<T>, ClusterError>,
) -> Result<Result<T, Status>, ApiError> {
    match answer {
        Ok(Some(found)) => Ok(Ok(found)),
        Ok(None) => Ok(Err(Status::not_found(read.group, read.resource))),
        Err(error) => error
            .into_unreadable(read.resource().listed_in(namespace))
            .map(|refusal| Err(refusal.into()))
            .map_err(|e| ApiError::from(e.into_problem("vulnerabilities"))),
    }
}

impl Reports {
    /// Reads them in `namespace`, or in every one. The inner error is why the vulnerability reports
    /// were not read; without them there is nothing to say.
    ///
    /// The images are only read for every namespace: one service's are compared with its whole
    /// reports.
    pub(crate) async fn read(
        cluster: &dyn Cluster,
        namespace: Option<&str>,
    ) -> Result<Result<Self, Status>, ApiError> {
        let (reports, secrets, replica_sets) = (
            VULNERABILITY_REPORTS.resource(),
            EXPOSED_SECRET_REPORTS.resource(),
            REPLICA_SETS.resource(),
        );
        let (vulnerabilities, secrets, replica_sets) = tokio::join!(
            cluster.list_table(&reports, namespace),
            cluster.list_table(&secrets, namespace),
            cluster.list_metadata(&replica_sets, namespace),
        );
        let vulnerabilities = match or_status(&VULNERABILITY_REPORTS, namespace, vulnerabilities)? {
            Ok(table) => table,
            Err(status) => return Ok(Err(status)),
        };
        let mut errors = Vec::new();
        let secrets = or_status(&EXPOSED_SECRET_REPORTS, namespace, secrets)?
            .map_err(|status| errors.push(status))
            .unwrap_or_default();
        let replica_sets = or_status(&REPLICA_SETS, namespace, replica_sets)?
            .map_err(|status| errors.push(status))
            .unwrap_or_default();
        let images = match namespace {
            Some(_) => BTreeMap::new(),
            None => images(cluster, &mut errors).await?,
        };
        Ok(Ok(Self {
            vulnerabilities,
            secrets,
            current: Current::new(&replica_sets, images),
            errors,
        }))
    }
}

/// The images of the workloads whose reports are overwritten after a new image, by namespace. A
/// kind that may not be listed is added to `errors`.
async fn images(
    cluster: &dyn Cluster,
    errors: &mut Vec<Status>,
) -> Result<BTreeMap<(String, WorkloadRef), Vec<String>>, ApiError> {
    let (stateful_sets, daemon_sets, cron_jobs) = tokio::join!(
        cluster.list::<StatefulSet>(None),
        cluster.list::<DaemonSet>(None),
        cluster.list::<CronJob>(None),
    );
    let denied = |kind| resource_of(kind).listed_in(None);
    let stateful_sets = allowed(stateful_sets, denied(WorkloadKind::StatefulSet), errors)?;
    let daemon_sets = allowed(daemon_sets, denied(WorkloadKind::DaemonSet), errors)?;
    let cron_jobs = allowed(cron_jobs, denied(WorkloadKind::CronJob), errors)?;

    let mut images = BTreeMap::new();
    images.extend(images_of(
        WorkloadKind::StatefulSet,
        stateful_sets,
        pods_of_stateful_set,
    ));
    images.extend(images_of(
        WorkloadKind::DaemonSet,
        daemon_sets,
        pods_of_daemon_set,
    ));
    images.extend(images_of(
        WorkloadKind::CronJob,
        cron_jobs,
        pods_of_cron_job,
    ));
    Ok(images)
}

/// The images of each of these `workloads`.
fn images_of<K: Metadata<Ty = ObjectMeta>>(
    kind: WorkloadKind,
    workloads: Vec<K>,
    pods: fn(K) -> Option<PodSpec>,
) -> impl Iterator<Item = ((String, WorkloadRef), Vec<String>)> {
    workloads.into_iter().filter_map(move |workload| {
        let ObjectMeta {
            namespace, name, ..
        } = workload.metadata().clone();
        let images = containers_of(pods(workload)).into_iter();
        let images = images.map(|(_, image)| image).collect();
        Some(((namespace?, WorkloadRef { kind, name: name? }), images))
    })
}

fn pods_of_stateful_set(w: StatefulSet) -> Option<PodSpec> {
    w.spec?.template.spec
}

fn pods_of_daemon_set(w: DaemonSet) -> Option<PodSpec> {
    w.spec?.template.spec
}

fn pods_of_cron_job(w: CronJob) -> Option<PodSpec> {
    w.spec?.job_template.spec?.template.spec
}

/// The name and the image of each container, the init containers included.
fn containers_of(pods: Option<PodSpec>) -> Vec<(String, String)> {
    let pods = pods.unwrap_or_default();
    let all = pods.init_containers.into_iter().flatten();
    all.chain(pods.containers)
        .map(|c| (c.name, c.image.unwrap_or_default()))
        .collect()
}

fn resource_of(kind: WorkloadKind) -> ResourceRef {
    match kind {
        WorkloadKind::Deployment => ResourceRef::of::<Deployment>(),
        WorkloadKind::StatefulSet => ResourceRef::of::<StatefulSet>(),
        WorkloadKind::DaemonSet => ResourceRef::of::<DaemonSet>(),
        WorkloadKind::Job => ResourceRef::of::<Job>(),
        WorkloadKind::CronJob => ResourceRef::of::<CronJob>(),
    }
}

/// The name and the image of each container of `workload`, its init containers included; `None`
/// when it does not exist.
async fn containers(
    cluster: &dyn Cluster,
    namespace: &str,
    WorkloadRef { kind, name }: &WorkloadRef,
) -> Result<Option<Vec<(String, String)>>, ClusterError> {
    fn named<K>(
        found: Option<K>,
        pods: impl Fn(K) -> Option<PodSpec>,
    ) -> Option<Vec<(String, String)>> {
        found.map(|workload| containers_of(pods(workload)))
    }
    let namespace = Some(namespace);
    Ok(match kind {
        WorkloadKind::Deployment => named(cluster.find(namespace, name).await?, |w: Deployment| {
            w.spec?.template.spec
        }),
        WorkloadKind::StatefulSet => {
            named(cluster.find(namespace, name).await?, pods_of_stateful_set)
        }
        WorkloadKind::DaemonSet => named(cluster.find(namespace, name).await?, pods_of_daemon_set),
        WorkloadKind::Job => named(cluster.find(namespace, name).await?, |w: Job| {
            w.spec?.template.spec
        }),
        WorkloadKind::CronJob => named(cluster.find(namespace, name).await?, pods_of_cron_job),
    })
}

/// The reports `names` of one kind, each with its container. One that was deleted meanwhile is
/// left out; one that does not read as its kind is added to `errors`.
async fn whole<T: DeserializeOwned>(
    cluster: &dyn Cluster,
    read: &Read,
    namespace: &str,
    names: Vec<String>,
    errors: &mut Vec<Status>,
) -> Result<Vec<(String, T)>, ApiError> {
    let resource = read.resource();
    let objects: Vec<_> = futures_util::stream::iter(names)
        .map(async |name| cluster.get_object(&resource, Some(namespace), &name).await)
        .buffered(CONCURRENCY)
        .try_collect()
        .await
        .map_err(|e: ClusterError| ApiError::from(e.into_problem("vulnerabilities")))?;
    let mut reports = Vec::new();
    for object in objects.into_iter().flatten() {
        let label = |key: &str| object.metadata.labels.as_ref()?.get(key).cloned();
        let container = label(CONTAINER).unwrap_or_default();
        match serde_json::from_value(object.data) {
            Ok(report) => reports.push((container, report)),
            Err(error) => errors.push(Status::invalid_field(
                &resource.api_version(),
                read.kind,
                object.metadata.name.as_deref().unwrap_or_default(),
                "",
                &error,
            )),
        }
    }
    Ok(reports)
}

/// What Trivy Operator found in the images of one service, read as the person.
#[utoipa::path(get, path = "/api/v1/projects/{project}/services/{kind}/{name}/vulnerabilities",
    tag = "services", operation_id = "getServiceVulnerabilities",
    params(("project" = crate::rules::ProjectName, Path),
           ("kind" = String, Path, description = "deployment, statefulset, daemonset, job or cronjob; any case"),
           ("name" = String, Path)),
    responses((status = 200, body = ServiceVulnerabilities), Problems<404>))]
pub(crate) async fn service(
    Person(cluster): Person,
    Path((project, kind, name)): Path<(String, String, String)>,
) -> Result<Json<ServiceVulnerabilities>, ApiError> {
    let Some(kind) = WorkloadKind::parse(&kind) else {
        return Err(not_found(&project, &kind, &name));
    };
    let mut answer = ServiceVulnerabilities {
        id: format!(
            "projects/{project}/services/{}/{name}/vulnerabilities",
            kind.as_str()
        ),
        error: None,
        scanned_at: None,
        unscanned: Vec::new(),
        complete: false,
        vulnerabilities: Vec::new(),
        secrets: Vec::new(),
        errors: Vec::new(),
    };
    let cluster = cluster.as_ref();
    let reports = match Reports::read(cluster, Some(&project)).await? {
        Ok(reports) => reports,
        Err(status) => {
            answer.error = Some(status);
            return Ok(Json(answer));
        }
    };
    let workload = WorkloadRef { kind, name };
    answer.errors = reports.errors;
    let containers = match containers(cluster, &project, &workload).await {
        Ok(Some(containers)) => Some(containers),
        Ok(None) => return Err(not_found(&project, kind.as_str(), &workload.name)),
        Err(error) => {
            let refusal = error
                .into_unreadable(resource_of(kind).listed_in(Some(&project)))
                .map_err(|e| ApiError::from(e.into_problem("vulnerabilities")))?;
            answer.errors.push(refusal.into());
            None
        }
    };
    // Without the containers every report counts, and `errors` says that they are not known.
    let runs = |container: &str, scanned: ScannedImage<'_>| {
        let Some(containers) = &containers else {
            return true;
        };
        containers
            .iter()
            .any(|(name, image)| name == container && scanned.is(image))
    };
    let names = containers.iter().flatten().map(|(name, _)| name.clone());
    answer.unscanned = names.collect();
    let names = trivy::reports_of(&reports.vulnerabilities, &workload, &reports.current);
    for (container, report) in whole(
        cluster,
        &VULNERABILITY_REPORTS,
        &project,
        names,
        &mut answer.errors,
    )
    .await?
    {
        let VulnerabilityReport { report: data } = &report;
        if !runs(&container, ScannedImage::of(&data.registry, &data.artifact)) {
            continue;
        }
        answer.unscanned.retain(|name| *name != container);
        let (scanned_at, found) = trivy::vulnerabilities(&container, report);
        answer.scanned_at = answer.scanned_at.max(Some(scanned_at));
        answer.vulnerabilities.extend(found);
    }
    let names = trivy::reports_of(&reports.secrets, &workload, &reports.current);
    for (container, report) in whole(
        cluster,
        &EXPOSED_SECRET_REPORTS,
        &project,
        names,
        &mut answer.errors,
    )
    .await?
    {
        let ExposedSecretReport { report: data } = &report;
        if !runs(&container, ScannedImage::of(&data.registry, &data.artifact)) {
            continue;
        }
        answer.secrets.extend(trivy::secrets(&container, report));
    }
    answer.complete = answer.unscanned.is_empty() && answer.errors.is_empty();
    answer.vulnerabilities.sort_by_key(|v| Reverse(v.severity));
    answer.secrets.sort_by_key(|s| Reverse(s.severity));
    Ok(Json(answer))
}
