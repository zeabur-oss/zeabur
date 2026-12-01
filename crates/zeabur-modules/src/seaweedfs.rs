//! The `SeaweedFS` Operator: S3-compatible object storage from `Seaweed` objects, with buckets and
//! access keys as objects of their own [sw-api].
//!
//! A `Seaweed` runs a master, volume servers, a filer and an S3 gateway. The operator labels
//! each pod with `app.kubernetes.io/name: seaweedfs` and `app.kubernetes.io/instance: <name>`.
//! The gateway is the Service `<name>-s3`, on port 8333 unless `spec.s3.port` says otherwise. The
//! status counts the replicas of each part, and sets `observedGeneration` and the `Ready`
//! condition [sw-status], which the kstatus generic rule reads [kstatus-generic].
//!
//! Access goes through the gateway's embedded IAM. An `S3Identity` is a user; an `S3Credentials`
//! gives it an access key, which the operator writes to a Secret (`accessKey` and `secretKey`,
//! named after the `S3Credentials`). A `Bucket` grants actions on itself to users in
//! `spec.access`, and keeps its contents when the object goes unless `spec.reclaimPolicy` is
//! `Delete`.
//!
//! [sw-api]: https://github.com/seaweedfs/seaweedfs-operator/tree/seaweedfs-operator-0.1.43/api/v1
//! [sw-status]: https://github.com/seaweedfs/seaweedfs-operator/blob/seaweedfs-operator-0.1.43/internal/controller/seaweed_controller.go
//! [kstatus-generic]: https://github.com/kubernetes-sigs/cli-utils/blob/v0.37.2/pkg/kstatus/status/generic.go

pub mod crd;

use k8s_openapi::apimachinery::pkg::util::intstr::IntOrString;
use k8s_openapi::jiff::Timestamp;
use kube::Resource;
use serde::Serialize;
use serde_json::{Value, json};
use utoipa::ToSchema;
use zeabur_model::readiness::{self, Condition, GenericStatus, Reason, Status};

use self::crd::buckets::{
    Bucket as BucketObject, BucketReclaimPolicy, BucketStatusConditionsStatus,
};
use self::crd::s3credentials::S3Credentials;
use self::crd::s3identities::S3Identity;
use self::crd::s3policies::S3Policy;
use self::crd::s3policybindings::S3PolicyBinding;
use self::crd::seaweeds::{Seaweed, SeaweedStatusConditionsStatus};
use crate::databases::{self, Connection, State};
use crate::{Module, Read, filled, wire_name};

/// The module.
pub static MODULE: Module = Module {
    id: "seaweedfs-operator",
    component: Some("seaweedfs-operator"),
    capability: "object-storage",
    reads: &[
        SEAWEEDS,
        BUCKETS,
        CREDENTIALS,
        IDENTITIES,
        POLICIES,
        BINDINGS,
    ],
    http: &[],
};

/// `seaweed.seaweedfs.com/v1` `S3Identity`, in the project's namespace.
pub const IDENTITIES: Read = Read {
    group: "seaweed.seaweedfs.com",
    version: "v1",
    resource: "s3identities",
    kind: "S3Identity",
};

/// `seaweed.seaweedfs.com/v1` `S3Policy`, in the project's namespace.
pub const POLICIES: Read = Read {
    group: "seaweed.seaweedfs.com",
    version: "v1",
    resource: "s3policies",
    kind: "S3Policy",
};

/// `seaweed.seaweedfs.com/v1` `S3PolicyBinding`, in the project's namespace.
pub const BINDINGS: Read = Read {
    group: "seaweed.seaweedfs.com",
    version: "v1",
    resource: "s3policybindings",
    kind: "S3PolicyBinding",
};

const API_VERSION: &str = "seaweed.seaweedfs.com/v1";

/// `seaweed.seaweedfs.com/v1` `Seaweed`, in the project's namespace.
pub const SEAWEEDS: Read = Read {
    group: "seaweed.seaweedfs.com",
    version: "v1",
    resource: "seaweeds",
    kind: "Seaweed",
};

/// `seaweed.seaweedfs.com/v1` `Bucket`, in the project's namespace.
pub const BUCKETS: Read = Read {
    group: "seaweed.seaweedfs.com",
    version: "v1",
    resource: "buckets",
    kind: "Bucket",
};

/// `seaweed.seaweedfs.com/v1` `S3Credentials`, in the project's namespace.
pub const CREDENTIALS: Read = Read {
    group: "seaweed.seaweedfs.com",
    version: "v1",
    resource: "s3credentials",
    kind: "S3Credentials",
};

/// One bucket.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = SeaweedBucket)]
pub struct Bucket {
    /// The `Bucket` object.
    pub origin: zeabur_model::Origin,
    /// The object's name.
    pub name: String,
    /// The S3 bucket name.
    pub s3_name: String,
    /// `Pending`, `Ready`, `Failed` or `Terminating`, as the operator says.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phase: Option<String>,
    /// The message of a condition that is not true, when there is one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// The bytes stored, as last counted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub used_bytes: Option<i64>,
    /// The objects stored, as last counted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub objects: Option<i64>,
    /// Deleting the object deletes the bucket and its contents.
    pub deletes_contents: bool,
}

/// The access key services use, from an `S3Credentials` of the store.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = SeaweedAccessKey)]
pub struct AccessKey {
    /// The `S3Credentials` object's name.
    pub name: String,
    /// The IAM user it belongs to.
    pub user: String,
    /// The access key ID, once the operator made it; it is not secret.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// `Pending`, `Ready`, `Failed` or `Terminating`, as the operator says.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phase: Option<String>,
}

/// One object store.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = SeaweedObjectStorage)]
pub struct ObjectStorage {
    /// The `Seaweed` object.
    pub origin: zeabur_model::Origin,
    /// Its name.
    pub name: String,
    /// How it is.
    pub state: State,
    /// The operator's message, when it is not ready.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// Pods asked for, over the master, volume servers, filer and S3 gateway.
    pub members: i64,
    /// Pods ready.
    pub ready: i64,
    /// The `SeaweedFS` version, from the image tag.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// The `SeaweedFS` image.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    /// The size of each volume server's disk, as asked for.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub storage: Option<String>,
    /// The `StorageClass` of the volume servers' disks; absent for the cluster's default.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub storage_class: Option<String>,
    /// Its IAM objects: identities, credentials, policies and policy bindings, by kind and name.
    pub iam: Vec<zeabur_model::Origin>,
    /// Where to connect, inside the cluster, and the Secret with the access key. Absent until the
    /// store has an access key.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub connection: Option<Connection>,
    /// The access key services use; absent when the store has none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub access_key: Option<AccessKey>,
    /// Its buckets, by name.
    pub buckets: Vec<Bucket>,
    /// When it was created.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_at: Option<Timestamp>,
    /// The object as written, without `status` and `managedFields`.
    #[schema(value_type = Object)]
    pub object: Value,
    /// The pods it owns, by name, along owner references; empty when they
    /// cannot be read.
    pub pods: Vec<zeabur_model::PodSummary>,
}

/// The name of the `Seaweed` that a reference points at, from an object of `namespace`; `None`
/// for a reference into another namespace.
fn store_in(namespace: Option<&str>, name: &str, ref_namespace: Option<&str>) -> Option<String> {
    if ref_namespace.is_some() && ref_namespace != namespace {
        return None;
    }
    Some(name.to_owned())
}

/// The `Seaweed` a `Bucket` is in: `seaweedRef`, or `clusterRef`, its deprecated alias that
/// buckets made before the rename keep, since both fields are immutable.
fn bucket_store(bucket: &BucketObject) -> Option<String> {
    let namespace = bucket.metadata.namespace.as_deref();
    let spec = &bucket.spec;
    spec.seaweed_ref
        .as_ref()
        .and_then(|r| store_in(namespace, &r.name, r.namespace.as_deref()))
        .or_else(|| {
            let r = spec.cluster_ref.as_ref()?;
            store_in(namespace, &r.name, r.namespace.as_deref())
        })
}

/// The `Seaweed` an `S3Credentials` is for.
fn credentials_store(credentials: &S3Credentials) -> Option<String> {
    let r = &credentials.spec.seaweed_ref;
    store_in(
        credentials.metadata.namespace.as_deref(),
        &r.name,
        r.namespace.as_deref(),
    )
}

/// The message of the first condition of a bucket that is not true.
fn trouble(bucket: &BucketObject) -> Option<String> {
    bucket
        .status
        .iter()
        .flat_map(|s| s.conditions.iter().flatten())
        .find(|c| c.status != BucketStatusConditionsStatus::True)
        .and_then(|c| filled(Some(&c.message)))
}

fn bucket(namespace: &str, object: &BucketObject) -> Bucket {
    let name = object.metadata.name.clone().unwrap_or_default();
    let status = object.status.as_ref();
    Bucket {
        origin: zeabur_model::Origin::complete(API_VERSION, "Bucket", Some(namespace), &name),
        s3_name: status
            .and_then(|s| filled(s.bucket_name.as_ref()))
            .or_else(|| filled(object.spec.name.as_ref()))
            .unwrap_or_else(|| name.clone()),
        phase: status.and_then(|s| wire_name(s.phase.as_ref()?)),
        message: trouble(object),
        used_bytes: status.and_then(|s| s.usage.as_ref()?.size_bytes),
        objects: status.and_then(|s| s.usage.as_ref()?.object_count),
        deletes_contents: object.spec.reclaim_policy == Some(BucketReclaimPolicy::Delete),
        name,
    }
}

/// The access key of a store: the `S3Credentials` named `<store>-app`, as Zeabur makes it, else the
/// first by name.
fn access_key<'a>(store: &str, credentials: &'a [S3Credentials]) -> Option<&'a S3Credentials> {
    let own = format!("{store}-app");
    let mut mine: Vec<&S3Credentials> = credentials
        .iter()
        .filter(|c| credentials_store(c).as_deref() == Some(store))
        .collect();
    mine.sort_by_key(|c| {
        (
            c.metadata.name.as_deref() != Some(&own),
            c.metadata.name.clone(),
        )
    });
    mine.first().copied()
}

/// The pods asked for and ready, over the parts the spec runs.
fn counts(seaweed: &Seaweed) -> (i64, i64) {
    let spec = &seaweed.spec;
    let status = seaweed.status.as_ref();
    // Each part the spec runs: the replicas it asks for, and the status's counts of it.
    let parts = [
        (
            spec.master.as_ref().map(|p| p.replicas),
            status
                .and_then(|s| s.master.as_ref())
                .map(|p| (p.replicas, p.ready_replicas)),
        ),
        (
            spec.volume.as_ref().map(|p| p.replicas),
            status
                .and_then(|s| s.volume.as_ref())
                .map(|p| (p.replicas, p.ready_replicas)),
        ),
        (
            spec.filer.as_ref().map(|p| p.replicas),
            status
                .and_then(|s| s.filer.as_ref())
                .map(|p| (p.replicas, p.ready_replicas)),
        ),
        (
            spec.s3.as_ref().map(|p| p.replicas),
            status
                .and_then(|s| s.s3.as_ref())
                .map(|p| (p.replicas, p.ready_replicas)),
        ),
    ];
    parts
        .into_iter()
        .filter_map(|(asked, counted)| Some((asked?, counted)))
        .fold((0, 0), |(members, ready), (asked, counted)| {
            let (replicas, up) = counted.unwrap_or_default();
            (
                members + replicas.or(Some(asked)).unwrap_or(1),
                ready + up.unwrap_or(0),
            )
        })
}

/// A `Seaweed`'s status as the kstatus generic rule reads it: `observedGeneration` and the
/// conditions.
fn generic_status(seaweed: &Seaweed) -> GenericStatus {
    let status = seaweed.status.as_ref();
    GenericStatus {
        observed_generation: status.and_then(|s| s.observed_generation),
        conditions: status
            .iter()
            .flat_map(|s| s.conditions.iter().flatten())
            .map(|c| Condition {
                type_: c.r#type.clone(),
                status: match c.status {
                    SeaweedStatusConditionsStatus::True => "True",
                    SeaweedStatusConditionsStatus::False => "False",
                    SeaweedStatusConditionsStatus::Unknown => "Unknown",
                }
                .to_owned(),
                reason: Some(c.reason.clone()),
                message: Some(c.message.clone()),
            })
            .collect(),
    }
}

/// The message of the `Ready` condition of a `Seaweed`, when it has one.
fn ready_message(seaweed: &Seaweed) -> Option<String> {
    seaweed
        .status
        .iter()
        .flat_map(|s| s.conditions.iter().flatten())
        .find(|c| c.r#type == "Ready")
        .and_then(|c| filled(Some(&c.message)))
}

/// The state of a `Seaweed` by the kstatus generic rule and its ready members: some ready while
/// it is not is degraded.
fn state(seaweed: &Seaweed, members: i64, ready: i64) -> State {
    let status = generic_status(seaweed);
    let readiness = readiness::generic(&seaweed.metadata, &status).readiness;
    match readiness.status {
        Status::Failed => State::Failed,
        Status::InProgress if readiness.reason == Reason::NotReady && ready > 0 => State::Degraded,
        Status::InProgress => State::Progressing,
        Status::Current if readiness.reason == Reason::Ready => {
            databases::by_members(members, ready)
        }
        Status::Current => State::Unknown,
    }
}

/// The IAM objects of a namespace besides its `S3Credentials`.
#[derive(Debug, Clone, Copy)]
pub struct Iam<'a> {
    /// Its `S3Identity` objects.
    pub identities: &'a [S3Identity],
    /// Its `S3Policy` objects.
    pub policies: &'a [S3Policy],
    /// Its `S3PolicyBinding` objects.
    pub bindings: &'a [S3PolicyBinding],
}

fn iam_objects(
    namespace: &str,
    store: &str,
    credentials: &[S3Credentials],
    iam: Iam<'_>,
) -> Vec<zeabur_model::Origin> {
    fn of<K: Resource<DynamicType = ()>>(
        namespace: &str,
        object: &K,
        store: &str,
        reference: (&str, Option<&str>),
    ) -> Option<zeabur_model::Origin> {
        let meta = object.meta();
        (store_in(meta.namespace.as_deref(), reference.0, reference.1).as_deref() == Some(store))
            .then_some(())?;
        Some(zeabur_model::Origin::complete(
            API_VERSION,
            &K::kind(&()),
            Some(namespace),
            meta.name.as_deref()?,
        ))
    }
    let mut out: Vec<_> = credentials
        .iter()
        .filter_map(|o| {
            let r = &o.spec.seaweed_ref;
            of(namespace, o, store, (&r.name, r.namespace.as_deref()))
        })
        .chain(iam.identities.iter().filter_map(|o| {
            let r = &o.spec.seaweed_ref;
            of(namespace, o, store, (&r.name, r.namespace.as_deref()))
        }))
        .chain(iam.policies.iter().filter_map(|o| {
            let r = &o.spec.seaweed_ref;
            of(namespace, o, store, (&r.name, r.namespace.as_deref()))
        }))
        .chain(iam.bindings.iter().filter_map(|o| {
            let r = &o.spec.seaweed_ref;
            of(namespace, o, store, (&r.name, r.namespace.as_deref()))
        }))
        .collect();
    out.sort_by(|a, b| (&a.kind, &a.name).cmp(&(&b.kind, &b.name)));
    out
}

/// The object as written, without `status` and `managedFields`: the YAML view, whose fields are
/// the cluster's, so it is JSON.
fn written<K: Resource<DynamicType = ()> + Serialize>(object: &K) -> Value {
    let mut value = serde_json::to_value(object).unwrap_or_default();
    if let Some(map) = value.as_object_mut() {
        map.remove("status");
        map.insert("apiVersion".to_owned(), json!(K::api_version(&())));
        map.insert("kind".to_owned(), json!(K::kind(&())));
        if let Some(metadata) = map.get_mut("metadata").and_then(Value::as_object_mut) {
            metadata.remove("managedFields");
        }
    }
    value
}

/// The quantity of a `requests` entry, as the object states it.
fn quantity(value: &IntOrString) -> String {
    match value {
        IntOrString::Int(n) => n.to_string(),
        IntOrString::String(s) => s.clone(),
    }
}

/// One `Seaweed` as an object store, with its buckets and the access key services use.
#[must_use]
pub fn object_storage(
    namespace: &str,
    seaweed: &Seaweed,
    buckets: &[BucketObject],
    credentials: &[S3Credentials],
    iam: Iam<'_>,
) -> ObjectStorage {
    let name = seaweed.metadata.name.clone().unwrap_or_default();
    let spec = &seaweed.spec;
    let (members, ready) = counts(seaweed);
    let state = state(seaweed, members, ready);
    let image = filled(spec.image.as_ref());
    let port = spec
        .s3
        .as_ref()
        .and_then(|s3| s3.port)
        .and_then(|p| u16::try_from(p).ok())
        .unwrap_or(8333);
    let key = access_key(&name, credentials);
    let secret = key.map(|k| {
        let reference = k.spec.secret_ref.as_ref();
        (
            reference
                .and_then(|r| filled(r.name.as_ref()))
                .or_else(|| k.metadata.name.clone())
                .unwrap_or_default(),
            reference
                .and_then(|r| filled(r.access_key_field.as_ref()))
                .unwrap_or_else(|| "accessKey".to_owned()),
            reference
                .and_then(|r| filled(r.secret_key_field.as_ref()))
                .unwrap_or_else(|| "secretKey".to_owned()),
            k.status
                .as_ref()
                .and_then(|s| filled(s.identity_name.as_ref()))
                .or_else(|| filled(Some(&k.spec.identity_ref.name))),
        )
    });
    let mut buckets: Vec<Bucket> = buckets
        .iter()
        .filter(|b| bucket_store(b).as_deref() == Some(name.as_str()))
        .map(|b| bucket(namespace, b))
        .collect();
    buckets.sort_by(|a, b| a.s3_name.cmp(&b.s3_name));
    ObjectStorage {
        origin: zeabur_model::Origin::complete(API_VERSION, "Seaweed", Some(namespace), &name),
        state,
        message: (state != State::Ready)
            .then(|| ready_message(seaweed))
            .flatten(),
        members,
        ready,
        version: filled(spec.version.as_ref())
            .or_else(|| image.as_deref().and_then(databases::tag).map(str::to_owned)),
        image,
        storage: spec
            .volume
            .as_ref()
            .and_then(|v| v.requests.as_ref()?.get("storage"))
            .map(quantity)
            .filter(|s| !s.is_empty()),
        storage_class: spec
            .volume
            .as_ref()
            .and_then(|v| filled(v.storage_class_name.as_ref())),
        iam: iam_objects(namespace, &name, credentials, iam),
        connection: secret
            .as_ref()
            .map(|(secret, access, private, user)| Connection {
                host: format!("{name}-s3.{namespace}.svc"),
                port,
                database: None,
                username: user.clone(),
                secret: secret.clone(),
                username_key: Some(access.clone()),
                password_key: private.clone(),
                options: None,
            }),
        access_key: key.map(|k| AccessKey {
            name: k.metadata.name.clone().unwrap_or_default(),
            user: secret
                .as_ref()
                .and_then(|s| s.3.clone())
                .unwrap_or_default(),
            id: k
                .status
                .as_ref()
                .and_then(|s| filled(s.access_key.as_ref())),
            phase: k.status.as_ref().and_then(|s| wire_name(s.phase.as_ref()?)),
        }),
        buckets,
        created_at: seaweed.metadata.creation_timestamp.as_ref().map(|t| t.0),
        object: written(seaweed),
        pods: Vec::new(),
        name,
    }
}

#[cfg(test)]
mod tests {
    use serde::de::DeserializeOwned;

    use super::*;

    fn object<K: DeserializeOwned>(value: Value) -> K {
        serde_json::from_value(value).unwrap()
    }

    fn seaweed(status: &Value) -> Seaweed {
        object(serde_json::json!({
            "apiVersion": API_VERSION, "kind": "Seaweed",
            "metadata": {"name": "files", "namespace": "shop"},
            "spec": {
                "image": "chrislusf/seaweedfs:4.48",
                "master": {"replicas": 1, "persistence": {"enabled": true}},
                "filer": {"replicas": 1, "persistence": {"enabled": true}},
                "s3": {"replicas": 1},
                "volume": {"replicas": 1, "requests": {"storage": "10Gi"},
                    "storageClassName": "longhorn"}
            },
            "status": status
        }))
    }

    #[test]
    fn a_ready_store_with_its_key_and_buckets() {
        let credentials = [
            object(serde_json::json!({
                "apiVersion": API_VERSION, "kind": "S3Credentials",
                "metadata": {"name": "other", "namespace": "shop"},
                "spec": {"seaweedRef": {"name": "elsewhere"}, "identityRef": {"name": "x"}}
            })),
            object(serde_json::json!({
                "apiVersion": API_VERSION, "kind": "S3Credentials",
                "metadata": {"name": "files-app", "namespace": "shop"},
                "spec": {"seaweedRef": {"name": "files"}, "identityRef": {"name": "files-app"}},
                "status": {"accessKey": "AKIA1", "phase": "Ready", "identityName": "files-app"}
            })),
        ];
        let buckets = [
            object(serde_json::json!({
                "apiVersion": API_VERSION, "kind": "Bucket",
                "metadata": {"name": "uploads", "namespace": "shop"},
                "spec": {"clusterRef": {"name": "files"}, "reclaimPolicy": "Delete"},
                "status": {"phase": "Ready", "bucketName": "uploads",
                    "usage": {"sizeBytes": 2048, "objectCount": 3}}
            })),
            object(serde_json::json!({
                "apiVersion": API_VERSION, "kind": "Bucket",
                "metadata": {"name": "media", "namespace": "shop"},
                "spec": {"seaweedRef": {"name": "files"}},
                "status": {"phase": "Ready", "bucketName": "media"}
            })),
            object(serde_json::json!({
                "apiVersion": API_VERSION, "kind": "Bucket",
                "metadata": {"name": "theirs", "namespace": "shop"},
                "spec": {"clusterRef": {"name": "files", "namespace": "other"}}
            })),
            object(serde_json::json!({
                "apiVersion": API_VERSION, "kind": "Bucket",
                "metadata": {"name": "elsewhere", "namespace": "shop"},
                "spec": {"seaweedRef": {"name": "files", "namespace": "other"}}
            })),
        ];
        let store = object_storage(
            "shop",
            &seaweed(&serde_json::json!({
                "conditions": [{"type": "Ready", "status": "True", "message": "ok", "reason": "Checked", "lastTransitionTime": "2026-10-23T08:00:00Z"}],
                "master": {"replicas": 1, "readyReplicas": 1},
                "volume": {"replicas": 1, "readyReplicas": 1},
                "filer": {"replicas": 1, "readyReplicas": 1},
                "s3": {"replicas": 1, "readyReplicas": 1}
            })),
            &buckets,
            &credentials,
            Iam {
                identities: &[object(serde_json::json!({
                    "apiVersion": API_VERSION, "kind": "S3Identity",
                    "metadata": {"name": "files-app", "namespace": "shop"},
                    "spec": {"seaweedRef": {"name": "files"}}
                }))],
                policies: &[],
                bindings: &[],
            },
        );
        assert_eq!(
            (store.state, store.members, store.ready),
            (State::Ready, 4, 4)
        );
        assert_eq!(store.version.as_deref(), Some("4.48"));
        assert_eq!(store.message, None);
        let connection = store.connection.unwrap();
        assert_eq!(
            (connection.host.as_str(), connection.port),
            ("files-s3.shop.svc", 8333)
        );
        assert_eq!(connection.secret, "files-app");
        assert_eq!(connection.username_key.as_deref(), Some("accessKey"));
        assert_eq!(connection.password_key, "secretKey");
        assert_eq!(store.access_key.unwrap().id.as_deref(), Some("AKIA1"));
        let names: Vec<_> = store.buckets.iter().map(|b| b.s3_name.as_str()).collect();
        assert_eq!(names, ["media", "uploads"]);
        let uploads = &store.buckets[1];
        assert!(uploads.deletes_contents);
        assert_eq!((uploads.used_bytes, uploads.objects), (Some(2048), Some(3)));
        let iam: Vec<_> = store
            .iam
            .iter()
            .map(|o| (o.kind.as_str(), o.name.as_str()))
            .collect();
        assert_eq!(
            iam,
            [("S3Credentials", "files-app"), ("S3Identity", "files-app")]
        );
    }

    #[test]
    fn a_new_store_is_progressing_and_has_no_connection_without_a_key() {
        let store = object_storage(
            "shop",
            &seaweed(&serde_json::json!({
                "conditions": [{"type": "Ready", "status": "False",
                    "message": "Master: 0/1 ready, Volume: 0/1 ready",
                    "reason": "Checked", "lastTransitionTime": "2026-10-23T08:00:00Z"}]
            })),
            &[],
            &[],
            Iam {
                identities: &[],
                policies: &[],
                bindings: &[],
            },
        );
        assert_eq!((store.state, store.ready), (State::Progressing, 0));
        assert_eq!(
            store.message.as_deref(),
            Some("Master: 0/1 ready, Volume: 0/1 ready")
        );
        assert!(store.connection.is_none());
        assert_eq!(store.storage_class.as_deref(), Some("longhorn"));
    }
}
