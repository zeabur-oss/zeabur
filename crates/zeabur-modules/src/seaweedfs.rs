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

mod view;

use std::collections::BTreeMap;

use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use k8s_openapi::apimachinery::pkg::util::intstr::IntOrString;
use k8s_openapi::jiff::Timestamp;
use serde::Serialize;
use serde_json::{Value, json};
use utoipa::ToSchema;
use zeabur_kube::DynamicObject;
use zeabur_model::readiness::{self, Condition, GenericStatus, Reason, Status};
use zeabur_model::{Field, ViewGap};

use self::view::OPERATOR;
use crate::databases::{self, Connection, State};
use crate::view::{read, unique};
use crate::{Module, NotReadable, Read, filled};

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
    /// Deleting the object deletes the bucket and its contents; absent when `spec.reclaimPolicy`
    /// does not read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deletes_contents: Option<bool>,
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
    /// The fields that do not read, each leaving out only what needs it: the state without the
    /// part counts, the connection without the Secret, a shown value without its field.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unread: Vec<ViewGap>,
}

/// The fields that did not read, by the conclusion that needs them.
#[derive(Default)]
struct Gaps {
    /// The state and the part counts.
    state: Vec<ViewGap>,
    /// A value only shown.
    shown: Vec<ViewGap>,
    /// Where to connect and the access key.
    connection: Vec<ViewGap>,
}

fn name_of(object: &DynamicObject) -> String {
    object.metadata.name.clone().unwrap_or_default()
}

/// `gaps`, each naming the object they are of.
fn of(kind: &str, object: &DynamicObject, gaps: Vec<ViewGap>) -> Vec<ViewGap> {
    let label = format!("{kind} {}", name_of(object));
    gaps.into_iter().map(|gap| gap.of(&label)).collect()
}

/// The name of the `Seaweed` that a reference points at, from an object of `namespace`; `None`
/// for a reference into another namespace.
fn store_in(namespace: Option<&str>, name: &str, ref_namespace: Option<&str>) -> Option<String> {
    if ref_namespace.is_some() && ref_namespace != namespace {
        return None;
    }
    Some(name.to_owned())
}

/// The `Seaweed` that `reference`, a field at `path`, points at. A reference that does not read
/// names none, and leaves its gaps.
fn referenced(
    reference: &Field<view::SeaweedRef>,
    path: &str,
    required: bool,
    namespace: Option<&str>,
    gaps: &mut Vec<ViewGap>,
) -> Option<String> {
    let before = gaps.len();
    let found = if required {
        reference.need(path, OPERATOR, gaps)
    } else {
        reference.get(path, OPERATOR, gaps)
    }?;
    let name = found.name.need(&format!("{path}.name"), OPERATOR, gaps);
    let ref_namespace = found
        .namespace
        .get(&format!("{path}.namespace"), OPERATOR, gaps);
    if gaps.len() > before {
        return None;
    }
    store_in(namespace, name?, ref_namespace.map(String::as_str))
}

/// An object of a `Seaweed`'s namespace, with the store it belongs to.
struct Located<'a, V> {
    object: &'a DynamicObject,
    view: V,
    /// The `Seaweed` it names; none when it names none, or the reference does not read.
    store: Option<String>,
    /// Why the store is not known, which holds for every store: the object may be theirs.
    undetermined: Vec<ViewGap>,
}

fn locate<'a, V: serde::de::DeserializeOwned>(
    object: &'a DynamicObject,
    kind: &str,
    store_of: impl FnOnce(&V, Option<&str>, &mut Vec<ViewGap>) -> Option<String>,
) -> Result<Located<'a, V>, NotReadable> {
    let view: V = read(object, OPERATOR)?;
    let mut gaps = Vec::new();
    let store = store_of(&view, object.metadata.namespace.as_deref(), &mut gaps);
    Ok(Located {
        object,
        view,
        store,
        undetermined: of(kind, object, gaps),
    })
}

/// The `Seaweed` of an `S3Identity`, `S3Policy` or `S3PolicyBinding`.
fn referring_store(
    view: &view::Referring,
    namespace: Option<&str>,
    gaps: &mut Vec<ViewGap>,
) -> Option<String> {
    let Some(spec) = &view.spec else {
        gaps.push(ViewGap::unset("spec", OPERATOR));
        return None;
    };
    referenced(&spec.seaweed_ref, "spec.seaweedRef", true, namespace, gaps)
}

/// The `Seaweed` a `Bucket` is in: `seaweedRef`, or `clusterRef`, its deprecated alias that
/// buckets made before the rename keep, since both fields are immutable.
fn bucket_store(
    view: &view::Bucket,
    namespace: Option<&str>,
    gaps: &mut Vec<ViewGap>,
) -> Option<String> {
    let Some(spec) = &view.spec else {
        gaps.push(ViewGap::unset("spec", OPERATOR));
        return None;
    };
    referenced(&spec.seaweed_ref, "spec.seaweedRef", false, namespace, gaps)
        .or_else(|| referenced(&spec.cluster_ref, "spec.clusterRef", false, namespace, gaps))
}

/// The `Seaweed` an `S3Credentials` is for.
fn credentials_store(
    view: &view::Credentials,
    namespace: Option<&str>,
    gaps: &mut Vec<ViewGap>,
) -> Option<String> {
    let Some(spec) = &view.spec else {
        gaps.push(ViewGap::unset("spec", OPERATOR));
        return None;
    };
    referenced(&spec.seaweed_ref, "spec.seaweedRef", true, namespace, gaps)
}

/// The message of the first condition of a bucket that is not true.
fn trouble(status: Option<&view::BucketStatus>, gaps: &mut Vec<ViewGap>) -> Option<String> {
    let conditions = status?
        .conditions
        .get("status.conditions", OPERATOR, gaps)?;
    conditions
        .iter()
        .find(|c| {
            c.status
                .get("status.conditions[].status", OPERATOR, gaps)
                .is_some_and(|s| s != "True")
        })
        .and_then(|c| filled(c.message.value()))
}

fn bucket(namespace: &str, located: &Located<'_, view::Bucket>, gaps: &mut Vec<ViewGap>) -> Bucket {
    let name = name_of(located.object);
    let mut own = Vec::new();
    let spec = located.view.spec.as_ref();
    let status = located.view.status.as_ref();
    let usage = status.and_then(|s| s.usage.get("status.usage", OPERATOR, &mut own));
    let bucket = Bucket {
        origin: zeabur_model::Origin::complete(API_VERSION, "Bucket", Some(namespace), &name),
        s3_name: filled(
            status.and_then(|s| s.bucket_name.get("status.bucketName", OPERATOR, &mut own)),
        )
        .or_else(|| filled(spec.and_then(|s| s.name.get("spec.name", OPERATOR, &mut own))))
        .unwrap_or_else(|| name.clone()),
        phase: status
            .and_then(|s| s.phase.get("status.phase", OPERATOR, &mut own))
            .cloned(),
        message: trouble(status, &mut own),
        used_bytes: usage.and_then(|u| {
            u.size_bytes
                .get("status.usage.sizeBytes", OPERATOR, &mut own)
                .copied()
        }),
        objects: usage.and_then(|u| {
            u.object_count
                .get("status.usage.objectCount", OPERATOR, &mut own)
                .copied()
        }),
        // Without `reclaimPolicy` the operator keeps the contents.
        deletes_contents: spec.and_then(|s| match &s.reclaim_policy {
            Field::Absent => Some(false),
            policy @ (Field::Read(_) | Field::Unread(_)) => policy
                .get("spec.reclaimPolicy", OPERATOR, &mut own)
                .map(|p| p == "Delete"),
        }),
        name,
    };
    gaps.extend(of("Bucket", located.object, own));
    bucket
}

/// The access key of a store: the `S3Credentials` named `<store>-app`, as Zeabur makes it, else the
/// first by name.
fn access_key<'a, 'b>(
    store: &str,
    credentials: &'b [Located<'a, view::Credentials>],
) -> Option<&'b Located<'a, view::Credentials>> {
    let own = format!("{store}-app");
    credentials
        .iter()
        .filter(|c| c.store.as_deref() == Some(store))
        .min_by_key(|c| {
            (
                c.object.metadata.name.as_deref() != Some(&own),
                c.object.metadata.name.clone(),
            )
        })
}

/// The pods asked for and ready, over the parts the spec runs. A part's count that does not read
/// leaves the pods unknown.
fn counts(
    spec: &view::SeaweedSpec,
    status: &view::SeaweedStatus,
    gaps: &mut Vec<ViewGap>,
) -> (i64, i64) {
    let parts = [
        (
            "master",
            spec.master
                .get("spec.master", OPERATOR, gaps)
                .map(|p| &p.replicas),
            &status.master,
        ),
        (
            "volume",
            spec.volume
                .get("spec.volume", OPERATOR, gaps)
                .map(|p| &p.replicas),
            &status.volume,
        ),
        (
            "filer",
            spec.filer
                .get("spec.filer", OPERATOR, gaps)
                .map(|p| &p.replicas),
            &status.filer,
        ),
        (
            "s3",
            spec.s3.get("spec.s3", OPERATOR, gaps).map(|p| &p.replicas),
            &status.s3,
        ),
    ];
    let (mut members, mut ready) = (0, 0);
    for (part, replicas, counted) in parts {
        let Some(replicas) = replicas else { continue };
        let asked = replicas
            .need(&format!("spec.{part}.replicas"), OPERATOR, gaps)
            .copied();
        let counted = counted.get(&format!("status.{part}"), OPERATOR, gaps);
        let running = counted
            .and_then(|c| {
                c.replicas
                    .get(&format!("status.{part}.replicas"), OPERATOR, gaps)
            })
            .copied();
        let up = counted
            .and_then(|c| {
                c.ready_replicas
                    .get(&format!("status.{part}.readyReplicas"), OPERATOR, gaps)
            })
            .copied();
        members += running.or(asked).unwrap_or(0);
        ready += up.unwrap_or(0);
    }
    (members, ready)
}

/// A `Seaweed`'s conditions whose type and status read.
fn conditions(status: &view::SeaweedStatus, gaps: &mut Vec<ViewGap>) -> Vec<Condition> {
    let Some(list) = status.conditions.get("status.conditions", OPERATOR, gaps) else {
        return Vec::new();
    };
    list.iter()
        .filter_map(|c| {
            let type_ = c.kind.need("status.conditions[].type", OPERATOR, gaps);
            let state = c.status.need("status.conditions[].status", OPERATOR, gaps);
            Some(Condition {
                type_: type_?.clone(),
                status: state?.clone(),
                reason: c.reason.value().cloned(),
                message: c.message.value().cloned(),
            })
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
/// it is not is degraded. A `Seaweed` with no conditions yet is not reconciled, so progressing.
fn state(metadata: &ObjectMeta, status: &GenericStatus, members: i64, ready: i64) -> State {
    let readiness = readiness::generic(metadata, status).readiness;
    match readiness.status {
        Status::Failed => State::Failed,
        Status::InProgress if readiness.reason == Reason::NotReady && ready > 0 => State::Degraded,
        Status::InProgress => State::Progressing,
        Status::Current if readiness.reason == Reason::Ready => {
            databases::by_members(members, ready)
        }
        Status::Current if status.conditions.is_empty() => State::Progressing,
        Status::Current => State::Unknown,
    }
}

/// The IAM objects of a namespace besides its `S3Credentials`.
#[derive(Debug, Clone, Copy)]
pub struct Iam<'a> {
    /// Its `S3Identity` objects.
    pub identities: &'a [DynamicObject],
    /// Its `S3Policy` objects.
    pub policies: &'a [DynamicObject],
    /// Its `S3PolicyBinding` objects.
    pub bindings: &'a [DynamicObject],
}

/// The object as written, without `status` and `managedFields`: the YAML view, whose fields are
/// the cluster's, so it is JSON.
fn written(object: &DynamicObject) -> Value {
    let mut value = serde_json::to_value(object).unwrap_or_default();
    if let Some(map) = value.as_object_mut() {
        map.remove("status");
        map.insert("apiVersion".to_owned(), json!(API_VERSION));
        map.insert("kind".to_owned(), json!("Seaweed"));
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

/// The `requests` entry `storage`, when the map is read and has it.
fn storage_request(requests: &BTreeMap<String, IntOrString>) -> Option<String> {
    requests
        .get("storage")
        .map(quantity)
        .filter(|s| !s.is_empty())
}

/// One `Seaweed` as an object store, with its buckets and the access key services use.
///
/// # Errors
///
/// When one of the objects is not the shape its kind has at all, such as a `spec` that is not a
/// map. A field that does not read leaves out only what needs it, and is named in `unread`.
#[expect(
    clippy::too_many_lines,
    reason = "one object's fields, read top to bottom"
)]
pub fn object_storage(
    namespace: &str,
    seaweed: &DynamicObject,
    buckets: &[DynamicObject],
    credentials: &[DynamicObject],
    iam: Iam<'_>,
) -> Result<ObjectStorage, NotReadable> {
    let view: view::Seaweed = read(seaweed, OPERATOR)?;
    let name = name_of(seaweed);
    let mut gaps = Gaps::default();
    if view.spec.is_none() {
        // Without a spec nothing is known of the parts or where to connect.
        for own in [&mut gaps.state, &mut gaps.shown, &mut gaps.connection] {
            own.push(ViewGap::unset("spec", OPERATOR));
        }
    }
    let spec = view.spec.unwrap_or_default();
    let status = view.status.unwrap_or_default();
    let buckets = buckets
        .iter()
        .map(|o| locate(o, "Bucket", bucket_store))
        .collect::<Result<Vec<_>, _>>()?;
    let credentials = credentials
        .iter()
        .map(|o| locate(o, "S3Credentials", credentials_store))
        .collect::<Result<Vec<_>, _>>()?;
    let identities = iam
        .identities
        .iter()
        .map(|o| locate(o, "S3Identity", referring_store))
        .collect::<Result<Vec<_>, _>>()?;
    let policies = iam
        .policies
        .iter()
        .map(|o| locate(o, "S3Policy", referring_store))
        .collect::<Result<Vec<_>, _>>()?;
    let bindings = iam
        .bindings
        .iter()
        .map(|o| locate(o, "S3PolicyBinding", referring_store))
        .collect::<Result<Vec<_>, _>>()?;
    // An object whose store is not known may be this one's.
    for located in &buckets {
        gaps.shown.extend(located.undetermined.iter().cloned());
    }
    for located in &credentials {
        gaps.connection.extend(located.undetermined.iter().cloned());
    }
    for undetermined in identities
        .iter()
        .map(|l| &l.undetermined)
        .chain(policies.iter().map(|l| &l.undetermined))
        .chain(bindings.iter().map(|l| &l.undetermined))
    {
        gaps.shown.extend(undetermined.iter().cloned());
    }

    let (members, ready) = counts(&spec, &status, &mut gaps.state);
    let listed = conditions(&status, &mut gaps.state);
    let generic = GenericStatus {
        observed_generation: status
            .observed_generation
            .get("status.observedGeneration", OPERATOR, &mut gaps.state)
            .copied(),
        conditions: listed.clone(),
    };
    let state = if gaps.state.is_empty() {
        state(&seaweed.metadata, &generic, members, ready)
    } else {
        State::Unknown
    };
    let image = filled(spec.image.get("spec.image", OPERATOR, &mut gaps.shown));
    let volume = spec.volume.get("spec.volume", OPERATOR, &mut gaps.shown);
    let storage = volume
        .and_then(|v| {
            v.requests
                .get("spec.volume.requests", OPERATOR, &mut gaps.shown)
        })
        .and_then(storage_request);
    let storage_class = volume.and_then(|v| {
        filled(
            v.storage_class_name
                .get("spec.volume.storageClassName", OPERATOR, &mut gaps.shown),
        )
    });
    let version = filled(spec.version.get("spec.version", OPERATOR, &mut gaps.shown))
        .or_else(|| image.as_deref().and_then(databases::tag).map(str::to_owned));
    let port = spec
        .s3
        .get("spec.s3", OPERATOR, &mut gaps.connection)
        .and_then(|s3| s3.port.get("spec.s3.port", OPERATOR, &mut gaps.connection))
        .and_then(|p| u16::try_from(*p).ok())
        .unwrap_or(8333);

    let key = access_key(&name, &credentials);
    let mut own = Vec::new();
    let mut display = Vec::new();
    let secret = key.and_then(|k| {
        let spec = k.view.spec.as_ref()?;
        let reference = spec.secret_ref.get("spec.secretRef", OPERATOR, &mut own);
        let named = |field: Option<&Field<String>>, path: &str, own: &mut Vec<ViewGap>| {
            filled(field.and_then(|f| f.get(path, OPERATOR, own)))
        };
        let secret = named(reference.map(|r| &r.name), "spec.secretRef.name", &mut own)
            .or_else(|| k.object.metadata.name.clone())
            .unwrap_or_default();
        let access = named(
            reference.map(|r| &r.access_key_field),
            "spec.secretRef.accessKeyField",
            &mut own,
        )
        .unwrap_or_else(|| "accessKey".to_owned());
        let private = named(
            reference.map(|r| &r.secret_key_field),
            "spec.secretRef.secretKeyField",
            &mut own,
        )
        .unwrap_or_else(|| "secretKey".to_owned());
        let user = filled(k.view.status.as_ref().and_then(|s| {
            s.identity_name
                .get("status.identityName", OPERATOR, &mut display)
        }))
        .or_else(|| {
            filled(
                spec.identity_ref
                    .need("spec.identityRef", OPERATOR, &mut own)
                    .and_then(|r| r.name.need("spec.identityRef.name", OPERATOR, &mut own)),
            )
        });
        Some((secret, access, private, user))
    });
    let access = key.map(|k| {
        let status = k.view.status.as_ref();
        AccessKey {
            name: name_of(k.object),
            user: secret
                .as_ref()
                .and_then(|s| s.3.clone())
                .unwrap_or_default(),
            id: filled(
                status.and_then(|s| s.access_key.get("status.accessKey", OPERATOR, &mut display)),
            ),
            phase: status
                .and_then(|s| s.phase.get("status.phase", OPERATOR, &mut display))
                .cloned(),
        }
    });
    if let Some(k) = key {
        gaps.connection.extend(of("S3Credentials", k.object, own));
        // The access key id and phase are shown; the Secret is where the connection reads them.
        gaps.shown.extend(of("S3Credentials", k.object, display));
    }

    let mut rows: Vec<Bucket> = buckets
        .iter()
        .filter(|b| b.store.as_deref() == Some(name.as_str()))
        .map(|b| bucket(namespace, b, &mut gaps.shown))
        .collect();
    rows.sort_by(|a, b| a.s3_name.cmp(&b.s3_name));

    let mut objects: Vec<zeabur_model::Origin> = [
        (
            "S3Credentials",
            credentials
                .iter()
                .map(|l| (l.object, &l.store))
                .collect::<Vec<_>>(),
        ),
        (
            "S3Identity",
            identities.iter().map(|l| (l.object, &l.store)).collect(),
        ),
        (
            "S3Policy",
            policies.iter().map(|l| (l.object, &l.store)).collect(),
        ),
        (
            "S3PolicyBinding",
            bindings.iter().map(|l| (l.object, &l.store)).collect(),
        ),
    ]
    .into_iter()
    .flat_map(|(kind, found)| {
        found
            .into_iter()
            .filter(|(_, store)| store.as_deref() == Some(name.as_str()))
            .filter_map(move |(object, _)| {
                Some(zeabur_model::Origin::complete(
                    API_VERSION,
                    kind,
                    Some(namespace),
                    object.metadata.name.as_deref()?,
                ))
            })
    })
    .collect();
    objects.sort_by(|a, b| (&a.kind, &a.name).cmp(&(&b.kind, &b.name)));

    let connection = if gaps.connection.is_empty() {
        secret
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
            })
    } else {
        None
    };
    let message = (state != State::Ready)
        .then(|| ready_message(&listed))
        .flatten();
    Ok(ObjectStorage {
        origin: zeabur_model::Origin::complete(API_VERSION, "Seaweed", Some(namespace), &name),
        state,
        message,
        members,
        ready,
        version,
        image,
        storage,
        storage_class,
        iam: objects,
        connection,
        access_key: access,
        buckets: rows,
        created_at: seaweed.metadata.creation_timestamp.as_ref().map(|t| t.0),
        object: written(seaweed),
        pods: Vec::new(),
        unread: unique(&[gaps.state, gaps.shown, gaps.connection].concat()),
        name,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(store.unread, Vec::<ViewGap>::new());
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
    fn a_store_the_operator_has_not_reported_on_is_progressing_without_a_gap() {
        for status in [None, Some(serde_json::json!(null))] {
            let mut fresh = seaweed(&serde_json::json!({}));
            match status {
                Some(null) => fresh.data["status"] = null,
                None => {
                    fresh.data.as_object_mut().unwrap().remove("status");
                }
            }
            let store = store(&fresh);
            assert_eq!((store.state, store.members), (State::Progressing, 4));
            assert_eq!(store.unread, []);
        }
    }

    #[test]
    fn a_store_with_no_spec_says_so_and_does_not_read_as_a_default() {
        for spec in [Some(serde_json::json!(null)), None] {
            let mut bare = seaweed(&serde_json::json!({
                "conditions": [{"type": "Ready", "status": "True"}]
            }));
            match spec {
                Some(null) => bare.data["spec"] = null,
                None => {
                    bare.data.as_object_mut().unwrap().remove("spec");
                }
            }
            let store = store(&bare);
            assert_eq!(store.state, State::Unknown);
            assert!(store.connection.is_none());
            assert!(
                store
                    .unread
                    .iter()
                    .any(|g| g.path == "spec" && g.reason == zeabur_model::ViewGapReason::Unset)
            );
        }
    }

    #[test]
    fn a_part_count_of_another_shape_leaves_only_the_state_unknown() {
        let mut odd = seaweed(&serde_json::json!({
            "conditions": [{"type": "Ready", "status": "True"}]
        }));
        odd.data["spec"]["master"]["replicas"] = serde_json::json!("three");
        let store = store(&odd);
        assert_eq!(store.state, State::Unknown);
        assert_eq!(store.version.as_deref(), Some("4.48"));
        assert_eq!(store.storage.as_deref(), Some("10Gi"));
        assert!(
            store
                .unread
                .iter()
                .any(|g| g.path == "spec.master.replicas")
        );
    }

    #[test]
    fn a_bucket_field_of_another_shape_is_named_and_leaves_the_rest() {
        let buckets = [object(serde_json::json!({
            "apiVersion": API_VERSION, "kind": "Bucket",
            "metadata": {"name": "uploads", "namespace": "shop"},
            "spec": {"seaweedRef": {"name": "files"}, "reclaimPolicy": 3},
            "status": {"phase": "Ready", "usage": {"sizeBytes": "big", "objectCount": 3}}
        }))];
        let store = object_storage(
            "shop",
            &seaweed(&serde_json::json!({
                "conditions": [{"type": "Ready", "status": "True"}],
                "master": {"replicas": 1, "readyReplicas": 1}
            })),
            &buckets,
            &[],
            NO_IAM,
        )
        .unwrap();
        let bucket = &store.buckets[0];
        assert_eq!(bucket.deletes_contents, None);
        assert_eq!((bucket.used_bytes, bucket.objects), (None, Some(3)));
        assert_eq!(bucket.phase.as_deref(), Some("Ready"));
        let paths: Vec<_> = store.unread.iter().map(|g| g.path.as_str()).collect();
        assert!(paths.contains(&"spec.reclaimPolicy"));
        assert!(paths.contains(&"status.usage.sizeBytes"));
    }

    #[test]
    fn a_bucket_or_credentials_with_no_spec_may_be_the_stores_so_the_connection_is_unknown() {
        let credentials = [object(serde_json::json!({
            "apiVersion": API_VERSION, "kind": "S3Credentials",
            "metadata": {"name": "files-app", "namespace": "shop"}
        }))];
        let store = object_storage(
            "shop",
            &seaweed(&serde_json::json!({"conditions": [{"type": "Ready", "status": "True"}]})),
            &[],
            &credentials,
            NO_IAM,
        )
        .unwrap();
        assert!(store.connection.is_none());
        assert!(store.unread.iter().any(|g| {
            g.object.as_deref() == Some("S3Credentials files-app") && g.path == "spec"
        }));
    }

    #[test]
    fn a_status_of_the_key_that_does_not_read_only_costs_what_is_shown() {
        let credentials = [object(serde_json::json!({
            "apiVersion": API_VERSION, "kind": "S3Credentials",
            "metadata": {"name": "files-app", "namespace": "shop"},
            "spec": {"seaweedRef": {"name": "files"}, "identityRef": {"name": "app"},
                     "secretRef": {"name": "files-app-s3"}},
            "status": {"phase": 3, "accessKey": ["AKIA1"], "identityName": {"a": 1}}
        }))];
        let store = object_storage(
            "shop",
            &seaweed(&serde_json::json!({"conditions": [{"type": "Ready", "status": "True"}]})),
            &[],
            &credentials,
            NO_IAM,
        )
        .unwrap();
        assert!(store.connection.is_some());
        let paths: Vec<&str> = store.unread.iter().map(|g| g.path.as_str()).collect();
        assert!(paths.contains(&"status.phase") && paths.contains(&"status.accessKey"));
        assert!(paths.contains(&"status.identityName"));
        assert_eq!(store.connection.unwrap().username.as_deref(), Some("app"));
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
        assert_eq!(connection.secret, "alice-s3-secret");
        // The examples are manifests to apply: they have no `status`, which is not a gap.
        assert_eq!(store.unread, []);
    }

    #[test]
    fn extra_fields_and_a_new_enum_value_still_read() {
        let mut newer = seaweed(&serde_json::json!({
            "conditions": [{"type": "Ready", "status": "Maybe", "futureField": 1}],
            "master": {"replicas": 1, "readyReplicas": 1, "futureStatus": {"a": 1}},
            "futureStatus": [1, 2]
        }));
        newer.data["spec"]["futureSpec"] = serde_json::json!({"a": [1, 2]});
        newer.data["spec"]["volume"]["futureKnob"] = serde_json::json!(true);
        let buckets = [object(serde_json::json!({
            "apiVersion": API_VERSION, "kind": "Bucket",
            "metadata": {"name": "media", "namespace": "shop"},
            "spec": {"seaweedRef": {"name": "files"}, "reclaimPolicy": "ASoonNewPolicy", "extra": 1},
            "status": {"phase": "ANewPhase", "conditions": [{"status": "Maybe", "message": "m"}]}
        }))];
        let store = object_storage("shop", &newer, &buckets, &[], NO_IAM).unwrap();
        assert_eq!(store.version.as_deref(), Some("4.48"));
        // A status Zeabur does not know is not "True", and it reads.
        assert_eq!(store.state, State::Unknown);
        assert_eq!(store.unread, Vec::<ViewGap>::new());
        assert_eq!(store.buckets[0].phase.as_deref(), Some("ANewPhase"));
        assert_eq!(store.buckets[0].deletes_contents, Some(false));
        assert_eq!(store.buckets[0].message.as_deref(), Some("m"));
    }
}
