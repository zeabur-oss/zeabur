//! The planner for deletions: one object of the project, as `kubectl delete` deletes it.
//!
//! - **Which objects.** Any namespaced object of the project the object views list, read as the
//!   person. Refused: Namespaces (`tenant_level`: above a project), RBAC objects (`privilege`),
//!   Gateways (`shared_infrastructure`: every project's routes attach to them), and Endpoints and
//!   `EndpointSlices` (`controller_managed`: the endpoints controllers write them from a Service)
//!   [k8s-endpoints].
//! - **Only the object read.** The write is a `DELETE` whose `DeleteOptions.preconditions` name the
//!   object's `uid` and `resourceVersion` [k8s-delete-options]: an object changed since the plan,
//!   or deleted and made again under the same name, is refused with `409` instead of deleted. A
//!   request may name the `resourceVersion` itself (an Undo of a creation names the version the
//!   creation returned), and is refused when the object has moved past it.
//! - **What goes with it.** Propagation is `Background`, `kubectl delete`'s default: the object
//!   goes at once and the garbage collector deletes what it owns afterwards [k8s-gc]. The plan
//!   lists those dependents from the objects it read, by `ownerReferences` `uid`, owners before
//!   what they own: a Deployment's ReplicaSets and their Pods, a CronJob's Jobs and theirs.
//! - **Objects a tool manages** (Helm, Argo CD, Flux) are refused, naming the tool: Argo CD and
//!   Flux create the object again on their next sync, and a Helm release would still list it, so it
//!   is removed from the chart or the Git repository instead.
//! - **Objects a controller owns** (an `ownerReference` with `controller: true`) are refused,
//!   naming the owner: the controller makes them again (a Deployment its ReplicaSet, a ReplicaSet
//!   its Pods), so deleting or scaling the owner is what removes them. The exception is a Pod:
//!   deleting a Pod its controller owns is how one Pod is replaced, and the plan says a new one
//!   takes its place. A Pod's tool marks are copied from its owner's template, so a controlled Pod
//!   is not refused as managed; the tool manages its owner.
//! - **A PersistentVolumeClaim** may take its data with it: its PersistentVolume's reclaim policy
//!   decides, `Delete` (the volume goes) or `Retain` (it stays, released) [k8s-reclaim]. The plan
//!   names the policy when the person could read the volume, and says it is unknown otherwise.
//! - **A Percona MongoDB** (`PerconaServerMongoDB`) takes its data claims with it, as a
//!   CloudNativePG cluster does through `ownerReferences`. The operator deletes them when the
//!   object carries the finalizer `percona.com/delete-psmdb-pvc` [psmdb-finalizers], and the plan
//!   lists them with what goes with it; without the finalizer the plan deletes each claim itself,
//!   after the object. Backups in object storage stay.
//! - **A `SeaweedFS` store** (`Seaweed`) keeps its claims: the operator's StatefulSets retain them
//!   [seaweed-retain]. The plan deletes each claim itself, after the object.
//! - **A `MariaDB`, a `Dragonfly` and a `MongoDBCommunity`** own a StatefulSet whose claim
//!   templates name no owner [mdb-claims] [dragonfly-claims] [mdbc-claims], so Kubernetes keeps the
//!   claims [k8s-retention]. The plan deletes each claim itself, after the object. With
//!   `persistentVolumeClaimRetentionPolicy.whenDeleted: Delete` on the StatefulSet, Kubernetes
//!   makes it the owner of its claims and deletes them: they are listed with what goes with it.
//! - **A `Cluster` (CloudNativePG) and a `MySQLCluster`** own their claims [cnpg-claims]
//!   [moco-claims], so the garbage collector deletes them.
//! - **Which claims are its own** comes from the StatefulSets that go with the database or the
//!   store, also the one of a `MariaDB`'s `MaxScale`: the claims that their claim templates make
//!   for a replica or a pod they have. A claim that only has a name such a StatefulSet would give,
//!   from an older database or from before it was scaled down, stays unless the person chooses it
//!   (`with`). Any other claim that a pod mounts stays.
//! - **A ConfigMap, Secret or claim in use**: the plan names the workloads that still read or mount
//!   it, whose new pods will not start without it; a claim a pod uses stays until no pod does
//!   [k8s-in-use].
//! - **A service** (a workload deleted with `owned`) takes with it the objects only it uses that
//!   the person chose (`with`; by default all but its claims): its Kubernetes Services, routes,
//!   ConfigMaps, Secrets, claims and egress limit, each deleted the same way after it (the `owned`
//!   module). The workload is not counted among the users of what goes with it.
//! - **An Ingress** takes the Certificates that cert-manager made for it and so owns
//!   [cert-manager-shim], and their Secrets where cert-manager runs with
//!   `--enable-certificate-owner-ref`. A Certificate that a person made stays.
//! - **A NetworkPolicy**'s effect on reachability (which services are no longer isolated, which
//!   connections open) is added by the API, which composes the network-policy module.
//!
//! [k8s-endpoints]: https://kubernetes.io/docs/concepts/services-networking/endpoint-slices/
//! [k8s-delete-options]: https://kubernetes.io/docs/reference/kubernetes-api/common-definitions/delete-options/
//! [k8s-gc]: https://kubernetes.io/docs/concepts/architecture/garbage-collection/
//! [k8s-reclaim]: https://kubernetes.io/docs/concepts/storage/persistent-volumes/#reclaiming
//! [k8s-in-use]: https://kubernetes.io/docs/concepts/storage/persistent-volumes/#storage-object-in-use-protection
//! [psmdb-finalizers]: https://docs.percona.com/percona-operator-for-mongodb/operator.html#metadata
//! [seaweed-retain]: https://github.com/seaweedfs/seaweedfs-operator/blob/seaweedfs-operator-0.1.43/internal/controller/pv_reclaim.go
//! [mdb-claims]: https://github.com/mariadb-operator/mariadb-operator/blob/v26.10.2/pkg/builder/statefulset_builder.go
//! [dragonfly-claims]: https://github.com/dragonflydb/dragonfly-operator/blob/v1.9.0/internal/resources/resources.go
//! [mdbc-claims]: https://github.com/mongodb/mongodb-kubernetes/blob/1.16.0/mongodb-community-operator/controllers/construct/mongodbstatefulset.go
//! [k8s-retention]: https://kubernetes.io/docs/concepts/workloads/controllers/statefulset/#persistentvolumeclaim-retention
//! [cnpg-claims]: https://github.com/cloudnative-pg/cloudnative-pg/blob/v1.30.1/pkg/reconciler/persistentvolumeclaim/build.go
//! [cert-manager-shim]: https://github.com/cert-manager/cert-manager/blob/v1.19.2/pkg/controller/certificate-shim/sync.go
//! [moco-claims]: https://github.com/cybozu-go/moco/blob/v0.37.0/controllers/mysqlcluster_controller.go

use std::collections::BTreeSet;

use k8s_openapi::api::apps::v1::{StatefulSet, StatefulSetSpec};
use k8s_openapi::api::core::v1::{Pod, Volume};
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use serde::Deserialize;
#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
use serde_json::Value;
use zeabur_graph::{
    ObjectKey, OwnerGraph, OwnerObject, Snapshot, Workload, created_by_claim_template, is_ordinal,
};
use zeabur_model::adapters::provenance::{Tool, detect_tool};
use zeabur_model::kernel::names::LABEL_DATABASE;
use zeabur_model::{
    GATEWAY_GROUP, LocalObjectRef, Message, RelationKind, WorkloadKind, WorkloadRef,
};

use crate::change::{ObjectName, PlannedObject, Target, Warning, Write};
use crate::checks::ResourceRef;
use crate::json::{ReadError, list_at, meta_of, read, read_at};
use crate::owned::{Owned, made_for};
use crate::plan::{ErrorKind, PlanError, Planner, Words, Working, error, shown, to_json, yaml};
use crate::rules::managed_code;

fn persistent_volume_claims() -> ResourceRef {
    ResourceRef {
        group: String::new(),
        version: "v1".to_owned(),
        resource: "persistentvolumeclaims".to_owned(),
    }
}

/// Why `resource` is never deleted here, if it is not.
fn refused(resource: &ResourceRef) -> Option<&'static str> {
    match (resource.group.as_str(), resource.resource.as_str()) {
        ("", "namespaces") => Some("tenant_level"),
        ("rbac.authorization.k8s.io", _) => Some("privilege"),
        ("gateway.networking.k8s.io", "gateways" | "gatewayclasses") => {
            Some("shared_infrastructure")
        }
        ("", "endpoints") | ("discovery.k8s.io", "endpointslices") => Some("controller_managed"),
        _ => None,
    }
}

/// The finalizer that has the Percona operator delete a MongoDB's claims with it.
pub const MONGODB_CLAIMS_FINALIZER: &str = "percona.com/delete-psmdb-pvc";

/// The claims of `snapshot` that have the name of a data claim of `PerconaServerMongoDB`
/// `cluster`.
///
/// They are `mongod-data-<cluster>-<replset>-<n>`, from its replica sets' StatefulSets
/// (`-nv-<n>` and `-hidden-<n>` for non-voting and hidden members), and from its config servers
/// (`cfg`) when sharded. A claim a controller owns is left out: it goes with its owner.
#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
fn named_for_mongodb(cluster: &Value, snapshot: &Snapshot) -> Result<Vec<String>, ReadError> {
    let cluster: MongoCluster = read(cluster)?;
    let name = cluster.metadata.name.unwrap_or_default();
    let mut replsets: Vec<&str> = cluster
        .spec
        .replsets
        .iter()
        .filter_map(|r| r.name.as_deref())
        .collect();
    if cluster.spec.sharding.enabled {
        replsets.push("cfg");
    }
    let of_member = |rest: &str| {
        is_ordinal(rest)
            || ["nv-", "hidden-"]
                .iter()
                .any(|p| rest.strip_prefix(p).is_some_and(is_ordinal))
    };
    Ok(snapshot
        .persistent_volume_claims
        .iter()
        .filter(|c| zeabur_graph::controller_of(&c.metadata).is_none())
        .filter_map(|c| c.metadata.name.clone())
        .filter(|claim| {
            replsets.iter().any(|rs| {
                claim
                    .strip_prefix(&format!("mongod-data-{name}-{rs}-"))
                    .is_some_and(of_member)
            })
        })
        .collect())
}

/// The fields of a `PerconaServerMongoDB` that name its data claims.
#[derive(Default, Deserialize)]
struct MongoCluster {
    #[serde(default)]
    metadata: ObjectMeta,
    #[serde(default)]
    spec: MongoSpec,
}

#[derive(Default, Deserialize)]
struct MongoSpec {
    #[serde(default)]
    replsets: Vec<MongoReplset>,
    #[serde(default)]
    sharding: MongoSharding,
    #[serde(default)]
    secrets: MongoSecrets,
}

#[derive(Default, Deserialize)]
struct MongoSecrets {
    users: Option<String>,
}

#[derive(Deserialize)]
struct MongoReplset {
    name: Option<String>,
}

#[derive(Default, Deserialize)]
struct MongoSharding {
    #[serde(default)]
    enabled: bool,
}

/// The claims of `snapshot` that have the name of a data claim of `Seaweed` `store`.
///
/// They are `mount<d>-<store>-volume-<n>` for the volume servers, and
/// `<store>-master-<store>-master-<n>` and `<store>-filer-<store>-filer-<n>` when the master and
/// filer persist.
#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
fn named_for_seaweed(store: &Value, snapshot: &Snapshot) -> Result<Vec<String>, ReadError> {
    let name = meta_of(store)?.name.unwrap_or_default();
    let name = name.as_str();
    let volume = format!("-{name}-volume-");
    let parts = [
        format!("{name}-master-{name}-master-"),
        format!("{name}-filer-{name}-filer-"),
    ];
    Ok(snapshot
        .persistent_volume_claims
        .iter()
        .filter(|c| zeabur_graph::controller_of(&c.metadata).is_none())
        .filter_map(|c| c.metadata.name.clone())
        .filter(|claim| {
            let disk = claim.strip_prefix("mount").and_then(|rest| {
                let (d, rest) = rest.split_once(&volume)?;
                (is_ordinal(d) && is_ordinal(rest)).then_some(())
            });
            disk.is_some()
                || parts
                    .iter()
                    .any(|p| claim.strip_prefix(p.as_str()).is_some_and(is_ordinal))
        })
        .collect())
}

/// The claim templates of the StatefulSet of a `resource` whose claims Kubernetes keeps. The
/// StatefulSet has the name of the object.
///
/// - `MariaDB`: `storage`, and `galera` for the configuration of a Galera member.
/// - `Dragonfly`: `df` for its snapshots, and `tiering` for its data tiering.
/// - `MongoDBCommunity`: `data-volume` and `logs-volume`.
fn claim_templates(resource: &ResourceRef) -> &'static [&'static str] {
    match (resource.group.as_str(), resource.resource.as_str()) {
        ("k8s.mariadb.com", "mariadbs") => &["storage", "galera"],
        ("dragonflydb.io", "dragonflies") => &["df", "tiering"],
        ("mongodbcommunity.mongodb.com", "mongodbcommunity") => &["data-volume", "logs-volume"],
        _ => &[],
    }
}

/// The claims of `snapshot` that have the name of one that `templates` would make for the
/// StatefulSet `set`.
fn named_for_templates(templates: &[&str], set: &str, snapshot: &Snapshot) -> Vec<String> {
    snapshot
        .persistent_volume_claims
        .iter()
        .filter_map(|c| c.metadata.name.clone())
        .filter(|claim| {
            templates
                .iter()
                .any(|template| created_by_claim_template(claim, template, set))
        })
        .collect()
}

/// The claims that hold the data of a database or an object store that is deleted, by name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DataClaims {
    /// The claims that its StatefulSets made and still use.
    pub made: Vec<String>,
    /// The claims that only have the name of one.
    pub named: Vec<String>,
}

/// Whether `claim` has the name that a claim template of StatefulSet `set` gives.
fn of_template(set: &StatefulSet, claim: &str) -> bool {
    let set_name = set.metadata.name.as_deref().unwrap_or_default();
    let spec = set.spec.iter();
    let mut templates = spec.flat_map(|s| s.volume_claim_templates.iter().flatten());
    templates.any(|t| {
        let template = t.metadata.name.as_deref().unwrap_or_default();
        created_by_claim_template(claim, template, set_name)
    })
}

/// Whether `claim` comes from a claim template of StatefulSet `set`, for a replica it has or for
/// one of its `pods`. A claim that a pod mounts and no template made belongs to somebody else.
fn uses_claim(set: &StatefulSet, pods: &[Pod], claim: &str) -> bool {
    let Some(spec) = &set.spec else {
        return false;
    };
    let ordinal = claim.rsplit('-').next().and_then(|n| n.parse().ok());
    let of_replica = ordinal.is_some_and(|n: i32| ordinals(spec).contains(&n));
    let uid = set.metadata.uid.as_deref();
    let mounted = || {
        pods.iter()
            .filter(|pod| made_for(&pod.metadata, uid, None))
            .flat_map(|pod| pod.spec.iter().flat_map(|s| s.volumes.iter().flatten()))
            .filter_map(|v| v.persistent_volume_claim.as_ref())
            .any(|c| c.claim_name == claim)
    };
    of_template(set, claim) && (of_replica || mounted())
}

/// The claims that the pod template of `workload` mounts and those that the claim templates of a
/// StatefulSet make for its replicas, without those that Kubernetes deletes with it.
fn claims_of(workload: Workload<'_>) -> Vec<String> {
    let volumes = workload
        .pod_template()
        .and_then(|t| t.spec.as_ref())
        .into_iter()
        .flat_map(|s| s.volumes.iter().flatten());
    let mut out: Vec<String> = volumes
        .filter_map(|v| Some(v.persistent_volume_claim.as_ref()?.claim_name.clone()))
        .collect();
    let Workload::StatefulSet(set) = workload else {
        return out;
    };
    let Some(spec) = &set.spec else {
        return out;
    };
    let retention = spec.persistent_volume_claim_retention_policy.as_ref();
    if retention.and_then(|r| r.when_deleted.as_deref()) == Some("Delete") {
        return out;
    }
    let set_name = set.metadata.name.as_deref().unwrap_or_default();
    for template in spec.volume_claim_templates.iter().flatten() {
        let template = template.metadata.name.as_deref().unwrap_or_default();
        out.extend(ordinals(spec).map(|n| format!("{template}-{set_name}-{n}")));
    }
    out
}

/// The ordinals of the replicas of a StatefulSet.
fn ordinals(spec: &StatefulSetSpec) -> std::ops::Range<i32> {
    let first = spec.ordinals.as_ref().and_then(|o| o.start).unwrap_or(0);
    // `replicas` is 1 when it is absent.
    first..first.saturating_add(spec.replicas.unwrap_or(1))
}

/// Whether deleting a `resource` leaves data claims that the plan has to delete itself.
fn has_data_claims(resource: &ResourceRef) -> bool {
    matches!(
        (resource.group.as_str(), resource.resource.as_str()),
        ("psmdb.percona.com", "perconaservermongodbs") | ("seaweed.seaweedfs.com", "seaweeds")
    ) || !claim_templates(resource).is_empty()
}

/// The owner references of `snapshot`'s objects and of their `owners` of other kinds.
fn owner_graph(snapshot: &Snapshot, owners: &[OwnerObject]) -> OwnerGraph {
    let mut graph = OwnerGraph::new(snapshot);
    for owner in owners {
        graph.insert_object(&owner.api_version, &owner.kind, &owner.metadata);
    }
    graph
}

/// The data claims of `object`, a `resource` that is deleted. A claim that the garbage collector
/// deletes with it is not among them.
///
/// `owners` are those the StatefulSets name: the one of a `MariaDB`'s `MaxScale` is owned through
/// the `MaxScale`.
///
/// # Errors
///
/// When `object` does not read as its kind.
#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
pub fn data_claims(
    resource: &ResourceRef,
    object: &Value,
    snapshot: &Snapshot,
    owners: &[OwnerObject],
) -> Result<DataClaims, ReadError> {
    if !has_data_claims(resource) {
        return Ok(DataClaims::default());
    }
    let meta = meta_of(object)?;
    let named = match (resource.group.as_str(), resource.resource.as_str()) {
        ("psmdb.percona.com", "perconaservermongodbs") => named_for_mongodb(object, snapshot)?,
        ("seaweed.seaweedfs.com", "seaweeds") => named_for_seaweed(object, snapshot)?,
        _ => named_for_templates(
            claim_templates(resource),
            meta.name.as_deref().unwrap_or_default(),
            snapshot,
        ),
    };
    let kind = read_at::<String>(object, "/kind")?.unwrap_or_default();
    let graph = owner_graph(snapshot, owners);
    let gone = graph.deleted_with(&ObjectKey::of_meta(&resource.api_version(), &kind, &meta));
    let collected = |claim: &str| {
        gone.iter()
            .any(|key| key.kind == "PersistentVolumeClaim" && key.name == claim)
    };
    let sets: Vec<&StatefulSet> = snapshot
        .stateful_sets
        .iter()
        .filter(|set| gone.contains(&&ObjectKey::of(*set)))
        .collect();
    let (made, others): (Vec<String>, Vec<String>) = snapshot
        .persistent_volume_claims
        .iter()
        .filter(|c| zeabur_graph::controller_of(&c.metadata).is_none())
        .filter_map(|c| c.metadata.name.clone())
        .filter(|claim| !collected(claim))
        .partition(|claim| {
            sets.iter()
                .any(|set| uses_claim(set, &snapshot.pods, claim))
        });
    let named = others
        .into_iter()
        .filter(|claim| named.contains(claim) || sets.iter().any(|set| of_template(set, claim)))
        .collect();
    Ok(DataClaims { made, named })
}

/// Whether the operator deletes the data claims of the object of `meta` itself.
fn operator_deletes_claims(meta: &ObjectMeta) -> bool {
    meta.finalizers
        .iter()
        .flatten()
        .any(|f| f == MONGODB_CLAIMS_FINALIZER)
}

/// What the Percona operator deletes with the MongoDB `cluster` whose claims finalizer is set: the
/// claims with the labels of the cluster, whatever their name, and the Secrets of its users and
/// keys [psmdb-finalizer-code]. A Secret that Zeabur made for it is listed with those.
///
/// [psmdb-finalizer-code]: https://github.com/percona/percona-server-mongodb-operator/blob/v1.24.0/pkg/controller/perconaservermongodb/finalizers.go
#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
fn deleted_by_percona(snapshot: &Snapshot, cluster: &Value) -> Result<Vec<ObjectName>, ReadError> {
    let cluster: MongoCluster = read(cluster)?;
    let name = cluster.metadata.name.unwrap_or_default();
    let labels = [
        ("app.kubernetes.io/name", "percona-server-mongodb"),
        ("app.kubernetes.io/part-of", "percona-server-mongodb"),
        (
            "app.kubernetes.io/managed-by",
            "percona-server-mongodb-operator",
        ),
        ("app.kubernetes.io/instance", name.as_str()),
    ];
    let of_cluster = |meta: &ObjectMeta| labels.iter().all(|l| made_for(meta, None, Some(*l)));
    let claims = snapshot
        .persistent_volume_claims
        .iter()
        .filter(|c| of_cluster(&c.metadata))
        .filter_map(|c| c.metadata.name.as_deref())
        .map(|claim| ObjectName::of("PersistentVolumeClaim", claim));
    let secrets = [
        cluster.spec.secrets.users.unwrap_or_default(),
        format!("internal-{name}"),
        format!("internal-{name}-users"),
        format!("{name}-mongodb-encryption-key"),
    ];
    let secrets = secrets
        .iter()
        .filter_map(|secret| snapshot.secret(secret))
        .filter(|s| !made_for(&s.metadata, None, Some((LABEL_DATABASE, &name))))
        .filter_map(|s| s.metadata.name.as_deref())
        .map(|secret| ObjectName::of("Secret", secret));
    Ok(claims.chain(secrets).collect())
}

impl Planner<'_> {
    /// Refuses the deletion of `name` when it is no longer the object with `uid`, which the person
    /// saw. A new `resourceVersion` is not enough to tell: each status update makes one.
    pub(crate) fn refuse_replaced(
        &self,
        resource: &ResourceRef,
        name: &str,
        uid: &str,
    ) -> Result<(), PlanError> {
        let object = self.deletable_object(resource, name)?;
        if meta_of(&object).is_ok_and(|meta| meta.uid.as_deref() == Some(uid)) {
            return Ok(());
        }
        Err(PlanError {
            words: Some(Box::new(Words {
                summary: Message::new("problem.summary.delete.replaced").with("name", name),
                fix: Message::new("problem.delete.fix.replaced"),
            })),
            ..error(
                ErrorKind::Conflict,
                "replaced",
                format!("{name} was deleted, and a new object has its name."),
            )
        })
    }

    pub(crate) fn delete(
        &mut self,
        resource: &ResourceRef,
        name: &str,
        expected: Option<&str>,
    ) -> Result<(), PlanError> {
        self.delete_object(resource, name, expected, None)
    }

    pub(crate) fn delete_object(
        &mut self,
        resource: &ResourceRef,
        name: &str,
        expected: Option<&str>,
        replaced_patch: Option<usize>,
    ) -> Result<(), PlanError> {
        if let Some(reason) = refused(resource) {
            return Err(error(
                ErrorKind::Invalid,
                reason,
                format!("{} cannot be deleted here ({reason}).", resource.resource),
            ));
        }
        let object = match replaced_patch.and_then(|i| self.objects.get(i)?.original.clone()) {
            Some(original) => original,
            None => self.deletable_object(resource, name)?,
        };
        let data_claims = data_claims(
            resource,
            &object,
            self.input.snapshot,
            self.input.reads.owners,
        )?;
        let meta = meta_of(&object)?;
        let kind = read_at::<String>(&object, "/kind")?.unwrap_or_default();
        if kind == "Service" {
            self.refuse_unreadable_routes("whether it sends to this Service")?;
        }
        let namespace = &self.input.snapshot.namespace;
        if meta.namespace.as_deref() != Some(namespace.as_str()) {
            return Err(error(
                ErrorKind::Invalid,
                "other_namespace",
                format!("{kind} {name} is not an object of project {namespace}."),
            ));
        }
        let Some(version) = meta.resource_version.as_deref() else {
            return Err(error(
                ErrorKind::Invalid,
                "unreadable_object",
                format!("{kind} {name} has no resourceVersion."),
            ));
        };
        let target = Target {
            api_version: resource.api_version(),
            kind: kind.clone(),
            plural: resource.resource.clone(),
            name: name.to_owned(),
        };
        let done = self
            .resume
            .iter()
            .any(|o| o.deletion_done(&target, meta.uid.as_deref()));
        if let Some(expected) = expected
            && expected != version
            && !done
        {
            return Err(error(
                ErrorKind::Conflict,
                "changed_since",
                format!("{kind} {name} changed after version {expected}; review it again."),
            ));
        }
        self.check_owner(&meta, &kind, name)?;
        let existing = self.objects.iter().position(|w| w.target == target);
        if existing != replaced_patch {
            return Err(deleted_and_changed(&kind, name));
        }
        let deletion = Working {
            target,
            original: Some(object.clone()),
            current: object.clone(),
            operations: Vec::new(),
            deleted: true,
        };
        match existing.and_then(|index| self.objects.get_mut(index)) {
            Some(working) => *working = deletion,
            None => self.objects.push(deletion),
        }
        self.deletion_effects(ObjectName::of(&kind, name), &object, &meta, &data_claims)
    }

    fn check_owner(&mut self, meta: &ObjectMeta, kind: &str, name: &str) -> Result<(), PlanError> {
        let controller = zeabur_graph::controller_of(meta);
        match controller {
            Some(owner) if kind == "Pod" => self.warnings.push(Warning::PodReplaced {
                pod: name.to_owned(),
                owner: ObjectName {
                    kind: owner.kind.clone(),
                    name: owner.name.clone(),
                },
            }),
            // A CronJob does not make a deleted Job again.
            Some(owner) if kind == "Job" && owner.kind == "CronJob" => {}
            Some(owner) => {
                return Err(error(
                    ErrorKind::Conflict,
                    "owned_by_controller",
                    format!(
                        "{kind} {name} belongs to {} {}, which would make it again; delete or \
                         scale {} {} instead.",
                        owner.kind, owner.name, owner.kind, owner.name
                    ),
                ));
            }
            None => refuse_managed_deletion(meta, kind, name)?,
        }
        Ok(())
    }

    #[expect(
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    fn deletion_effects(
        &mut self,
        this: ObjectName,
        root: &Value,
        meta: &ObjectMeta,
        data_claims: &DataClaims,
    ) -> Result<(), PlanError> {
        let api_version = read_at::<String>(root, "/apiVersion")?.unwrap_or_default();
        let kind = this.kind.as_str();
        let name = &this.name;
        let mut dependents = self.dependents(&this, &api_version, meta);
        let operator_deletes_claims = operator_deletes_claims(meta);
        if operator_deletes_claims {
            for object in deleted_by_percona(self.input.snapshot, root)? {
                if !dependents.contains(&object) {
                    dependents.push(object);
                }
            }
        }
        if !dependents.is_empty() {
            self.warnings.push(Warning::DeletesDependents {
                target: this.clone(),
                dependents,
            });
        }
        if let Some(workload) = WorkloadKind::parse(kind) {
            self.impact.insert(WorkloadRef {
                kind: workload,
                name: name.to_owned(),
            });
        }
        if kind == "PersistentVolumeClaim" {
            self.claim_data_warning(&this)?;
        }
        if !operator_deletes_claims {
            for claim in &data_claims.made {
                self.delete_data_claim(claim)?;
            }
        }
        let mut users: Vec<WorkloadRef> = Vec::new();
        for workload in self.users(&this) {
            if !self.deletes(workload.kind.as_str(), &workload.name)
                && !self.goes_with_its_owner(&workload)?
                && self.still_mounts(&workload, &this)?
            {
                users.push(workload);
            }
        }
        if !users.is_empty() {
            self.impact.extend(users.iter().cloned());
            self.warnings.push(Warning::StillUsed {
                target: this,
                workloads: users,
            });
        }
        Ok(())
    }

    /// A `delete` change: the object, then, with `owned`, what only the service uses, as `with`
    /// chooses.
    pub(crate) fn delete_change(
        &mut self,
        resource: &ResourceRef,
        name: &str,
        expected: Option<&str>,
        owned: bool,
        with: Option<&[ObjectName]>,
    ) -> Result<(), PlanError> {
        let workload = crate::owned::workload_of(resource, name);
        if with.is_some() && !(owned && (workload.is_some() || has_data_claims(resource))) {
            return Err(error(
                ErrorKind::BadRequest,
                "with_without_service",
                "`with` chooses what goes with a workload, an object store or a database deleted \
                 with `owned`.",
            ));
        }
        self.delete(resource, name, expected)?;
        self.offer_data_claims(resource, name, with)?;
        // Any other database owns its claims, so they go with it.
        if (owned && workload.is_some()) || has_data_claims(resource) {
            self.name_unlisted_claims(resource, name)?;
        }
        match workload {
            Some(workload) if owned => self.delete_owned(&workload, with),
            None if owned => self.delete_made(resource, name),
            _ => Ok(()),
        }
    }

    /// Names the claims that stay after `name`, a `resource`, because the person may not list
    /// claims: those the pod templates that go with it mount.
    fn name_unlisted_claims(
        &mut self,
        resource: &ResourceRef,
        name: &str,
    ) -> Result<(), PlanError> {
        let claims = persistent_volume_claims().resource;
        if !self
            .input
            .reads
            .unreadable
            .iter()
            .any(|u| u.resource() == claims)
        {
            return Ok(());
        }
        let object = self.deletable_object(resource, name)?;
        let meta = meta_of(&object)?;
        if operator_deletes_claims(&meta) {
            return Ok(());
        }
        let target = ObjectName {
            kind: read_at::<String>(&object, "/kind")?.unwrap_or_default(),
            name: name.to_owned(),
        };
        let graph = owner_graph(self.input.snapshot, self.input.reads.owners);
        let key = ObjectKey::of_meta(&resource.api_version(), &target.kind, &meta);
        let mut goes = graph.deleted_with(&key);
        goes.push(&key);
        let mounted: BTreeSet<String> = zeabur_graph::workloads(self.input.snapshot)
            .into_iter()
            .filter(|workload| goes.contains(&&workload.key()))
            .flat_map(claims_of)
            .collect();
        if !mounted.is_empty() {
            self.warnings.push(Warning::ClaimsUnlisted {
                target,
                claims: mounted.into_iter().collect(),
            });
        }
        Ok(())
    }

    /// Deletes, after root `name`, the claims that only have the name of its data claims and that
    /// `with` chooses, and names the others.
    fn offer_data_claims(
        &mut self,
        resource: &ResourceRef,
        name: &str,
        with: Option<&[ObjectName]>,
    ) -> Result<(), PlanError> {
        if !has_data_claims(resource) {
            return Ok(());
        }
        let object = self.deletable_object(resource, name)?;
        if operator_deletes_claims(&meta_of(&object)?) {
            return Ok(());
        }
        let claims = Owned {
            offered: data_claims(
                resource,
                &object,
                self.input.snapshot,
                self.input.reads.owners,
            )?
            .named
            .into_iter()
            .map(|claim| (persistent_volume_claims(), claim))
            .collect(),
            ..Owned::default()
        };
        let (chosen, stays) = claims.choose(with);
        for (resource, claim) in &chosen {
            self.delete(resource, claim, None)?;
        }
        if !chosen.is_empty() {
            self.warnings.push(Warning::DeletesOwned {
                target: ObjectName {
                    kind: read_at::<String>(&object, "/kind")?.unwrap_or_default(),
                    name: name.to_owned(),
                },
                objects: chosen
                    .iter()
                    .map(|(_, claim)| ObjectName::of("PersistentVolumeClaim", claim))
                    .collect(),
            });
        }
        self.warnings.extend(stays);
        Ok(())
    }

    /// Deletes, after `workload`, the objects only it uses that `with` chooses, and names what
    /// it uses that stays (the `owned` module).
    fn delete_owned(
        &mut self,
        workload: &WorkloadRef,
        with: Option<&[ObjectName]>,
    ) -> Result<(), PlanError> {
        let name = workload.name.as_str();
        self.refuse_unreadable_routes("which Services it sends to")?;
        let mut owned = crate::owned::owned(
            self.input.snapshot,
            &self.evidence,
            self.input.http_routes,
            workload,
        );
        crate::ip_limits::offer_policy(self, name, &mut owned)?;
        if self.input.reads.builds_refused && !self.warnings.contains(&Warning::BuildsUnknown) {
            self.warnings.push(Warning::BuildsUnknown);
        }
        self.offer_builds(workload, &mut owned)?;
        let (chosen, stays) = owned.choose(with);
        let at = self.warnings.len();
        let mut objects = Vec::new();
        for (resource, object) in &chosen {
            let kind = crate::owned::kind_of(resource);
            if self.deletes(kind, object) {
                continue;
            }
            if kind == "Build" {
                self.delete_build(object)?;
            } else {
                self.delete(resource, object, None)?;
            }
            objects.push(ObjectName::of(kind, object));
        }
        if !objects.is_empty() {
            self.warnings.insert(
                at,
                Warning::DeletesOwned {
                    target: ObjectName::of(workload.kind.as_str(), name),
                    objects,
                },
            );
        }
        self.warnings.extend(stays);
        Ok(())
    }

    /// Deletes what Zeabur made for root `name` and nothing else names, after the root itself,
    /// and names what stays (the `made` module).
    #[expect(
        clippy::disallowed_methods,
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    fn delete_made(&mut self, resource: &ResourceRef, name: &str) -> Result<(), PlanError> {
        let Some(reads) = self.input.reads.made else {
            return Ok(());
        };
        let made = crate::made::made(reads, resource, name)?;
        let at = self.warnings.len();
        let mut objects = Vec::new();
        for (resource, object) in &made.deleted {
            let kind = self.deletable_object(resource, object).map(|o| {
                o.get("kind")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned()
            })?;
            if self.deletes(&kind, object) {
                continue;
            }
            self.delete(resource, object, None)?;
            objects.push(ObjectName::of(&kind, object));
        }
        if !objects.is_empty() {
            let kind = self
                .objects
                .iter()
                .find(|w| {
                    w.deleted && w.target.plural == resource.resource && w.target.name == name
                })
                .map_or_else(String::new, |w| w.target.kind.clone());
            self.warnings.insert(
                at,
                Warning::DeletesOwned {
                    target: ObjectName::of(&kind, name),
                    objects,
                },
            );
        }
        self.warnings.extend(made.warnings);
        Ok(())
    }

    /// Whether the plan deletes object `kind` `name`.
    pub(crate) fn deletes(&self, kind: &str, name: &str) -> bool {
        self.objects
            .iter()
            .any(|w| w.deleted && w.target.kind == kind && w.target.name == name)
    }

    /// Whether the plan deletes an object that owns `workload`, so the garbage collector deletes
    /// the workload.
    fn goes_with_its_owner(&self, workload: &WorkloadRef) -> Result<bool, PlanError> {
        let workload = self.workload(workload)?;
        for deleted in self.objects.iter().filter(|w| w.deleted) {
            let owner = meta_of(&deleted.current)?;
            if made_for(workload.meta(), owner.uid.as_deref(), None) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Whether `workload` still mounts claim `target` after the changes before this one. An
    /// earlier `removeVolume` in the plan stops the mount.
    fn still_mounts(&self, workload: &WorkloadRef, target: &ObjectName) -> Result<bool, ReadError> {
        if target.kind != "PersistentVolumeClaim" {
            return Ok(true);
        }
        let Some(working) = self
            .objects
            .iter()
            .find(|o| o.target.kind == workload.kind.as_str() && o.target.name == workload.name)
        else {
            return Ok(true);
        };
        Ok(list_at::<Volume>(
            &working.current,
            &format!(
                "{}/spec/volumes",
                crate::json::pointer(workload.kind.pod_template_path())
            ),
        )?
        .iter()
        .any(|v| {
            v.persistent_volume_claim
                .as_ref()
                .is_some_and(|c| c.claim_name == target.name)
        }))
    }

    fn claim_data_warning(&mut self, claim: &ObjectName) -> Result<(), PlanError> {
        let read = self
            .input
            .snapshot
            .persistent_volume_claim(&claim.name)
            .and_then(|c| c.spec.as_ref())
            .and_then(|s| s.volume_name.clone());
        let volume = match read {
            Some(volume) => Some(volume),
            None => claimed_volume(&self.objects, claim)?,
        };
        let reclaim_policy = volume
            .as_ref()
            .and_then(|v| self.input.reads.reclaim_policies.get(v))
            .cloned();
        self.warnings.push(Warning::ClaimDataMayBeLost {
            claim: claim.name.clone(),
            volume,
            reclaim_policy,
        });
        Ok(())
    }

    /// Deletes claim `name` with the database whose data it holds; the database's pods are
    /// going too, so the claim is not said to be still used.
    fn delete_data_claim(&mut self, name: &str) -> Result<(), PlanError> {
        let target = Target {
            api_version: "v1".to_owned(),
            kind: "PersistentVolumeClaim".to_owned(),
            plural: "persistentvolumeclaims".to_owned(),
            name: name.to_owned(),
        };
        if let Some(working) = self.objects.iter().find(|w| w.target == target) {
            return if working.deleted {
                Ok(())
            } else {
                Err(deleted_and_changed(&target.kind, name))
            };
        }
        let Some(claim) = self.input.snapshot.persistent_volume_claim(name) else {
            return Ok(());
        };
        let object = to_json(claim)?;
        self.objects.push(Working {
            target,
            original: Some(object.clone()),
            current: object,
            operations: Vec::new(),
            deleted: true,
        });
        self.claim_data_warning(&ObjectName {
            kind: "PersistentVolumeClaim".to_owned(),
            name: name.to_owned(),
        })
    }

    /// The object to delete, as read; one the plan did not read alone (a ConfigMap or Secret
    /// the person may list but not get, or what a service is deleted with) comes from the
    /// project's objects (a Secret without its values).
    #[expect(
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    pub(crate) fn deletable_object(
        &self,
        resource: &ResourceRef,
        name: &str,
    ) -> Result<Value, PlanError> {
        let fetched = self
            .input
            .reads
            .objects
            .iter()
            .find(|f| &f.resource == resource && f.name == name)
            .map(|f| f.object.clone());
        let listed = match (resource.group.as_str(), resource.resource.as_str()) {
            ("", "configmaps") => self
                .input
                .snapshot
                .config_map(name)
                .map(to_json)
                .transpose()?,
            ("", "secrets") => self.input.snapshot.secret(name).map(to_json).transpose()?,
            ("", "services") => self
                .input
                .snapshot
                .services
                .iter()
                .find(|o| o.metadata.name.as_deref() == Some(name))
                .map(to_json)
                .transpose()?,
            ("networking.k8s.io", "ingresses") => self
                .input
                .snapshot
                .ingresses
                .iter()
                .find(|o| o.metadata.name.as_deref() == Some(name))
                .map(to_json)
                .transpose()?,
            ("batch", "jobs") => self
                .input
                .snapshot
                .jobs
                .iter()
                .find(|o| o.metadata.name.as_deref() == Some(name))
                .map(to_json)
                .transpose()?,
            ("", "persistentvolumeclaims") => self
                .input
                .snapshot
                .persistent_volume_claim(name)
                .map(to_json)
                .transpose()?,
            ("gateway.networking.k8s.io", "httproutes") => self
                .input
                .http_routes
                .iter()
                .find(|r| r.metadata.name.as_deref() == Some(name))
                .map(crate::plan::route_json),
            _ => None,
        };
        let made = || {
            self.input
                .reads
                .made
                .into_iter()
                .flat_map(|m| &m.objects)
                .find(|f| &f.resource == resource && f.name == name)
                .map(|f| f.object.clone())
        };
        // A listed object is typed, so it carries its `apiVersion` and `kind`: k8s-openapi writes
        // them whenever it serialises one.
        fetched.or(listed).or_else(made).ok_or_else(|| {
            error(
                ErrorKind::NotFound,
                "unknown_object",
                format!("There is no {} named {name}.", resource.resource),
            )
        })
    }

    /// What the garbage collector deletes after `target`, a `kind` of `api_version` with
    /// `meta`: what it owns in the owner graph, with the `ReplicaSets` and routes, and
    /// what those own, owners first. A Deployment's pods are among them only when its
    /// `ReplicaSets` could be read: no pod is tied to it by its labels.
    fn dependents(
        &self,
        target: &ObjectName,
        api_version: &str,
        meta: &ObjectMeta,
    ) -> Vec<ObjectName> {
        let snapshot = self.input.snapshot;
        let mut graph = owner_graph(snapshot, self.input.reads.owners);
        for set in &snapshot.replica_sets {
            graph.insert_object("apps/v1", "ReplicaSet", set);
        }
        let route_api_version = format!("{GATEWAY_GROUP}/v1");
        for route in self.input.http_routes {
            graph.insert_object(&route_api_version, "HTTPRoute", &route.metadata);
        }
        let key = ObjectKey::of_meta(api_version, &target.kind, meta);
        graph
            .deleted_with(&key)
            .into_iter()
            .map(|key| ObjectName::of(&key.kind, &key.name))
            .collect()
    }

    /// The workloads that read ConfigMap or Secret `target` (into variables or as files) or
    /// mount claim `target`, also one their claim templates made.
    pub(crate) fn users(&self, target: &ObjectName) -> Vec<WorkloadRef> {
        if !matches!(
            target.kind.as_str(),
            "ConfigMap" | "Secret" | "PersistentVolumeClaim"
        ) {
            return Vec::new();
        }
        let object = LocalObjectRef::new("", &target.kind, &target.name);
        let used: BTreeSet<&WorkloadRef> = self
            .evidence
            .relations_to(&object)
            .filter(|r| match r.kind {
                RelationKind::EnvReference
                | RelationKind::EnvImport
                | RelationKind::Volume
                | RelationKind::ClaimTemplate => true,
                RelationKind::ImagePullSecret
                | RelationKind::Selector
                | RelationKind::Route
                | RelationKind::ScaleTarget
                | RelationKind::Owner
                | RelationKind::ThroughOwner
                | RelationKind::Declared => false,
            })
            .map(|r| &r.workload)
            .collect();
        used.into_iter().cloned().collect()
    }
}

/// The volume the working PersistentVolumeClaim `name` is bound to.
fn claimed_volume(objects: &[Working], name: &ObjectName) -> Result<Option<String>, ReadError> {
    objects
        .iter()
        .find(|w| w.target.kind == name.kind && w.target.name == name.name)
        .map_or(Ok(None), |w| read_at(&w.current, "/spec/volumeName"))
}

/// Refuses deleting an object Helm, Argo CD or Flux manages.
fn refuse_managed_deletion(meta: &ObjectMeta, kind: &str, name: &str) -> Result<(), PlanError> {
    detect_tool(meta).map_or(Ok(()), |tool| {
        let place = match tool {
            Tool::Helm => "the release's chart or values",
            Tool::ArgoCd | Tool::Flux => "its Git repository",
        };
        Err(PlanError {
            managed_by: Some(tool),
            ..error(
                ErrorKind::Conflict,
                managed_code(tool),
                format!(
                    "{kind} {name} is managed by {}, which would make it again or still list it; \
                     remove it from {place} instead.",
                    tool.name(),
                ),
            )
        })
    })
}

fn deleted_and_changed(kind: &str, name: &str) -> PlanError {
    error(
        ErrorKind::BadRequest,
        "deleted_and_changed",
        format!("A plan cannot both change and delete {kind} {name}."),
    )
}

/// The planned deletion of `working`.
pub(crate) fn deletion(working: Working) -> Result<PlannedObject, PlanError> {
    if !working.operations.is_empty() {
        return Err(deleted_and_changed(
            &working.target.kind,
            &working.target.name,
        ));
    }
    let meta = working
        .original
        .as_ref()
        .map(meta_of)
        .transpose()?
        .unwrap_or_default();
    let uid = meta.uid;
    let resource_version = meta.resource_version.unwrap_or_default();
    let before = working.original.as_ref().map(shown);
    Ok(PlannedObject {
        before_yaml: yaml(before.as_ref()),
        before,
        after: None,
        after_yaml: None,
        changes: Vec::new(),
        owners: Vec::new(),
        resource_version: Some(resource_version.clone()),
        uid: uid.clone(),
        write: Write::Delete {
            uid,
            resource_version: Some(resource_version),
        },
        change: None,
        warnings: Vec::new(),
        waits: false,
        raw_before: None,
        fills: Vec::new(),
        after_from_dry_run: false,
        conflicts: Vec::new(),
        target: working.target,
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_database_that_does_not_read_has_no_guessed_claims() {
        let mongodb = ResourceRef {
            group: "psmdb.percona.com".to_owned(),
            version: "v1".to_owned(),
            resource: "perconaservermongodbs".to_owned(),
        };
        let cluster = json!({"metadata": {"name": "db"}, "spec": {"replsets": "rs0"}});
        assert!(data_claims(&mongodb, &cluster, &Snapshot::default(), &[]).is_err());
        let seaweed = ResourceRef {
            group: "seaweed.seaweedfs.com".to_owned(),
            version: "v1".to_owned(),
            resource: "seaweeds".to_owned(),
        };
        let store = json!({"metadata": {"name": ["files"]}});
        assert!(data_claims(&seaweed, &store, &Snapshot::default(), &[]).is_err());
    }
}
