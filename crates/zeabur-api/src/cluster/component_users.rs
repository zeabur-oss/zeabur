//! What in the projects uses an installed component: what a person must know before removing it.
//!
//! | Component | Its users |
//! | --- | --- |
//! | a database operator, seaweedfs-operator | the databases, the object stores |
//! | longhorn, local-path-provisioner | the claims of a StorageClass with its provisioner |
//! | keel, reloader | the workloads whose annotations ask for it |
//! | keda, keda-http-add-on, external-secrets | the objects of its kinds |

use axum::extract::{Path, State};
use serde::Serialize;
use utoipa::ToSchema;
use zeabur_kube::k8s_openapi::Resource as _;
use zeabur_kube::k8s_openapi::api::apps::v1::{DaemonSet, Deployment, StatefulSet};
use zeabur_kube::k8s_openapi::api::core::v1::PersistentVolumeClaim;
use zeabur_kube::k8s_openapi::api::storage::v1::StorageClass;
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_kube::{Cluster, ClusterError, ClusterExt as _};
use zeabur_model::{ConfigReload, ImageUpdates};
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
    State(_): State<AppState>,
    Person(cluster): Person,
    Path(id): Path<String>,
) -> Result<Json<ComponentUsers>, ApiError> {
    let found = users_of(cluster.as_ref(), &id)
        .await
        .map_err(|e| ApiError::from(e.into_problem("what uses the component")))?;
    let known = found.is_some();
    let mut items = found.unwrap_or_default();
    items.sort();
    Ok(Json(ComponentUsers { known, items }))
}

/// `None` for a component whose users Zeabur does not know.
async fn users_of(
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
        "longhorn" => claims(cluster, "driver.longhorn.io").await,
        "local-path-provisioner" => claims(cluster, "rancher.io/local-path").await,
        "keel" => {
            workloads(cluster, |meta| {
                let annotations = meta.annotations.iter().flatten();
                ImageUpdates::read(annotations, []).setting.is_some()
            })
            .await
        }
        "reloader" => {
            workloads(cluster, |meta| {
                ConfigReload::from_annotations(meta.annotations.iter().flatten()).is_some()
            })
            .await
        }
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

/// The claims whose class has `provisioner`.
async fn claims(
    cluster: &dyn Cluster,
    provisioner: &str,
) -> Result<Vec<ComponentUser>, ClusterError> {
    let (classes, claims) = futures_util::try_join!(
        cluster.list::<StorageClass>(None),
        cluster.list::<PersistentVolumeClaim>(None),
    )?;
    let provides = |name: &str| {
        classes
            .iter()
            .any(|c| c.provisioner == provisioner && c.metadata.name.as_deref() == Some(name))
    };
    Ok(claims
        .into_iter()
        .filter(|claim| {
            let spec = claim.spec.as_ref();
            spec.and_then(|s| s.storage_class_name.as_deref())
                .is_some_and(provides)
        })
        .filter_map(|claim| user(PersistentVolumeClaim::KIND, claim.metadata, None))
        .collect())
}

/// The workloads whose metadata `asks` for the component.
async fn workloads(
    cluster: &dyn Cluster,
    asks: impl Fn(&ObjectMeta) -> bool,
) -> Result<Vec<ComponentUser>, ClusterError> {
    let (deployments, stateful_sets, daemon_sets) = futures_util::try_join!(
        cluster.list::<Deployment>(None),
        cluster.list::<StatefulSet>(None),
        cluster.list::<DaemonSet>(None),
    )?;
    let metas = deployments
        .into_iter()
        .map(|d| (Deployment::KIND, d.metadata))
        .chain(
            stateful_sets
                .into_iter()
                .map(|s| (StatefulSet::KIND, s.metadata)),
        )
        .chain(
            daemon_sets
                .into_iter()
                .map(|d| (DaemonSet::KIND, d.metadata)),
        );
    Ok(metas
        .filter(|(_, meta)| asks(meta))
        .filter_map(|(kind, meta)| user(kind, meta, None))
        .collect())
}
