//! What a database or object store owns: the pods and claims whose owner references lead up to
//! its object ([`OwnerGraph::members`]), whatever their labels.
//!
//! The project's workloads, pods and claims are read once, as the person. A refused read leaves
//! what it would have given out.

use std::collections::BTreeSet;

use serde::Deserialize;
use zeabur_graph::{ObjectKey, OwnerGraph, Snapshot};
use zeabur_kube::k8s_openapi::api::core::v1::{PersistentVolumeClaim, Pod};
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_kube::k8s_openapi::jiff::Timestamp;
use zeabur_kube::{Cluster, ClusterError, ClusterExt, NamespaceObjects};
use zeabur_model::PodSummary;

/// The project's objects that an operator's object can own.
pub(crate) struct Members {
    snapshot: Snapshot,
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

impl Members {
    pub(crate) async fn read(
        cluster: &dyn Cluster,
        project: &str,
        now: Timestamp,
    ) -> Result<Self, ClusterError> {
        let (workloads, claims) = futures_util::join!(
            cluster.namespace_workloads(project),
            cluster.list::<PersistentVolumeClaim>(Some(project)),
        );
        let workloads = match workloads {
            Ok(workloads) => workloads,
            Err(error) if error.is_refused() => NamespaceObjects::default(),
            Err(error) => return Err(error),
        };
        let claims = match claims {
            Ok(claims) => claims,
            Err(error) if error.is_refused() => Vec::new(),
            Err(error) => return Err(error),
        };
        let snapshot = Snapshot {
            namespace: project.to_owned(),
            deployments: workloads.deployments,
            stateful_sets: workloads.stateful_sets,
            daemon_sets: workloads.daemon_sets,
            jobs: workloads.jobs,
            cron_jobs: workloads.cron_jobs,
            pods: workloads.pods,
            persistent_volume_claims: claims,
            now: Some(now),
            ..Snapshot::default()
        };
        let graph = OwnerGraph::new(&snapshot);
        Ok(Self { snapshot, graph })
    }

    /// The pods, by name, and the claims' names that `object` (as `written`) owns.
    pub(crate) fn of(&self, object: &serde_json::Value) -> (Vec<PodSummary>, Vec<String>) {
        let Ok(head) = Head::deserialize(object) else {
            return (Vec::new(), Vec::new());
        };
        let root = ObjectKey::of_meta(&head.api_version, &head.kind, &head.metadata);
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

    /// The pod called `name`, when one was read.
    pub(crate) fn pod(&self, name: &str) -> Option<&Pod> {
        self.snapshot
            .pods
            .iter()
            .find(|pod| pod.metadata.name.as_deref() == Some(name))
    }
}
