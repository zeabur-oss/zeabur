//! What a database or object store owns: the pods and claims whose owner references lead up to
//! its object ([`OwnerGraph::members`]), whatever their labels.
//!
//! They are found among the project's workloads, ReplicaSets, pods and claims, as the person read
//! them: a pod of a Deployment an operator owns names its ReplicaSet, not the Deployment. A refused
//! read leaves what it would have given out.

use std::borrow::Cow;
use std::collections::BTreeSet;

use serde::Deserialize;
use zeabur_graph::{ObjectKey, OwnerGraph, Snapshot};
use zeabur_kube::k8s_openapi::Resource as _;
use zeabur_kube::k8s_openapi::api::apps::v1::ReplicaSet;
use zeabur_kube::k8s_openapi::api::core::v1::{PersistentVolumeClaim, Pod};
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_kube::k8s_openapi::jiff::Timestamp;
use zeabur_kube::{Cluster, ClusterError, ClusterExt};
use zeabur_model::PodSummary;

/// The project's objects that an operator's object can own.
pub(crate) struct Members<'a> {
    snapshot: Cow<'a, Snapshot>,
    graph: OwnerGraph,
}

/// An operator's object as Zeabur keeps it: enough to name it in the owner graph.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Head {
    api_version: String,
    kind: String,
    metadata: ObjectMeta,
}

impl<'a> Members<'a> {
    /// Those of a project that was read whole.
    pub(crate) fn of_project(snapshot: &'a Snapshot) -> Self {
        Self::new(Cow::Borrowed(snapshot))
    }

    fn new(snapshot: Cow<'a, Snapshot>) -> Self {
        let mut graph = OwnerGraph::new(&snapshot);
        for set in &snapshot.replica_sets {
            graph.insert_object(ReplicaSet::API_VERSION, ReplicaSet::KIND, set);
        }
        Self { snapshot, graph }
    }

    pub(crate) async fn read(
        cluster: &dyn Cluster,
        project: &str,
        now: Timestamp,
    ) -> Result<Self, ClusterError> {
        let (workloads, claims) = futures_util::join!(
            cluster.namespace_workloads(project),
            cluster.list::<PersistentVolumeClaim>(Some(project)),
        );
        let workloads = unless_refused(workloads)?;
        Ok(Self::new(Cow::Owned(Snapshot {
            namespace: project.to_owned(),
            deployments: workloads.deployments,
            stateful_sets: workloads.stateful_sets,
            daemon_sets: workloads.daemon_sets,
            jobs: workloads.jobs,
            cron_jobs: workloads.cron_jobs,
            pods: workloads.pods,
            replica_sets: workloads.replica_sets,
            persistent_volume_claims: unless_refused(claims)?,
            now: Some(now),
            ..Snapshot::default()
        })))
    }

    /// The pods, by name, and the claims' names that `object` (as `written`) owns.
    #[expect(
        clippy::disallowed_types,
        reason = "a plan write carries the raw object of any kind"
    )]
    pub(crate) fn of(&self, object: &serde_json::Value) -> (Vec<PodSummary>, Vec<String>) {
        let Some(root) = key_of(object) else {
            return (Vec::new(), Vec::new());
        };
        let members: BTreeSet<&ObjectKey> = self.graph.members(&root).collect();
        let owned = |key: ObjectKey| members.contains(&key);
        let mut pods: Vec<PodSummary> = self
            .snapshot
            .pods
            .iter()
            .filter(|pod| owned(ObjectKey::of(*pod)))
            .map(|pod| zeabur_graph::pod_summary(&self.snapshot.namespace, pod, self.snapshot.now))
            .collect();
        pods.sort_by(|a, b| a.name.cmp(&b.name));
        let mut claims: Vec<String> = self
            .snapshot
            .persistent_volume_claims
            .iter()
            .filter(|claim| owned(ObjectKey::of(*claim)))
            .filter_map(|claim| claim.metadata.name.clone())
            .collect();
        claims.sort();
        (pods, claims)
    }

    /// Those of `claims` that a pod with a container called `container` mounts.
    pub(crate) fn mounted_with(&self, claims: Vec<String>, container: &str) -> Vec<String> {
        let mounted: BTreeSet<&str> = self
            .snapshot
            .pods
            .iter()
            .filter_map(|pod| pod.spec.as_ref())
            .filter(|spec| spec.containers.iter().any(|c| c.name == container))
            .flat_map(|spec| spec.volumes.iter().flatten())
            .filter_map(|volume| volume.persistent_volume_claim.as_ref())
            .map(|claim| claim.claim_name.as_str())
            .collect();
        claims
            .into_iter()
            .filter(|claim| mounted.contains(claim.as_str()))
            .collect()
    }

    /// The pod called `name`, when one was read.
    pub(crate) fn pod(&self, name: &str) -> Option<&Pod> {
        self.snapshot
            .pods
            .iter()
            .find(|pod| pod.metadata.name.as_deref() == Some(name))
    }
}

/// The key of an operator's object, from the object as written.
#[expect(
    clippy::disallowed_types,
    reason = "a module keeps its object as the operator wrote it"
)]
pub(crate) fn key_of(object: &serde_json::Value) -> Option<ObjectKey> {
    let head = Head::deserialize(object).ok()?;
    Some(ObjectKey::of_meta(
        &head.api_version,
        &head.kind,
        &head.metadata,
    ))
}

/// What a read gave, or nothing when it was refused.
fn unless_refused<T: Default>(read: Result<T, ClusterError>) -> Result<T, ClusterError> {
    match read {
        Err(error) if error.is_refused() => Ok(T::default()),
        read => read,
    }
}
