//! Cluster-wide reads for the cluster pages: nodes, every pod (slim) and event, and any list whose
//! objects are reduced as they arrive ([`list_each`]).
//!
//! # Pods are read in pages and decoded slim
//!
//! A cluster-wide pod list is the most expensive read Zeabur makes. It is read the way
//! `kubectl describe node` reads it [kubectl-describe]: with the field selector
//! `status.phase!=Succeeded,status.phase!=Failed` (finished pods hold no resources) and in
//! chunks of 500 with `limit`/`continue` [k8s-chunking], so kube-apiserver never builds one huge
//! answer. Each page is decoded straight into [`ClusterPod`], which keeps only the node, the
//! phase and the containers' requests and limits; the rest of each pod (environment, volumes,
//! status) is skipped by the decoder instead of being held as full `Pod` objects. The read
//! stops after a limit the caller gives (5,000 pods for the overview) and says so
//! ([`ClusterPods::truncated`]), so a very large cluster gives a partial sum rather than a slow
//! page.
//!
//! [kubectl-describe]: https://github.com/kubernetes/kubectl/blob/master/pkg/describe/describe.go
//! [k8s-chunking]: https://kubernetes.io/docs/reference/using-api/api-concepts/#retrieving-large-results-sets-in-chunks

use std::collections::BTreeMap;

use k8s_openapi::api::apps::v1::StatefulSetOrdinals;
use k8s_openapi::api::events::v1::Event;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use kube::api::{DynamicObject, ListParams};
use kube::core::Request;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::value::RawValue;
use zeabur_model::adapters::provenance::detect_tool;
use zeabur_model::pod_template_path;
use zeabur_model::tolerations::toleration_lists;

use crate::objects::{ResourceRef, absent_or_not_installed, hide_metadata};
use crate::port::{
    ClusterError, ClusterEvents, ClusterPod, ClusterPods, ClusterWorkload, ClusterWorkloads,
    ContainerResources, EachObject, PodWorkload,
};

/// The annotation the kubelet puts on a static pod's mirror pod.
pub(crate) const MIRROR: &str = "kubernetes.io/config.mirror";

/// Makes the request of one page: [`Request::list`] or [`Request::list_metadata`].
pub(crate) type ListRequest =
    fn(&Request, &ListParams) -> Result<http::Request<Vec<u8>>, kube::core::request::Error>;

/// Items per page of a cluster-wide list.
const PAGE: u32 = 500;

/// One page of a list, decoded into `T`.
#[derive(Deserialize)]
struct Page<T> {
    #[serde(default)]
    metadata: PageMeta,
    /// `null` in an empty list of metadata.
    items: Option<Vec<T>>,
}

#[derive(Deserialize, Default)]
struct PageMeta {
    #[serde(default, rename = "continue")]
    next: Option<String>,
}

/// Reads `path` (a collection) page by page until the end or until `limit` items; `true` when
/// the limit stopped it. Each item is reduced by `keep` before the next page is read. `deadline`
/// bounds each page request, not the whole list, so a large cluster whose pages keep arriving is
/// read to the end. `list` makes the request of a page: of whole objects or of their metadata.
///
/// A list that expires between two pages goes on with the token of the `410`: the rest of the
/// objects as they are now, so none is given twice [k8s-list-options].
///
/// [k8s-list-options]: https://github.com/kubernetes/apimachinery/blob/master/pkg/apis/meta/v1/types.go
pub(crate) async fn paged<T: DeserializeOwned, K>(
    client: &kube::Client,
    path: &str,
    list: ListRequest,
    fields: Option<&str>,
    limit: usize,
    deadline: std::time::Duration,
    mut keep: impl FnMut(T) -> K,
) -> Result<(Vec<K>, bool), ClusterError> {
    let request = Request::new(path);
    let mut items = Vec::new();
    let mut next: Option<String> = None;
    let mut expired = false;
    loop {
        let mut params = ListParams::default().limit(PAGE);
        if let Some(fields) = fields {
            params = params.fields(fields);
        }
        if let Some(token) = &next {
            params = params.continue_token(token);
        }
        let http = list(&request, &params).map_err(|e| ClusterError::Transport(e.to_string()))?;
        let answer = crate::adapter::within(deadline, async {
            Ok(client.request::<Page<T>>(http).await)
        });
        let page = match answer.await? {
            Ok(page) => page,
            Err(kube::Error::Api(status)) if status.code == 410 && next.is_some() && !expired => {
                let rest = status.metadata.as_ref().and_then(|m| m.continue_.clone());
                if rest.is_none() {
                    return Err(kube::Error::Api(status).into());
                }
                (next, expired) = (rest, true);
                continue;
            }
            Err(error) => return Err(error.into()),
        };
        expired = false;
        items.extend(page.items.into_iter().flatten().map(&mut keep));
        next = page.metadata.next.filter(|t| !t.is_empty());
        // A page can hold more than the limit (pages are `PAGE` long), so cut it here too.
        if items.len() > limit {
            items.truncate(limit);
            return Ok((items, true));
        }
        if next.is_none() {
            return Ok((items, false));
        }
        if items.len() == limit {
            return Ok((items, true));
        }
    }
}

/// A pod as the slim decoder sees it; every other field is skipped.
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RawPod {
    #[serde(default)]
    metadata: RawMeta,
    #[serde(default)]
    spec: RawPodSpec,
    #[serde(default)]
    status: RawPodStatus,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct RawMeta {
    #[serde(default)]
    name: String,
    #[serde(default)]
    namespace: String,
    #[serde(default)]
    owner_references: Vec<RawOwner>,
    #[serde(default)]
    labels: BTreeMap<String, String>,
    #[serde(default)]
    annotations: BTreeMap<String, String>,
    #[serde(default)]
    deletion_timestamp: Option<String>,
}

#[derive(Deserialize, Default)]
struct RawOwner {
    #[serde(default)]
    kind: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    controller: Option<bool>,
}

impl RawOwner {
    fn workload(&self, template_hash: Option<&String>) -> PodWorkload {
        let deployment = template_hash
            .filter(|_| self.kind == "ReplicaSet")
            .and_then(|hash| self.name.strip_suffix(hash.as_str())?.strip_suffix('-'));
        let (kind, name) = deployment.map_or((self.kind.as_str(), self.name.as_str()), |name| {
            ("Deployment", name)
        });
        PodWorkload {
            kind: kind.to_owned(),
            name: name.to_owned(),
            replica_set: deployment.map(|_| self.name.clone()),
        }
    }
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct RawPodSpec {
    #[serde(default)]
    node_name: Option<String>,
    #[serde(default)]
    containers: Vec<RawContainer>,
    #[serde(default)]
    init_containers: Vec<RawContainer>,
    #[serde(default)]
    overhead: BTreeMap<String, String>,
    #[serde(default)]
    resources: Option<RawResources>,
    #[serde(default)]
    volumes: Vec<RawVolume>,
}

/// What the disks of a workload's replicas are named from. Only a `StatefulSet` has the templates.
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct RawWorkloadSpec {
    #[serde(default)]
    replicas: Option<u64>,
    #[serde(default)]
    volume_claim_templates: Vec<RawClaimTemplate>,
    #[serde(default)]
    ordinals: Option<StatefulSetOrdinals>,
}

#[derive(Deserialize)]
struct RawClaimTemplate {
    #[serde(default)]
    metadata: ObjectMeta,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct RawVolume {
    #[serde(default)]
    persistent_volume_claim: Option<RawClaim>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct RawClaim {
    #[serde(default)]
    claim_name: String,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct RawContainer {
    #[serde(default)]
    name: String,
    #[serde(default)]
    resources: RawResources,
    #[serde(default)]
    restart_policy: Option<String>,
}

#[derive(Deserialize, Default)]
struct RawResources {
    #[serde(default)]
    requests: BTreeMap<String, String>,
    #[serde(default)]
    limits: BTreeMap<String, String>,
}

#[derive(Deserialize, Default)]
struct RawPodStatus {
    #[serde(default)]
    phase: Option<String>,
    #[serde(default)]
    conditions: Vec<RawCondition>,
}

#[derive(Deserialize, Default)]
struct RawCondition {
    #[serde(default, rename = "type")]
    type_: String,
    #[serde(default)]
    status: String,
}

impl ClusterPod {
    /// The pod a Pod's JSON describes, as kube-apiserver answered it.
    ///
    /// Edge: `object` is the write path's answer, which is JSON for every kind.
    ///
    /// # Errors
    ///
    /// When `object` is not a Pod's JSON.
    #[expect(
        clippy::disallowed_types,
        reason = "`object` is the write path's answer, which is JSON for every kind"
    )]
    pub fn from_object(object: serde_json::Value) -> Result<Self, serde_json::Error> {
        serde_json::from_value::<RawPod>(object).map(Self::from)
    }

    /// `pod` reduced to a [`ClusterPod`].
    ///
    /// # Errors
    ///
    /// When `pod` does not write as JSON.
    pub fn of(pod: &k8s_openapi::api::core::v1::Pod) -> Result<Self, ClusterError> {
        serde_json::to_value(pod)
            .and_then(Self::from_object)
            .map_err(|e| ClusterError::Decode(e.to_string()))
    }
}

impl From<RawPod> for ClusterPod {
    fn from(raw: RawPod) -> Self {
        let container = |c: RawContainer| ContainerResources {
            name: c.name,
            requests: c.resources.requests,
            limits: c.resources.limits,
            sidecar: c.restart_policy.as_deref() == Some("Always"),
        };
        let controller = raw
            .metadata
            .owner_references
            .into_iter()
            .find(|o| o.controller == Some(true));
        Self {
            workload: controller
                .as_ref()
                .map(|o| o.workload(raw.metadata.labels.get("pod-template-hash"))),
            controller: controller.map(|o| o.kind),
            mirror: raw.metadata.annotations.contains_key(MIRROR),
            ready: raw
                .status
                .conditions
                .iter()
                .any(|c| c.type_ == "Ready" && c.status == "True"),
            terminating: raw.metadata.deletion_timestamp.is_some(),
            claims: raw
                .spec
                .volumes
                .into_iter()
                .filter_map(|v| v.persistent_volume_claim)
                .map(|c| c.claim_name)
                .collect(),
            namespace: raw.metadata.namespace,
            name: raw.metadata.name,
            node_name: raw.spec.node_name.filter(|n| !n.is_empty()),
            phase: raw.status.phase,
            containers: raw.spec.containers.into_iter().map(container).collect(),
            init_containers: raw
                .spec
                .init_containers
                .into_iter()
                .map(container)
                .collect(),
            overhead: raw.spec.overhead,
            pod_resources: raw.spec.resources.map(|r| ContainerResources {
                requests: r.requests,
                limits: r.limits,
                ..ContainerResources::default()
            }),
        }
    }
}

pub(crate) async fn cluster_pods(
    client: &kube::Client,
    limit: usize,
    deadline: std::time::Duration,
) -> Result<ClusterPods, ClusterError> {
    let (pods, truncated) = paged::<RawPod, _>(
        client,
        "/api/v1/pods",
        Request::list,
        Some("status.phase!=Succeeded,status.phase!=Failed"),
        limit,
        deadline,
        ClusterPod::from,
    )
    .await?;
    Ok(ClusterPods { pods, truncated })
}

/// Reduces an item of a list of `resource`, with its `fields` other than the metadata, as soon as
/// it is decoded.
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "the field that holds the tolerations differs by kind"
)]
pub(crate) fn cluster_workload(
    resource: &ResourceRef,
    metadata: ObjectMeta,
    fields: &serde_json::Value,
) -> ClusterWorkload {
    let owner = metadata
        .owner_references
        .iter()
        .flatten()
        .find(|o| o.controller == Some(true))
        .map(|o| (o.kind.clone(), o.name.clone()));
    let tolerations = toleration_lists(&resource.api_version(), &resource.kind, fields)
        .iter()
        .map(|at| {
            fields
                .pointer(at)
                .and_then(|list| Vec::deserialize(list).ok())
                .unwrap_or_default()
        })
        .collect();
    let pod = pod_template_path(&resource.api_version(), &resource.kind)
        .and_then(|path| fields.pointer(&format!("/{}/spec", path.join("/"))))
        .and_then(|spec| RawPodSpec::deserialize(spec).ok())
        .unwrap_or_default();
    let spec = fields
        .get("spec")
        .and_then(|spec| RawWorkloadSpec::deserialize(spec).ok())
        .unwrap_or_default();
    ClusterWorkload {
        tool: detect_tool(&metadata),
        namespace: metadata.namespace.unwrap_or_default(),
        name: metadata.name.unwrap_or_default(),
        owner,
        tolerations,
        claims: pod
            .volumes
            .into_iter()
            .filter_map(|v| Some(v.persistent_volume_claim?.claim_name))
            .collect(),
        claim_templates: spec
            .volume_claim_templates
            .into_iter()
            .filter_map(|claim| claim.metadata.name)
            .collect(),
        first_ordinal: spec
            .ordinals
            .and_then(|o| o.start?.try_into().ok())
            .unwrap_or_default(),
        replicas: spec.replicas.unwrap_or_default(),
    }
}

#[expect(
    clippy::disallowed_types,
    reason = "the kinds listed belong to several APIs"
)]
pub(crate) async fn cluster_workloads(
    client: &kube::Client,
    resource: &ResourceRef,
    limit: usize,
    deadline: std::time::Duration,
) -> Result<Option<ClusterWorkloads>, ClusterError> {
    let path = format!("/apis/{}/{}", resource.api_version(), resource.resource);
    let read = paged(
        client,
        &path,
        Request::list,
        None,
        limit,
        deadline,
        |o: DynamicObject| cluster_workload(resource, o.metadata, &o.data),
    );
    match read.await {
        Ok((workloads, truncated)) => Ok(Some(ClusterWorkloads {
            workloads,
            truncated,
        })),
        Err(error) => absent_or_not_installed(client, resource, error).await,
    }
}

/// Gives each object of `resource` to `each`; see [`crate::Cluster::list_each`].
pub(crate) async fn list_each(
    client: &kube::Client,
    resource: &ResourceRef,
    namespace: Option<&str>,
    limit: usize,
    deadline: std::time::Duration,
    each: &mut EachObject<'_>,
) -> Result<Option<bool>, ClusterError> {
    if resource.is_secret() {
        return Err(ClusterError::Decode(
            "Secrets are read with their values hidden".to_owned(),
        ));
    }
    each_of(
        client,
        resource,
        namespace,
        Request::list,
        limit,
        deadline,
        each,
    )
    .await
}

/// The metadata of each object of `resource`, without `managedFields`; see
/// [`crate::Cluster::list_metadata`].
pub(crate) async fn list_metadata(
    client: &kube::Client,
    resource: &ResourceRef,
    namespace: Option<&str>,
    deadline: std::time::Duration,
) -> Result<Option<Vec<ObjectMeta>>, ClusterError> {
    #[derive(Deserialize)]
    struct Object {
        metadata: ObjectMeta,
    }
    let mut items = Vec::new();
    let mut each = |object: &RawValue| {
        let Object { mut metadata } =
            serde_json::from_str(object.get()).map_err(|e| ClusterError::Decode(e.to_string()))?;
        metadata.managed_fields = None;
        hide_metadata(resource, &mut metadata);
        items.push(metadata);
        Ok(())
    };
    let list = Request::list_metadata;
    let read = each_of(
        client,
        resource,
        namespace,
        list,
        usize::MAX,
        deadline,
        &mut each,
    )
    .await?;
    Ok(read.map(|_| items))
}

async fn each_of(
    client: &kube::Client,
    resource: &ResourceRef,
    namespace: Option<&str>,
    list: ListRequest,
    limit: usize,
    deadline: std::time::Duration,
    each: &mut EachObject<'_>,
) -> Result<Option<bool>, ClusterError> {
    let path = crate::objects::list_path(client, resource, namespace);
    let mut failed = None;
    let read = paged(
        client,
        &path,
        list,
        None,
        limit,
        deadline,
        |object: Box<RawValue>| {
            if failed.is_none() {
                failed = each(&object).err();
            }
        },
    )
    .await;
    match (read, failed) {
        (_, Some(error)) => Err(error),
        (Ok((_, truncated)), None) => Ok(Some(truncated)),
        (Err(error), None) => absent_or_not_installed(client, resource, error).await,
    }
}

/// The events, without `managedFields`, which nothing reads.
pub(crate) async fn cluster_events(
    client: &kube::Client,
    limit: usize,
    deadline: std::time::Duration,
) -> Result<ClusterEvents, ClusterError> {
    let (events, truncated) = paged(
        client,
        "/apis/events.k8s.io/v1/events",
        Request::list,
        None,
        limit,
        deadline,
        |mut event: Event| {
            event.metadata.managed_fields = None;
            event
        },
    )
    .await?;
    Ok(ClusterEvents { events, truncated })
}

/// Whether kube-apiserver serves `group_version` (`GET /apis/{group}/{version}`, or
/// `/api/{version}` for the core group): `Some(false)` for a `404`, `None` when discovery itself is
/// refused.
///
/// A resource whose API is not installed answers `403`, not `404`, to someone without the
/// permission, as authorization comes first [authz]. Discovery is open to every authenticated
/// person [discovery-rbac], so it tells "not installed" from "not allowed".
///
/// [authz]: https://kubernetes.io/docs/reference/access-authn-authz/authorization/
/// [discovery-rbac]: https://kubernetes.io/docs/reference/access-authn-authz/rbac/#discovery-roles
pub(crate) async fn serves(
    client: &kube::Client,
    group_version: &str,
) -> Result<Option<bool>, ClusterError> {
    // The core group has no group name and lives under `/api/{version}`.
    let answer = if group_version.contains('/') {
        client.list_api_group_resources(group_version).await
    } else {
        client.list_core_api_resources(group_version).await
    };
    match answer {
        Ok(_) => Ok(Some(true)),
        Err(error) => match ClusterError::from(error) {
            error if error.is_not_found() => Ok(Some(false)),
            error if error.is_refused() => Ok(None),
            other => Err(other),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pod(value: serde_json::Value) -> k8s_openapi::api::core::v1::Pod {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn a_pod_is_decoded_slim_with_sidecars_and_pod_level_resources() {
        let pod = ClusterPod::of(&pod(serde_json::json!({
            "metadata": {"name": "web-1", "namespace": "shop", "labels": {"app": "web"}},
            "spec": {
                "nodeName": "node-1",
                "containers": [{"name": "web", "image": "nginx",
                    "env": [{"name": "A", "value": "b"}],
                    "resources": {"requests": {"cpu": "100m", "memory": "128Mi"}}}],
                "initContainers": [
                    {"name": "migrate", "image": "x", "resources": {"requests": {"cpu": "1"}}},
                    {"name": "proxy", "image": "y", "restartPolicy": "Always",
                     "resources": {"requests": {"cpu": "50m"}}}
                ],
                "overhead": {"cpu": "10m"},
                "resources": {"limits": {"memory": "1Gi"}}
            },
            "status": {"phase": "Running", "containerStatuses": []}
        })))
        .unwrap();
        assert_eq!(pod.node_name.as_deref(), Some("node-1"));
        assert_eq!(pod.containers[0].requests["cpu"], "100m");
        assert!(!pod.init_containers[0].sidecar && pod.init_containers[1].sidecar);
        assert_eq!(pod.overhead["cpu"], "10m");
        assert_eq!(pod.pod_resources.unwrap().limits["memory"], "1Gi");
        assert_eq!(
            (pod.controller, pod.mirror, pod.terminating),
            (None, false, false)
        );
    }

    #[test]
    fn a_pods_controller_mirror_deletion_and_claims_are_kept() {
        let pod = ClusterPod::of(&pod(serde_json::json!({
            "metadata": {"name": "canal-x", "namespace": "kube-system",
                "deletionTimestamp": "2026-10-23T10:00:00Z",
                "annotations": {MIRROR: "abc"},
                "ownerReferences": [
                    {"apiVersion": "v1", "kind": "Node", "name": "n", "uid": "1"},
                    {"apiVersion": "apps/v1", "kind": "DaemonSet", "name": "canal", "uid": "2",
                     "controller": true}
                ]},
            "spec": {"containers": [], "volumes": [
                {"name": "data", "persistentVolumeClaim": {"claimName": "data-0"}},
                {"name": "tmp", "emptyDir": {}}
            ]}
        })))
        .unwrap();
        assert_eq!(pod.controller.as_deref(), Some("DaemonSet"));
        assert_eq!(pod.workload.unwrap().name, "canal");
        assert!(pod.mirror && pod.terminating);
        assert_eq!(pod.claims, ["data-0"]);
    }

    #[test]
    fn a_pod_of_a_deployment_runs_for_the_deployment() {
        let workload = |labels: serde_json::Value| {
            let pod = ClusterPod::of(&pod(serde_json::json!({
                "metadata": {"name": "web-5d4f-x", "namespace": "shop", "labels": labels,
                    "ownerReferences": [{"apiVersion": "apps/v1", "kind": "ReplicaSet",
                        "name": "web-5d4f", "uid": "1", "controller": true}]},
                "spec": {"containers": []}
            })))
            .unwrap();
            let workload = pod.workload.unwrap();
            (workload.kind, workload.name)
        };
        assert_eq!(
            workload(serde_json::json!({"pod-template-hash": "5d4f"})),
            ("Deployment".to_owned(), "web".to_owned())
        );
        // A ReplicaSet of its own has no Deployment behind it.
        assert_eq!(
            workload(serde_json::json!({})),
            ("ReplicaSet".to_owned(), "web-5d4f".to_owned())
        );
    }
}
