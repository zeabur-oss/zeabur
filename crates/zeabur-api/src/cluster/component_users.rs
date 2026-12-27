//! What in the projects uses an installed component: what a person must know before removing it.
//!
//! | Component | Its users |
//! | --- | --- |
//! | a database operator, seaweedfs-operator | the databases, the object stores |
//! | longhorn, local-path-provisioner | the claims of a StorageClass with its provisioner |
//! | keel, reloader | the workloads with a label or annotation of its |
//! | keda, keda-http-add-on, external-secrets | the objects of its kinds |

use axum::extract::{Path, State};
use serde::Serialize;
use utoipa::ToSchema;
use zeabur_catalog::format::component::Release;
use zeabur_kube::k8s_openapi::Resource as _;
use zeabur_kube::k8s_openapi::api::apps::v1::{DaemonSet, Deployment, StatefulSet};
use zeabur_kube::k8s_openapi::api::batch::v1::CronJob;
use zeabur_kube::k8s_openapi::api::core::v1::PersistentVolumeClaim;
use zeabur_kube::k8s_openapi::api::storage::v1::StorageClass;
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_kube::{Cluster, ClusterError, ClusterExt as _};
use zeabur_modules::databases::{Engine, PROVIDERS};
use zeabur_modules::{Read, seaweedfs};

use crate::error::{ApiError, Problems};
use crate::extract::Json;
use crate::handlers::{AppState, Person};

const SCALED_OBJECTS: Read = Read {
    group: "keda.sh",
    version: "v1alpha1",
    resource: "scaledobjects",
    kind: "ScaledObject",
};

const SCALED_JOBS: Read = Read {
    resource: "scaledjobs",
    kind: "ScaledJob",
    ..SCALED_OBJECTS
};

const HTTP_ROUTES: Read = Read {
    group: "http.keda.sh",
    version: "v1beta1",
    resource: "interceptorroutes",
    kind: "InterceptorRoute",
};

/// What the HTTP add-on read before `InterceptorRoute`, and still serves.
const HTTP_SCALED_OBJECTS: Read = Read {
    group: "http.keda.sh",
    version: "v1alpha1",
    resource: "httpscaledobjects",
    kind: "HTTPScaledObject",
};

const EXTERNAL_SECRETS: Read = Read {
    group: "external-secrets.io",
    version: "v1",
    resource: "externalsecrets",
    kind: "ExternalSecret",
};

const PUSH_SECRETS: Read = Read {
    version: "v1alpha1",
    resource: "pushsecrets",
    kind: "PushSecret",
    ..EXTERNAL_SECRETS
};

/// One object that uses a component.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ComponentUser {
    /// Its namespace.
    pub namespace: String,
    /// Its name.
    pub name: String,
    /// Its kind (`Cluster`, `Deployment`).
    pub kind: String,
    /// What runs it, for a database.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub database: Option<UserDatabase>,
}

/// What runs a database, with the fields of `Database`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UserDatabase {
    /// Its engine.
    pub engine: Engine,
    /// The provider (module id).
    pub provider: String,
    /// Zeabur shows it and cannot create or change it.
    pub unmanaged: bool,
}

/// What uses a component.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ComponentUsers {
    /// Zeabur knows what uses this component. When false, `items` is empty and says nothing.
    pub known: bool,
    /// The users, by namespace and name.
    pub items: Vec<ComponentUser>,
}

/// What uses component `id`, in every namespace, read as the person.
#[utoipa::path(get, path = "/api/v1/cluster/components/{id}/users", tag = "cluster",
    operation_id = "listComponentUsers", params(("id" = String, Path)),
    responses((status = 200, body = ComponentUsers), Problems<403>))]
pub(crate) async fn list(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path(id): Path<String>,
) -> Result<Json<ComponentUsers>, ApiError> {
    let found = users_of(&state, cluster.as_ref(), &id)
        .await
        .map_err(|e| ApiError::from(e.into_problem("what uses the component")))?;
    let known = found.is_some();
    let mut items = found.unwrap_or_default();
    items.sort();
    Ok(Json(ComponentUsers { known, items }))
}

/// `None` for a component whose users Zeabur does not know.
async fn users_of(
    state: &AppState,
    cluster: &dyn Cluster,
    id: &str,
) -> Result<Option<Vec<ComponentUser>>, ClusterError> {
    let database = PROVIDERS.iter().find(|p| p.module.component == Some(id));
    if let Some(provider) = database {
        let database = UserDatabase {
            engine: provider.engine,
            provider: provider.module.id.to_owned(),
            unmanaged: provider.unmanaged,
        };
        return objects(cluster, &provider.clusters, Some(&database))
            .await
            .map(Some);
    }
    match id {
        "seaweedfs-operator" => objects(cluster, &seaweedfs::SEAWEEDS, None).await,
        "keda" => both(cluster, &SCALED_OBJECTS, &SCALED_JOBS).await,
        "keda-http-add-on" => both(cluster, &HTTP_ROUTES, &HTTP_SCALED_OBJECTS).await,
        "external-secrets" => both(cluster, &EXTERNAL_SECRETS, &PUSH_SECRETS).await,
        "longhorn" | "local-path-provisioner" => return claims(state, cluster, id).await,
        "keel" => workloads(cluster, "keel.sh").await,
        "reloader" => workloads(cluster, "reloader.stakater.com").await,
        _ => return Ok(None),
    }
    .map(Some)
}

fn user(kind: &str, meta: ObjectMeta, database: Option<&UserDatabase>) -> Option<ComponentUser> {
    Some(ComponentUser {
        namespace: meta.namespace?,
        name: meta.name?,
        kind: kind.to_owned(),
        database: database.cloned(),
    })
}

async fn objects(
    cluster: &dyn Cluster,
    read: &Read,
    database: Option<&UserDatabase>,
) -> Result<Vec<ComponentUser>, ClusterError> {
    let found = cluster.list_objects(&read.resource(), None).await?;
    Ok(found
        .unwrap_or_default()
        .into_iter()
        .filter_map(|object| user(read.kind, object.metadata, database))
        .collect())
}

async fn both(
    cluster: &dyn Cluster,
    first: &Read,
    second: &Read,
) -> Result<Vec<ComponentUser>, ClusterError> {
    let (mut users, others) = futures_util::try_join!(
        objects(cluster, first, None),
        objects(cluster, second, None),
    )?;
    users.extend(others);
    Ok(users)
}

/// A second class can use the same provisioner as the one the release created.
async fn claims(
    state: &AppState,
    cluster: &dyn Cluster,
    id: &str,
) -> Result<Option<Vec<ComponentUser>>, ClusterError> {
    let (classes, claims) = futures_util::try_join!(
        cluster.list::<StorageClass>(None),
        cluster.list::<PersistentVolumeClaim>(None),
    )?;
    let provisioner = if id == "longhorn" {
        "driver.longhorn.io"
    } else {
        let catalog = super::catalog::current(state).await;
        let Some(file) = catalog.snapshot.as_ref().and_then(|s| s.components.get(id)) else {
            return Ok(None);
        };
        let Some(class) = classes.iter().find(|class| {
            file.declaration
                .releases
                .iter()
                .filter_map(Release::helm)
                .any(|r| {
                    super::components::release_owns(&class.metadata, r.helm_name(), &r.namespace)
                })
        }) else {
            return Ok(None);
        };
        class.provisioner.as_str()
    };
    let provides = |name: &str| {
        classes
            .iter()
            .any(|c| c.provisioner == provisioner && c.metadata.name.as_deref() == Some(name))
    };
    Ok(Some(
        claims
            .into_iter()
            .filter(|claim| {
                let spec = claim.spec.as_ref();
                spec.and_then(|s| s.storage_class_name.as_deref())
                    .is_some_and(provides)
            })
            .filter_map(|claim| user(PersistentVolumeClaim::KIND, claim.metadata, None))
            .collect(),
    ))
}

/// Whether `meta` has a label or an annotation of `domain`, or of a name under it, that is not
/// off. Which of them it is does not matter: any one makes the component act on the workload.
fn names(meta: &ObjectMeta, domain: &str) -> bool {
    let pairs = [&meta.annotations, &meta.labels];
    pairs.into_iter().flatten().flatten().any(|(key, value)| {
        let on = !["false", "never", ""].contains(&value.trim().to_lowercase().as_str());
        let under = key
            .split_once('/')
            .and_then(|(prefix, _)| prefix.strip_suffix(domain))
            .is_some_and(|rest| rest.is_empty() || rest.ends_with('.'));
        on && under
    })
}

/// The workloads that ask for a component on themselves or on their pod template, with a label or
/// an annotation of its `domain`.
async fn workloads(
    cluster: &dyn Cluster,
    domain: &str,
) -> Result<Vec<ComponentUser>, ClusterError> {
    let (deployments, stateful_sets, daemon_sets, cron_jobs) = futures_util::try_join!(
        cluster.list::<Deployment>(None),
        cluster.list::<StatefulSet>(None),
        cluster.list::<DaemonSet>(None),
        cluster.list::<CronJob>(None),
    )?;
    let deployments = deployments.into_iter().map(|d| {
        let pods = d.spec.and_then(|s| s.template.metadata);
        (Deployment::KIND, d.metadata, pods)
    });
    let stateful_sets = stateful_sets.into_iter().map(|s| {
        let pods = s.spec.and_then(|s| s.template.metadata);
        (StatefulSet::KIND, s.metadata, pods)
    });
    let daemon_sets = daemon_sets.into_iter().map(|d| {
        let pods = d.spec.and_then(|s| s.template.metadata);
        (DaemonSet::KIND, d.metadata, pods)
    });
    let cron_jobs = cron_jobs.into_iter().map(|c| {
        let job = c.spec.and_then(|s| s.job_template.spec);
        let pods = job.and_then(|s| s.template.metadata);
        (CronJob::KIND, c.metadata, pods)
    });
    Ok(deployments
        .chain(stateful_sets)
        .chain(daemon_sets)
        .chain(cron_jobs)
        .filter(|(_, meta, pods)| {
            names(meta, domain) || pods.as_ref().is_some_and(|pods| names(pods, domain))
        })
        .filter_map(|(kind, meta, _)| user(kind, meta, None))
        .collect())
}
