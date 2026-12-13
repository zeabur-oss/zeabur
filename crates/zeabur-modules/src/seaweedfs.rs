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
pub mod writes;

use std::collections::BTreeMap;

use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use k8s_openapi::jiff::Timestamp;
use serde::Serialize;
#[expect(
    clippy::disallowed_types,
    reason = "a module reads any kind through the generic list path"
)]
use serde_json::Value;
use utoipa::ToSchema;
#[expect(
    clippy::disallowed_types,
    reason = "a module reads any kind through the generic list path"
)]
use zeabur_kube::DynamicObject;
use zeabur_model::readiness::{self, Condition, GenericStatus, Readiness, Reason, Status};
use zeabur_model::{Health, ServiceStatus, Status as ApiStatus};

use self::crd::{ConditionStatus, ReclaimPolicy, SeaweedRef};
use crate::databases::{self, Connection, State};
use crate::{Module, NotReadable, Read, filled, try_parsed};

#[expect(
    clippy::disallowed_types,
    reason = "takes the generic list (`crate::Reading::Objects`)"
)]
type ListedObject = DynamicObject;

#[expect(
    clippy::disallowed_types,
    reason = "the `Seaweed` as written, for the YAML view"
)]
type WrittenSeaweed = Value;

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
    pub origin: zeabur_model::ObjectReference,
    /// The object's name.
    pub name: String,
    /// The S3 bucket name.
    pub s3_name: String,
    /// What its status dot shows, from `phase`.
    pub health: Health,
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
    /// Deleting the object deletes the bucket and its contents; absent when `spec.reclaimPolicy`
    /// does not read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deletes_contents: Option<bool>,
}

/// An access key of the store, from an `S3Credentials`.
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
    /// The Secret the operator writes the key to.
    pub secret: String,
    /// The Secret's key holding the access key ID.
    pub id_field: String,
    /// The Secret's key holding the secret access key.
    pub secret_field: String,
    /// The statements of the policy of a key Zeabur made, which the gateway alone decides by once
    /// a user has a policy. Absent for any other key, and when another binding also gives its user
    /// a policy or its own is a raw policy document.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub statements: Option<Vec<PolicyStatement>>,
    /// Whether Zeabur made it: its user, policy, binding and `S3Credentials` all have its name and
    /// the label `zeabur.com/access-key=<name>`, the binding gives that policy to that user alone,
    /// and deleting the `S3Credentials` deletes the key. Zeabur shows and revokes only these.
    pub managed: bool,
}

/// One statement of an `S3Policy`, in the AWS policy shape.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[schema(as = SeaweedPolicyStatement)]
pub struct PolicyStatement {
    /// `Allow` or `Deny`.
    pub effect: String,
    /// S3 actions such as `s3:GetObject`, or `*` and `s3:*`.
    pub actions: Vec<String>,
    /// ARNs, or the operator's shorthand `<bucket>` and `<bucket>/*`, or `*`.
    pub resources: Vec<String>,
}

/// One object store.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = SeaweedObjectStorage)]
pub struct ObjectStorage {
    /// The `Seaweed` object.
    pub origin: zeabur_model::ObjectReference,
    /// Its name.
    pub name: String,
    /// How it is, for its status dot and word.
    #[serde(rename = "status", serialize_with = "databases::serialize_status")]
    #[schema(value_type = ServiceStatus)]
    pub state: State,
    /// Its kstatus readiness; `None` when it does not read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub readiness: Option<Readiness>,
    /// Its `status.conditions`, as the operator writes them.
    pub conditions: Vec<Condition>,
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
    pub iam: Vec<zeabur_model::ObjectReference>,
    /// Where to connect, inside the cluster, and the Secret with the access key. Absent until the
    /// store has an access key.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub connection: Option<Connection>,
    /// The access key services use; absent when the store has none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub access_key: Option<AccessKey>,
    /// Every access key of the store, the one services use too, by name.
    pub keys: Vec<AccessKey>,
    /// Its buckets, by name.
    pub buckets: Vec<Bucket>,
    /// When it was created.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_at: Option<Timestamp>,
    /// The object as written, without `status` and `managedFields`.
    #[schema(value_type = Object)]
    // Edge: the `Seaweed` as written, for the YAML view.
    pub object: WrittenSeaweed,
    /// The pods it owns, by name, along owner references; empty when they
    /// cannot be read.
    pub pods: Vec<zeabur_model::PodSummary>,
    /// The buckets, access keys and IAM objects that do not read as their kinds, each leaving out
    /// only what needs it: the connection without a key it may be, a shown list without them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<ApiStatus>,
}

/// The objects that do not read, by the conclusion that needs them.
#[derive(Default)]
struct Gaps {
    /// A value only shown.
    shown: Vec<ApiStatus>,
    /// Where to connect and the access key.
    connection: Vec<ApiStatus>,
}

/// Edge: the name of an object of any kind the store reads.
#[expect(
    clippy::disallowed_types,
    reason = "the name of an object of any kind the store reads"
)]
fn name_of(object: &DynamicObject) -> String {
    object.metadata.name.clone().unwrap_or_default()
}

/// The error an object that does not read leaves: whatever it says may be about any store.
fn unreadable(error: &NotReadable) -> ApiStatus {
    ApiStatus::invalid_field(API_VERSION, &error.kind, &error.name, "", &error.error)
}

/// The name of the `Seaweed` that `reference` points at, from an object of `namespace`; `None`
/// for a reference into another namespace.
fn store_in(namespace: Option<&str>, reference: &SeaweedRef) -> Option<String> {
    if reference.namespace.is_some() && reference.namespace.as_deref() != namespace {
        return None;
    }
    Some(reference.name.clone())
}

/// An object of a `Seaweed`'s namespace, with the store it belongs to.
///
/// Edge: takes an object of the generic list ([`crate::Reading::Objects`]) and reads it as its
/// kind, so one that does not read is named.
#[expect(
    clippy::disallowed_types,
    reason = "takes an object of the generic list (`crate::Reading::Objects`) and reads it as its kind"
)]
struct Located<'a, K> {
    object: &'a DynamicObject,
    kind: K,
    /// The `Seaweed` it names; none when it names none.
    store: Option<String>,
}

/// Each of `objects` that reads as `K`, with its store. One that does not read is an error in
/// `errors`: it may be any store's.
///
/// Edge: takes the generic list ([`crate::Reading::Objects`]); each object reads alone, so one that
/// does not read is named.
#[expect(
    clippy::disallowed_types,
    reason = "takes the generic list (`crate::Reading::Objects`)"
)]
fn locate<'a, K>(
    objects: &'a [DynamicObject],
    store_of: impl Fn(&K) -> Option<&SeaweedRef>,
    errors: &mut Vec<ApiStatus>,
) -> Vec<Located<'a, K>>
where
    K: kube::Resource + serde::de::DeserializeOwned,
{
    objects
        .iter()
        .filter_map(|object| match try_parsed::<K>(object) {
            Ok(kind) => {
                let namespace = object.metadata.namespace.as_deref();
                let store = store_of(&kind).and_then(|r| store_in(namespace, r));
                Some(Located {
                    object,
                    kind,
                    store,
                })
            }
            Err(error) => {
                errors.push(unreadable(&error));
                None
            }
        })
        .collect()
}

/// The `Seaweed` a `Bucket` is in: `seaweedRef`, or `clusterRef`, its deprecated alias that
/// buckets made before the rename keep, since both fields are immutable.
fn bucket_ref(bucket: &crd::Bucket) -> Option<&SeaweedRef> {
    bucket
        .spec
        .seaweed_ref
        .as_ref()
        .or(bucket.spec.cluster_ref.as_ref())
}

/// The message of the first condition of a bucket that is not true.
fn trouble(status: Option<&crd::BucketStatus>) -> Option<String> {
    status?
        .conditions
        .iter()
        .find(|c| c.status != ConditionStatus::True)
        .and_then(|c| filled(c.message.as_ref()))
}

/// What a bucket's status dot shows for the `phase` the operator writes: a phase it does not
/// write today is idle, and a bucket it has not reconciled yet is in progress.
fn bucket_health(phase: Option<&str>) -> Health {
    match phase {
        Some("Ready") => Health::Ok,
        Some("Failed") => Health::Fail,
        None | Some("Pending" | "Terminating") => Health::Progress,
        Some(_) => Health::Idle,
    }
}

fn bucket(namespace: &str, located: &Located<'_, crd::Bucket>) -> Bucket {
    let name = name_of(located.object);
    let spec = &located.kind.spec;
    let status = located.kind.status.as_ref();
    let usage = status.and_then(|s| s.usage.as_ref());
    Bucket {
        origin: zeabur_model::ObjectReference::complete(
            API_VERSION,
            "Bucket",
            Some(namespace),
            &name,
        ),
        s3_name: filled(status.and_then(|s| s.bucket_name.as_ref()))
            .or_else(|| filled(spec.name.as_ref()))
            .unwrap_or_else(|| name.clone()),
        health: bucket_health(status.and_then(|s| s.phase.as_deref())),
        phase: status.and_then(|s| s.phase.clone()),
        message: trouble(status),
        used_bytes: usage.and_then(|u| u.size_bytes),
        objects: usage.and_then(|u| u.object_count),
        // Without `reclaimPolicy` the operator keeps the contents.
        deletes_contents: match spec.reclaim_policy {
            None | Some(ReclaimPolicy::Retain) => Some(false),
            Some(ReclaimPolicy::Delete) => Some(true),
            Some(ReclaimPolicy::Unknown) => None,
        },
        name,
    }
}

/// The access key of a store: the `S3Credentials` named `<store>-app`, as Zeabur makes it, else the
/// first by name whose user no binding gives a policy, which may limit it to some buckets, else the
/// first by name.
fn access_key<'a, 'b>(
    store: &str,
    credentials: &'b [Located<'a, crd::S3Credentials>],
    bindings: &[Located<'_, crd::S3PolicyBinding>],
) -> Option<&'b Located<'a, crd::S3Credentials>> {
    let own = format!("{store}-app");
    let bound = |user: &str| {
        bindings.iter().any(|b| {
            b.store.as_deref() == Some(store)
                && b.kind.spec.subjects.iter().any(|s| s.is_identity(user))
        })
    };
    credentials
        .iter()
        .filter(|c| c.store.as_deref() == Some(store))
        .min_by_key(|c| {
            (
                c.object.metadata.name.as_deref() != Some(&own),
                bound(&c.kind.spec.identity_ref.name),
                c.object.metadata.name.clone(),
            )
        })
}

/// The pods asked for and ready, over the parts the spec runs.
fn counts(spec: &crd::SeaweedSpec, status: Option<&crd::SeaweedStatus>) -> (i64, i64) {
    let parts = [
        (
            spec.master.map(|p| p.replicas),
            status.and_then(|s| s.master),
        ),
        (
            spec.volume.as_ref().map(|p| p.replicas),
            status.and_then(|s| s.volume),
        ),
        (spec.filer.map(|p| p.replicas), status.and_then(|s| s.filer)),
        (spec.s3.map(|p| p.replicas), status.and_then(|s| s.s3)),
    ];
    let (mut members, mut ready) = (0, 0);
    for (asked, counted) in parts {
        let Some(asked) = asked else { continue };
        members += counted.and_then(|c| c.replicas).unwrap_or(asked);
        ready += counted.and_then(|c| c.ready_replicas).unwrap_or(0);
    }
    (members, ready)
}

/// A `Seaweed`'s conditions.
fn conditions(status: &crd::SeaweedStatus) -> Vec<Condition> {
    status
        .conditions
        .iter()
        .map(|c| Condition {
            type_: c.kind.clone(),
            status: c.status.as_str().to_owned(),
            reason: c.reason.clone(),
            message: c.message.clone(),
            ..Condition::default()
        })
        .collect()
}

/// The message of the `Ready` condition, when it has one.
fn ready_message(conditions: &[Condition]) -> Option<String> {
    conditions
        .iter()
        .find(|c| c.type_ == "Ready")
        .and_then(|c| filled(c.message.as_ref()))
}

/// The state of a `Seaweed` by the kstatus generic rule and its ready members: some ready while
/// it is not is degraded. A `Seaweed` with no `status`, or none of whose conditions is `Ready`,
/// is not reconciled yet: the operator sets `Ready`, so it is progressing.
fn state(metadata: &ObjectMeta, status: &GenericStatus, members: i64, ready: i64) -> State {
    let readiness = readiness::generic(metadata, status).readiness;
    match readiness.status {
        Status::Failed => State::Failed,
        Status::InProgress if readiness.reason == Reason::NotReady && ready > 0 => State::Degraded,
        Status::InProgress => State::Progressing,
        Status::Current if readiness.reason == Reason::Ready => {
            databases::by_members(members, ready)
        }
        Status::Current if readiness.reason == Reason::NoReadyCondition => State::Progressing,
        Status::Current => State::Unknown,
    }
}

/// The IAM objects of a namespace besides its `S3Credentials`.
///
/// Edge: takes the generic list ([`crate::Reading::Objects`]); each object reads alone, so one that
/// does not read is named.
#[derive(Debug, Clone, Copy)]
pub struct Iam<'a> {
    /// Its `S3Identity` objects.
    pub identities: &'a [ListedObject],
    /// Its `S3Policy` objects.
    pub policies: &'a [ListedObject],
    /// Its `S3PolicyBinding` objects.
    pub bindings: &'a [ListedObject],
}

/// The object as written, without `status` and `managedFields`, and with its `apiVersion` and
/// `kind`: the YAML view.
///
/// Edge: the `Seaweed` as written, for the YAML view.
#[expect(
    clippy::disallowed_types,
    reason = "the `Seaweed` as written, for the YAML view"
)]
fn written(object: &DynamicObject) -> Value {
    let mut object = object.clone();
    object.types = Some(kube::api::TypeMeta {
        api_version: API_VERSION.to_owned(),
        kind: "Seaweed".to_owned(),
    });
    databases::written(&object)
}

/// The quantity of a `requests` entry, as the object states it.
fn quantity(value: &crd::Quantity) -> String {
    match value {
        crd::Quantity::Number(n) => n.to_string(),
        crd::Quantity::Text(s) => s.clone(),
    }
}

/// The `requests` entry `storage`, when the map is read and has it.
fn storage_request(requests: &BTreeMap<String, crd::Quantity>) -> Option<String> {
    requests
        .get("storage")
        .map(quantity)
        .filter(|s| !s.is_empty())
}

/// The state of a `Seaweed`, its kstatus readiness and its conditions. One with no `status` yet
/// is progressing.
fn status_of(
    metadata: &ObjectMeta,
    status: Option<&crd::SeaweedStatus>,
    members: i64,
    ready: i64,
) -> (State, Readiness, Vec<Condition>) {
    let generic = GenericStatus {
        observed_generation: status.and_then(|status| status.observed_generation),
        conditions: status.map_or_else(Vec::new, conditions),
    };
    let readiness = readiness::generic(metadata, &generic).readiness;
    let state = if status.is_some() {
        state(metadata, &generic, members, ready)
    } else {
        State::Progressing
    };
    (state, readiness, generic.conditions)
}

/// The Secret of a store's access key, and the user it belongs to.
struct Key {
    shown: AccessKey,
    secret: String,
    access_field: String,
    secret_field: String,
    user: Option<String>,
}

fn key_of(credentials: &Located<'_, crd::S3Credentials>) -> Key {
    let reference = credentials.kind.spec.secret_ref.as_ref();
    let status = credentials.kind.status.as_ref();
    let field =
        |value: Option<&String>, default: &str| filled(value).unwrap_or_else(|| default.to_owned());
    let user = filled(status.and_then(|s| s.identity_name.as_ref()))
        .or_else(|| filled(Some(&credentials.kind.spec.identity_ref.name)));
    let secret = filled(reference.and_then(|r| r.name.as_ref()))
        .or_else(|| credentials.object.metadata.name.clone())
        .unwrap_or_default();
    let access_field = field(
        reference.and_then(|r| r.access_key_field.as_ref()),
        "accessKey",
    );
    let secret_field = field(
        reference.and_then(|r| r.secret_key_field.as_ref()),
        "secretKey",
    );
    Key {
        shown: AccessKey {
            name: name_of(credentials.object),
            user: user.clone().unwrap_or_default(),
            id: filled(status.and_then(|s| s.access_key.as_ref())),
            phase: status.and_then(|s| s.phase.clone()),
            secret: secret.clone(),
            id_field: access_field.clone(),
            secret_field: secret_field.clone(),
            statements: None,
            managed: false,
        },
        secret,
        access_field,
        secret_field,
        user,
    }
}

/// The label Zeabur puts on the four objects of a key it makes, with the key's name.
pub const KEY_LABEL: &str = "zeabur.com/access-key";

/// The IAM objects of a namespace that read, with their stores.
struct LocatedIam<'a> {
    identities: Vec<Located<'a, crd::S3Identity>>,
    policies: Vec<Located<'a, crd::S3Policy>>,
    bindings: Vec<Located<'a, crd::S3PolicyBinding>>,
}

/// The IAM objects of `iam` that read; one that does not read is an error in `errors`.
fn locate_iam<'a>(iam: &Iam<'a>, errors: &mut Vec<ApiStatus>) -> LocatedIam<'a> {
    LocatedIam {
        identities: locate(
            iam.identities,
            |i: &crd::S3Identity| Some(&i.spec.seaweed_ref),
            errors,
        ),
        policies: locate(
            iam.policies,
            |p: &crd::S3Policy| Some(&p.spec.seaweed_ref),
            errors,
        ),
        bindings: locate(
            iam.bindings,
            |b: &crd::S3PolicyBinding| Some(&b.spec.seaweed_ref),
            errors,
        ),
    }
}

/// Whether `meta` carries [`KEY_LABEL`] with `name`.
fn labelled(meta: &ObjectMeta, name: &str) -> bool {
    meta.labels
        .as_ref()
        .and_then(|l| l.get(KEY_LABEL))
        .is_some_and(|v| v == name)
}

/// Whether Zeabur made `key`, as [`AccessKey::managed`] says.
fn managed(key: &Located<'_, crd::S3Credentials>, store: &str, iam: &LocatedIam<'_>) -> bool {
    let name = name_of(key.object);
    let own = |meta: &ObjectMeta, located: &Option<String>| {
        meta.name.as_deref() == Some(name.as_str())
            && located.as_deref() == Some(store)
            && labelled(meta, &name)
    };
    let identity = iam
        .identities
        .iter()
        .any(|i| own(&i.object.metadata, &i.store) && i.kind.spec.name.is_none());
    let policy = iam
        .policies
        .iter()
        .any(|p| own(&p.object.metadata, &p.store) && p.kind.spec.name.is_none());
    let binding = iam.bindings.iter().any(|b| {
        let spec = &b.kind.spec;
        own(&b.object.metadata, &b.store)
            && spec.policy_ref.name == name
            && matches!(spec.subjects.as_slice(), [s] if s.is_identity(&name))
    });
    labelled(&key.object.metadata, &name)
        && key.kind.spec.identity_ref.name == name
        && matches!(
            key.kind.spec.reclaim_policy,
            None | Some(ReclaimPolicy::Delete)
        )
        && identity
        && policy
        && binding
}

/// The statements of the policy of the key `name` Zeabur made; none when another binding also
/// names its user or the policy is a raw document.
fn statements_of(name: &str, store: &str, iam: &LocatedIam<'_>) -> Option<Vec<PolicyStatement>> {
    let others = iam.bindings.iter().any(|b| {
        b.store.as_deref() == Some(store)
            && name_of(b.object) != name
            && b.kind.spec.subjects.iter().any(|s| s.is_identity(name))
    });
    let spec = &iam
        .policies
        .iter()
        .find(|p| p.store.as_deref() == Some(store) && name_of(p.object) == name)?
        .kind
        .spec;
    if others || spec.statements.is_empty() || filled(spec.policy_document.as_ref()).is_some() {
        return None;
    }
    Some(
        spec.statements
            .iter()
            .map(|s| PolicyStatement {
                effect: match s.effect {
                    crd::PolicyEffect::Allow => "Allow",
                    crd::PolicyEffect::Deny => "Deny",
                }
                .to_owned(),
                actions: s.actions.clone(),
                resources: s.resources.clone(),
            })
            .collect(),
    )
}

/// The port the S3 gateway listens on: its own, or the operator's 8333.
fn s3_port(spec: &crd::SeaweedSpec) -> u16 {
    spec.s3
        .and_then(|s3| s3.port)
        .and_then(|p| u16::try_from(p).ok())
        .unwrap_or(8333)
}

/// Every key of the store `name`, by name, with its statements unless a policy or binding in
/// `unread` does not read: it may be this store's and change what a key may do.
fn keys_of(
    store: &str,
    credentials: &[Located<'_, crd::S3Credentials>],
    iam: &LocatedIam<'_>,
    unread: &[ApiStatus],
) -> Vec<AccessKey> {
    let iam_read = unread.iter().all(|e| {
        e.details.as_ref().is_none_or(|d| {
            !["S3Identity", "S3Policy", "S3PolicyBinding"].contains(&d.kind.as_str())
        })
    });
    let mut keys: Vec<AccessKey> = credentials
        .iter()
        .filter(|c| c.store.as_deref() == Some(store))
        .map(|c| {
            let managed = iam_read && managed(c, store, iam);
            let name = name_of(c.object);
            AccessKey {
                statements: managed.then(|| statements_of(&name, store, iam)).flatten(),
                managed,
                ..key_of(c).shown
            }
        })
        .collect();
    keys.sort_by(|a, b| a.name.cmp(&b.name));
    keys
}

/// The IAM objects of the store `name`, by kind and name.
fn iam_origins(
    namespace: &str,
    name: &str,
    credentials: &[Located<'_, crd::S3Credentials>],
    iam: &LocatedIam<'_>,
) -> Vec<zeabur_model::ObjectReference> {
    let mut objects: Vec<zeabur_model::ObjectReference> = [
        (
            "S3Credentials",
            credentials
                .iter()
                .map(|l| (l.object, &l.store))
                .collect::<Vec<_>>(),
        ),
        (
            "S3Identity",
            iam.identities
                .iter()
                .map(|l| (l.object, &l.store))
                .collect(),
        ),
        (
            "S3Policy",
            iam.policies.iter().map(|l| (l.object, &l.store)).collect(),
        ),
        (
            "S3PolicyBinding",
            iam.bindings.iter().map(|l| (l.object, &l.store)).collect(),
        ),
    ]
    .into_iter()
    .flat_map(|(kind, found)| {
        found
            .into_iter()
            .filter(|(_, store)| store.as_deref() == Some(name))
            .filter_map(move |(object, _)| {
                Some(zeabur_model::ObjectReference::complete(
                    API_VERSION,
                    kind,
                    Some(namespace),
                    object.metadata.name.as_deref()?,
                ))
            })
    })
    .collect();
    objects.sort_by(|a, b| (&a.kind, &a.name).cmp(&(&b.kind, &b.name)));
    objects
}

/// How long the operator may take to write the first `status` of an object it watches.
const FIRST_STATUS: k8s_openapi::jiff::SignedDuration =
    k8s_openapi::jiff::SignedDuration::from_mins(1);

/// Whether a `Seaweed` or `Bucket` has had no `status` for longer than [`FIRST_STATUS`].
///
/// The operator writes `status` when it first reconciles an object, so such an object is in a
/// namespace it does not watch. An object that does not read as its kind counts as handled.
///
/// Edge: takes the generic lists ([`crate::Reading::Objects`]) and reads each object as its kind.
#[expect(
    clippy::disallowed_types,
    reason = "takes the generic lists (`crate::Reading::Objects`) and reads each object as its kind"
)]
#[must_use]
pub fn unhandled(seaweeds: &[DynamicObject], buckets: &[DynamicObject], now: Timestamp) -> bool {
    let waiting = |object: &DynamicObject, has_status: bool| {
        !has_status
            && object
                .metadata
                .creation_timestamp
                .as_ref()
                .is_some_and(|t| t.0.saturating_add(FIRST_STATUS).is_ok_and(|due| due < now))
    };
    seaweeds
        .iter()
        .any(|o| try_parsed::<crd::Seaweed>(o).is_ok_and(|s| waiting(o, s.status.is_some())))
        || buckets
            .iter()
            .any(|o| try_parsed::<crd::Bucket>(o).is_ok_and(|b| waiting(o, b.status.is_some())))
}

/// One `Seaweed` as an object store, with its buckets and the access key services use.
///
/// A `Seaweed` with no `status` yet is progressing. A bucket, access key or IAM object that does
/// not read as its kind is named in `errors`: it may be this store's, so what needs it is left
/// out.
///
/// Edge: takes an object of the generic list ([`crate::Reading::Objects`]) and reads it as its
/// kind, so one that does not read is named.
///
/// # Errors
///
/// When the `Seaweed` does not read as its kind: a missing `spec` or part count, a `status` of
/// another shape than the CRD gives.
#[expect(
    clippy::disallowed_types,
    reason = "takes an object of the generic list (`crate::Reading::Objects`) and reads it as its kind"
)]
pub fn object_storage(
    namespace: &str,
    seaweed: &DynamicObject,
    buckets: &[DynamicObject],
    credentials: &[DynamicObject],
    iam: Iam<'_>,
) -> Result<ObjectStorage, NotReadable> {
    let parsed = try_parsed::<crd::Seaweed>(seaweed)?;
    let name = name_of(seaweed);
    let spec = &parsed.spec;
    let mut gaps = Gaps::default();
    let buckets = locate(buckets, bucket_ref, &mut gaps.shown);
    let credentials = locate(
        credentials,
        |c: &crd::S3Credentials| Some(&c.spec.seaweed_ref),
        &mut gaps.connection,
    );
    let located = locate_iam(&iam, &mut gaps.shown);

    let (members, ready) = counts(spec, parsed.status.as_ref());
    let (state, readiness, listed) =
        status_of(&seaweed.metadata, parsed.status.as_ref(), members, ready);
    let image = filled(spec.image.as_ref());
    let volume = spec.volume.as_ref();
    let storage = volume
        .and_then(|v| v.requests.as_ref())
        .and_then(storage_request);
    let storage_class = volume.and_then(|v| filled(v.storage_class_name.as_ref()));
    let version = filled(spec.version.as_ref())
        .or_else(|| image.as_deref().and_then(databases::tag).map(str::to_owned));
    let port = s3_port(spec);

    let key = access_key(&name, &credentials, &located.bindings).map(key_of);
    let mut rows: Vec<Bucket> = buckets
        .iter()
        .filter(|b| b.store.as_deref() == Some(name.as_str()))
        .map(|b| bucket(namespace, b))
        .collect();
    rows.sort_by(|a, b| a.s3_name.cmp(&b.s3_name));

    let objects = iam_origins(namespace, &name, &credentials, &located);

    let connection = if gaps.connection.is_empty() {
        key.as_ref().map(|key| Connection {
            host: format!("{name}-s3.{namespace}.svc"),
            port,
            database: None,
            username: key.user.clone(),
            secret_name: key.secret.clone(),
            username_key: Some(key.access_field.clone()),
            password_key: key.secret_field.clone(),
            options: None,
        })
    } else {
        None
    };
    let message = (state != State::Ready)
        .then(|| ready_message(&listed))
        .flatten();
    Ok(ObjectStorage {
        origin: zeabur_model::ObjectReference::complete(
            API_VERSION,
            "Seaweed",
            Some(namespace),
            &name,
        ),
        state,
        readiness: Some(readiness),
        conditions: crate::conditions(seaweed),
        message,
        members,
        ready,
        version,
        image,
        storage,
        storage_class,
        iam: objects,
        connection,
        access_key: key.map(|key| key.shown),
        keys: keys_of(&name, &credentials, &located, &gaps.shown),
        buckets: rows,
        created_at: seaweed.metadata.creation_timestamp.as_ref().map(|t| t.0),
        object: written(seaweed),
        pods: Vec::new(),
        errors: [gaps.shown, gaps.connection].concat(),
        name,
    })
}

impl ObjectStorage {
    /// A row for `seaweed`, which does not read because of `error`. Everything else is empty: the
    /// row stands for an object that is there, not for a healthy one.
    ///
    /// Edge: the object does not read as a `Seaweed`, so only its generic fields are known.
    #[must_use]
    #[expect(
        clippy::disallowed_types,
        reason = "the object does not read as a `Seaweed`, so only its generic fields are known"
    )]
    pub fn unreadable(namespace: &str, seaweed: &DynamicObject, error: &NotReadable) -> Self {
        let name = name_of(seaweed);
        Self {
            origin: zeabur_model::ObjectReference::complete(
                API_VERSION,
                "Seaweed",
                Some(namespace),
                &name,
            ),
            state: State::Unknown,
            readiness: None,
            conditions: Vec::new(),
            message: Some(error.to_string()),
            members: 0,
            ready: 0,
            version: None,
            image: None,
            storage: None,
            storage_class: None,
            iam: Vec::new(),
            connection: None,
            access_key: None,
            keys: Vec::new(),
            buckets: Vec::new(),
            created_at: seaweed.metadata.creation_timestamp.as_ref().map(|t| t.0),
            object: written(seaweed),
            pods: Vec::new(),
            errors: vec![unreadable(error)],
            name,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(errors: &[ApiStatus]) -> Vec<String> {
        errors
            .iter()
            .filter_map(|e| e.details.as_ref())
            .map(|d| format!("{} {}", d.kind, d.name))
            .collect()
    }

    fn object(value: Value) -> DynamicObject {
        serde_json::from_value(value).unwrap()
    }

    fn upstream(yaml: &str) -> DynamicObject {
        serde_saphyr::from_str(yaml).unwrap()
    }

    fn seaweed(status: &Value) -> DynamicObject {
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

    const NO_IAM: Iam<'static> = Iam {
        identities: &[],
        policies: &[],
        bindings: &[],
    };

    fn store(seaweed: &DynamicObject) -> ObjectStorage {
        object_storage("shop", seaweed, &[], &[], NO_IAM).unwrap()
    }

    #[test]
    fn a_storage_quantity_in_bytes_reads_beyond_32_bits() {
        let mut big = seaweed(&serde_json::json!({}));
        big.data["spec"]["volume"]["requests"]["storage"] = serde_json::json!(10_737_418_240_i64);
        assert_eq!(store(&big).storage.as_deref(), Some("10737418240"));
    }

    fn iam(kind: &str, name: &str, spec: &Value) -> DynamicObject {
        let mut spec = spec.clone();
        spec["seaweedRef"] = serde_json::json!({"name": "files"});
        object(serde_json::json!({
            "apiVersion": API_VERSION, "kind": kind,
            "metadata": {"name": name, "namespace": "shop"},
            "spec": spec
        }))
    }

    /// The four objects of a key `name` as Zeabur makes them, `labelled` or not.
    fn zeabur_key(name: &str, labelled: bool) -> [DynamicObject; 4] {
        let read = serde_json::json!([
            {"effect": "Allow", "actions": ["s3:ListBucket"], "resources": ["media"]},
            {"effect": "Allow", "actions": ["s3:GetObject"], "resources": ["media/*"]}
        ]);
        [
            ("S3Identity", serde_json::json!({})),
            ("S3Policy", serde_json::json!({"statements": read})),
            (
                "S3PolicyBinding",
                serde_json::json!({"policyRef": {"name": name},
                    "subjects": [{"kind": "S3Identity", "name": name}]}),
            ),
            (
                "S3Credentials",
                serde_json::json!({"identityRef": {"name": name}}),
            ),
        ]
        .map(|(kind, spec)| {
            let mut object = iam(kind, name, &spec);
            if labelled {
                object.metadata.labels = Some([(KEY_LABEL.to_owned(), name.to_owned())].into());
            }
            object
        })
    }

    #[test]
    fn only_a_key_zeabur_made_is_managed_and_shows_its_policy() {
        let mut objects: Vec<DynamicObject> = [
            zeabur_key("files-cdn", true),
            zeabur_key("files-hand", false),
            zeabur_key("files-team", true),
            zeabur_key("files-kept", true),
            zeabur_key("files-alias", true),
        ]
        .into_iter()
        .flatten()
        .collect();
        for object in &mut objects {
            match (
                object.types.as_ref().map(|t| t.kind.as_str()),
                object.metadata.name.as_deref(),
            ) {
                (Some("S3Credentials"), Some("files-kept")) => {
                    object.data["spec"]["reclaimPolicy"] = serde_json::json!("Retain");
                }
                (Some("S3Policy"), Some("files-alias")) => {
                    object.data["spec"]["name"] = serde_json::json!("reader");
                }
                _ => {}
            }
        }
        // Another binding also gives files-team's user a policy.
        objects.push(iam(
            "S3PolicyBinding",
            "team",
            &serde_json::json!({"policyRef": {"name": "team"},
                "subjects": [{"name": "files-team"}]}),
        ));
        let of = |kind: &str| -> Vec<DynamicObject> {
            objects
                .iter()
                .filter(|o| o.types.as_ref().is_some_and(|t| t.kind == kind))
                .cloned()
                .collect()
        };
        let store = object_storage(
            "shop",
            &seaweed(&serde_json::json!({})),
            &[],
            &of("S3Credentials"),
            Iam {
                identities: &of("S3Identity"),
                policies: &of("S3Policy"),
                bindings: &of("S3PolicyBinding"),
            },
        )
        .unwrap();
        let keys: Vec<_> = store
            .keys
            .iter()
            .map(|k| {
                (
                    k.name.as_str(),
                    k.managed,
                    k.statements.as_ref().map(Vec::len),
                )
            })
            .collect();
        assert_eq!(
            keys,
            [
                ("files-alias", false, None),
                ("files-cdn", true, Some(2)),
                ("files-hand", false, None),
                ("files-kept", false, None),
                ("files-team", true, None),
            ]
        );
        let cdn = &store.keys[1];
        assert_eq!(
            (
                cdn.secret.as_str(),
                cdn.id_field.as_str(),
                cdn.secret_field.as_str()
            ),
            ("files-cdn", "accessKey", "secretKey")
        );
    }

    #[test]
    fn without_an_app_key_the_store_prefers_a_key_no_policy_limits() {
        let key = |name: &str| {
            iam(
                "S3Credentials",
                name,
                &serde_json::json!({"identityRef": {"name": name}}),
            )
        };
        let credentials = [key("files-cdn"), key("files-owner")];
        let bindings = [iam(
            "S3PolicyBinding",
            "files-cdn",
            &serde_json::json!({"policyRef": {"name": "files-cdn"},
                "subjects": [{"name": "files-cdn"}]}),
        )];
        let store = object_storage(
            "shop",
            &seaweed(&serde_json::json!({})),
            &[],
            &credentials,
            Iam {
                identities: &[],
                policies: &[],
                bindings: &bindings,
            },
        )
        .unwrap();
        assert_eq!(store.access_key.unwrap().name, "files-owner");
    }

    #[test]
    fn a_policy_that_does_not_read_leaves_every_key_without_statements() {
        let credentials = [iam(
            "S3Credentials",
            "files-cdn",
            &serde_json::json!({"identityRef": {"name": "files-cdn"}}),
        )];
        let policies = [
            iam(
                "S3Policy",
                "files-cdn",
                &serde_json::json!({"statements": [
                    {"effect": "Allow", "actions": ["s3:GetObject"], "resources": ["media/*"]}
                ]}),
            ),
            iam(
                "S3Policy",
                "files-odd",
                &serde_json::json!({"statements": [{"effect": "Maybe"}]}),
            ),
        ];
        let bindings = [iam(
            "S3PolicyBinding",
            "files-cdn",
            &serde_json::json!({"policyRef": {"name": "files-cdn"},
                "subjects": [{"name": "files-cdn"}]}),
        )];
        let store = object_storage(
            "shop",
            &seaweed(&serde_json::json!({})),
            &[],
            &credentials,
            Iam {
                identities: &[],
                policies: &policies,
                bindings: &bindings,
            },
        )
        .unwrap();
        assert_eq!(store.keys[0].statements, None);
        assert_eq!(named(&store.errors), ["S3Policy files-odd"]);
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
        let identities = [object(serde_json::json!({
            "apiVersion": API_VERSION, "kind": "S3Identity",
            "metadata": {"name": "files-app", "namespace": "shop"},
            "spec": {"seaweedRef": {"name": "files"}}
        }))];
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
                identities: &identities,
                policies: &[],
                bindings: &[],
            },
        )
        .unwrap();
        assert_eq!(
            (store.state, store.members, store.ready),
            (State::Ready, 4, 4)
        );
        assert_eq!(store.version.as_deref(), Some("4.48"));
        assert_eq!(store.message, None);
        assert_eq!(store.errors, []);
        let connection = store.connection.unwrap();
        assert_eq!(
            (connection.host.as_str(), connection.port),
            ("files-s3.shop.svc", 8333)
        );
        assert_eq!(connection.secret_name, "files-app");
        assert_eq!(connection.username_key.as_deref(), Some("accessKey"));
        assert_eq!(connection.password_key, "secretKey");
        assert_eq!(store.access_key.unwrap().id.as_deref(), Some("AKIA1"));
        let names: Vec<_> = store.buckets.iter().map(|b| b.s3_name.as_str()).collect();
        assert_eq!(names, ["media", "uploads"]);
        let uploads = &store.buckets[1];
        assert_eq!(uploads.deletes_contents, Some(true));
        assert_eq!((uploads.used_bytes, uploads.objects), (Some(2048), Some(3)));
        assert_eq!(store.buckets[0].deletes_contents, Some(false));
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
        let store = store(&seaweed(&serde_json::json!({
            "conditions": [{"type": "Ready", "status": "False",
                "message": "Master: 0/1 ready, Volume: 0/1 ready",
                "reason": "Checked", "lastTransitionTime": "2026-10-23T08:00:00Z"}]
        })));
        assert_eq!((store.state, store.ready), (State::Progressing, 0));
        assert_eq!(
            store.message.as_deref(),
            Some("Master: 0/1 ready, Volume: 0/1 ready")
        );
        assert!(store.connection.is_none());
        assert_eq!(store.storage_class.as_deref(), Some("longhorn"));
    }

    #[test]
    fn a_store_with_no_status_yet_is_progressing() {
        for status in [
            None,
            Some(serde_json::json!(null)),
            Some(serde_json::json!({})),
        ] {
            let mut fresh = seaweed(&serde_json::json!({}));
            match status {
                Some(status) => fresh.data["status"] = status,
                None => {
                    fresh.data.as_object_mut().unwrap().remove("status");
                }
            }
            let store = store(&fresh);
            assert_eq!(
                (store.state, store.members, store.ready),
                (State::Progressing, 4, 0)
            );
            assert_eq!(store.errors, []);
        }
    }

    #[test]
    fn a_status_that_does_not_read_is_an_unreadable_store_and_not_a_state() {
        let statuses = [
            serde_json::json!("Ready"),
            serde_json::json!({"master": {"replicas": "one"}}),
            serde_json::json!({"conditions": [{"type": "Ready", "status": "Maybe"}]}),
            serde_json::json!({"conditions": [{"status": "True"}]}),
            serde_json::json!({"observedGeneration": "first"}),
        ];
        for status in statuses {
            let error = object_storage("shop", &seaweed(&status), &[], &[], NO_IAM).unwrap_err();
            assert_eq!(
                (error.kind.as_str(), error.name.as_str()),
                ("Seaweed", "files")
            );
        }
    }

    #[test]
    fn a_store_that_does_not_read_is_one_row_that_says_so() {
        let mut no_spec = seaweed(&serde_json::json!({}));
        no_spec.data.as_object_mut().unwrap().remove("spec");
        let mut null_spec = seaweed(&serde_json::json!({}));
        null_spec.data["spec"] = serde_json::json!(null);
        let mut odd_count = seaweed(&serde_json::json!({
            "conditions": [{"type": "Ready", "status": "True"}]
        }));
        odd_count.data["spec"]["master"]["replicas"] = serde_json::json!("three");
        let mut no_count = seaweed(&serde_json::json!({}));
        no_count.data["spec"]["filer"] = serde_json::json!({"persistence": {"enabled": true}});
        for bad in [no_spec, null_spec, odd_count, no_count] {
            let error = object_storage("shop", &bad, &[], &[], NO_IAM).unwrap_err();
            let row = ObjectStorage::unreadable("shop", &bad, &error);
            assert_eq!((row.name.as_str(), row.state), ("files", State::Unknown));
            assert!(row.message.as_deref().is_some_and(|m| m.contains("files")));
            assert_eq!((row.members, row.ready), (0, 0));
            assert!(row.connection.is_none() && row.buckets.is_empty());
            assert_eq!(row.object["kind"], "Seaweed");
            assert_eq!(named(&row.errors), ["Seaweed files"]);
            assert!(row.errors[0].names_whole_object());
        }
    }

    #[test]
    fn a_bucket_that_does_not_read_is_named_and_the_others_still_read() {
        let buckets = [
            object(serde_json::json!({
                "apiVersion": API_VERSION, "kind": "Bucket",
                "metadata": {"name": "uploads", "namespace": "shop"},
                "spec": {"seaweedRef": {"name": "files"}, "reclaimPolicy": 3},
                "status": {"phase": "Ready"}
            })),
            object(serde_json::json!({
                "apiVersion": API_VERSION, "kind": "Bucket",
                "metadata": {"name": "media", "namespace": "shop"},
                "spec": {"seaweedRef": {"name": "files"}},
                "status": {"phase": "Ready", "usage": {"sizeBytes": 5, "objectCount": 1}}
            })),
            object(serde_json::json!({
                "apiVersion": API_VERSION, "kind": "Bucket",
                "metadata": {"name": "no-spec", "namespace": "shop"}
            })),
        ];
        let store = object_storage(
            "shop",
            &seaweed(&serde_json::json!({
                "conditions": [{"type": "Ready", "status": "True"}],
                "master": {"replicas": 1, "readyReplicas": 1},
                "volume": {"replicas": 1, "readyReplicas": 1},
                "filer": {"replicas": 1, "readyReplicas": 1},
                "s3": {"replicas": 1, "readyReplicas": 1}
            })),
            &buckets,
            &[],
            NO_IAM,
        )
        .unwrap();
        assert_eq!(store.state, State::Ready);
        let names: Vec<_> = store.buckets.iter().map(|b| b.s3_name.as_str()).collect();
        assert_eq!(names, ["media"]);
        assert_eq!(store.buckets[0].used_bytes, Some(5));
        let gapped = named(&store.errors);
        assert_eq!(gapped, ["Bucket uploads", "Bucket no-spec"]);
    }

    #[test]
    fn credentials_that_do_not_read_may_be_the_stores_so_the_connection_is_unknown() {
        let broken = [
            serde_json::json!({}),
            serde_json::json!({"spec": {"seaweedRef": {"name": "files"}}}),
            serde_json::json!({"spec": {"seaweedRef": {"name": "files"},
                "identityRef": {"name": "app"}}, "status": {"phase": 3}}),
        ];
        for extra in broken {
            let mut credentials = object(serde_json::json!({
                "apiVersion": API_VERSION, "kind": "S3Credentials",
                "metadata": {"name": "files-app", "namespace": "shop"}
            }));
            if let Some(map) = extra.as_object() {
                credentials.data = Value::Object(map.clone());
            }
            let store = object_storage(
                "shop",
                &seaweed(&serde_json::json!({"conditions": [{"type": "Ready", "status": "True"}]})),
                &[],
                &[credentials],
                NO_IAM,
            )
            .unwrap();
            assert!(store.connection.is_none());
            assert_eq!(named(&store.errors), ["S3Credentials files-app"]);
        }
    }

    #[test]
    fn an_iam_object_that_does_not_read_is_named_and_leaves_the_connection() {
        let credentials = [object(serde_json::json!({
            "apiVersion": API_VERSION, "kind": "S3Credentials",
            "metadata": {"name": "files-app", "namespace": "shop"},
            "spec": {"seaweedRef": {"name": "files"}, "identityRef": {"name": "app"},
                     "secretRef": {"name": "files-app-s3"}},
            "status": {"phase": "Ready", "accessKey": "AKIA1", "identityName": "app"}
        }))];
        let policies = [object(serde_json::json!({
            "apiVersion": API_VERSION, "kind": "S3Policy",
            "metadata": {"name": "read-only", "namespace": "shop"},
            "spec": {"seaweedRef": "files"}
        }))];
        let store = object_storage(
            "shop",
            &seaweed(&serde_json::json!({"conditions": [{"type": "Ready", "status": "True"}]})),
            &[],
            &credentials,
            Iam {
                identities: &[],
                policies: &policies,
                bindings: &[],
            },
        )
        .unwrap();
        let connection = store.connection.unwrap();
        assert_eq!(connection.secret_name, "files-app-s3");
        assert_eq!(connection.username.as_deref(), Some("app"));
        let key = store.access_key.unwrap();
        assert_eq!(key.id.as_deref(), Some("AKIA1"));
        assert_eq!(key.phase.as_deref(), Some("Ready"));
        let gapped = named(&store.errors);
        assert_eq!(gapped, ["S3Policy read-only"]);
    }

    #[test]
    fn the_examples_of_the_pinned_release_read() {
        let dir = |name: &str| -> DynamicObject {
            upstream(match name {
                "seaweed" => include_str!(
                    "../fixtures/upstream/seaweedfs-operator-0.1.43/seaweed-example.yaml"
                ),
                "bucket" => include_str!(
                    "../fixtures/upstream/seaweedfs-operator-0.1.43/bucket-example.yaml"
                ),
                "credentials" => include_str!(
                    "../fixtures/upstream/seaweedfs-operator-0.1.43/s3credentials-example.yaml"
                ),
                "identity" => include_str!(
                    "../fixtures/upstream/seaweedfs-operator-0.1.43/s3identity-example.yaml"
                ),
                "policy" => include_str!(
                    "../fixtures/upstream/seaweedfs-operator-0.1.43/s3policy-example.yaml"
                ),
                _ => include_str!(
                    "../fixtures/upstream/seaweedfs-operator-0.1.43/s3policybinding-example.yaml"
                ),
            })
        };
        let mut seaweed = dir("seaweed");
        let mut bucket = dir("bucket");
        let mut credentials = dir("credentials");
        let mut identity = dir("identity");
        let mut policy = dir("policy");
        let mut binding = dir("binding");
        // The examples sit in their own namespaces and name their own stores; put them together.
        for (object, store) in [
            (&mut bucket, "seaweed1"),
            (&mut credentials, "seaweed1"),
            (&mut identity, "seaweed1"),
            (&mut policy, "seaweed1"),
            (&mut binding, "seaweed1"),
        ] {
            object.metadata.namespace = Some("default".to_owned());
            for key in ["seaweedRef", "clusterRef"] {
                if let Some(reference) = object.data["spec"].get_mut(key) {
                    *reference = serde_json::json!({"name": store});
                }
            }
        }
        seaweed.metadata.namespace = Some("default".to_owned());
        let store = object_storage(
            "default",
            &seaweed,
            &[bucket],
            &[credentials],
            Iam {
                identities: &[identity],
                policies: &[policy],
                bindings: &[binding],
            },
        )
        .unwrap();
        assert_eq!(store.members, 3 + 1 + 2 + 1);
        assert_eq!(store.storage.as_deref(), Some("2Gi"));
        assert_eq!(store.image.as_deref(), Some("chrislusf/seaweedfs:latest"));
        assert_eq!(store.buckets[0].s3_name, "photos");
        assert_eq!(store.buckets[0].deletes_contents, Some(false));
        assert_eq!(store.iam.len(), 4);
        let connection = store.connection.unwrap();
        assert_eq!(connection.secret_name, "alice-s3-secret");
        // The examples are manifests to apply: they have no `status`, which is not a gap.
        assert_eq!(store.errors, []);
    }

    #[test]
    fn extra_fields_and_a_new_open_set_value_still_read() {
        let mut newer = seaweed(&serde_json::json!({
            "conditions": [{"type": "AFutureOne", "status": "True", "futureField": 1}],
            "master": {"replicas": 1, "readyReplicas": 1, "futureStatus": {"a": 1}},
            "futureStatus": [1, 2]
        }));
        newer.data["spec"]["futureSpec"] = serde_json::json!({"a": [1, 2]});
        newer.data["spec"]["volume"]["futureKnob"] = serde_json::json!(true);
        let buckets = [object(serde_json::json!({
            "apiVersion": API_VERSION, "kind": "Bucket",
            "metadata": {"name": "media", "namespace": "shop"},
            "spec": {"seaweedRef": {"name": "files"}, "reclaimPolicy": "ASoonNewPolicy", "extra": 1},
            "status": {"phase": "ANewPhase", "conditions": [{"type": "Ready", "status": "False",
                "message": "m"}]}
        }))];
        let store = object_storage("shop", &newer, &buckets, &[], NO_IAM).unwrap();
        assert_eq!(store.version.as_deref(), Some("4.48"));
        // No `Ready` condition yet: the operator has not reported.
        assert_eq!(store.state, State::Progressing);
        assert_eq!(store.errors, []);
        assert_eq!(store.buckets[0].phase.as_deref(), Some("ANewPhase"));
        assert_eq!(store.buckets[0].deletes_contents, None);
        assert_eq!(store.buckets[0].message.as_deref(), Some("m"));
    }

    #[test]
    fn readiness_follows_the_conditions_and_the_conditions_are_sent_as_written() {
        for (conditions, readiness) in crate::cases::conditions() {
            let status = crate::cases::with(serde_json::json!({}), conditions.as_ref());
            let store = store(&seaweed(&status));
            assert_eq!(
                store.readiness.map(|r| (r.status, r.reason)),
                Some(readiness)
            );
            assert_eq!(store.conditions, crate::cases::sent(conditions.as_ref()));
        }
    }

    #[test]
    fn a_buckets_health_comes_from_its_phase() {
        for (phase, health) in [
            (Some("Ready"), Health::Ok),
            (Some("Failed"), Health::Fail),
            (Some("Terminating"), Health::Progress),
            (Some("ANewPhase"), Health::Idle),
            (None, Health::Progress),
        ] {
            assert_eq!(bucket_health(phase), health, "{phase:?}");
        }
    }

    fn created(kind: &str, minutes_ago: i64, status: Option<Value>) -> DynamicObject {
        let created = Timestamp::UNIX_EPOCH
            .checked_add(k8s_openapi::jiff::SignedDuration::from_mins(
                60 - minutes_ago,
            ))
            .unwrap();
        let mut value = serde_json::json!({
            "apiVersion": API_VERSION, "kind": kind,
            "metadata": {"name": "files", "namespace": "shop", "creationTimestamp": created.to_string()},
            "spec": {}
        });
        if kind == "Seaweed" {
            value["spec"] = seaweed(&Value::Null).data["spec"].clone();
        }
        if let Some(status) = status {
            value["status"] = status;
        }
        object(value)
    }

    #[test]
    fn an_object_without_a_status_after_a_minute_is_unhandled() {
        let now = Timestamp::UNIX_EPOCH
            .checked_add(k8s_openapi::jiff::SignedDuration::from_mins(60))
            .unwrap();
        let fresh = created("Seaweed", 0, None);
        let old = created("Seaweed", 5, None);
        let handled = created("Seaweed", 5, Some(serde_json::json!({"master": 1})));
        assert!(
            !unhandled(&[fresh], &[], now),
            "the operator may not have run yet"
        );
        assert!(unhandled(&[old], &[], now));
        assert!(!unhandled(&[handled], &[], now));
        let bucket = created("Bucket", 5, None);
        assert!(unhandled(&[], &[bucket], now));
        let bucket = created("Bucket", 5, Some(serde_json::json!({"phase": "Ready"})));
        assert!(!unhandled(&[], &[bucket], now));
    }
}
