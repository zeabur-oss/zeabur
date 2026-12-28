#![doc = include_str!("../README.md")]
#![cfg_attr(
    test,
    allow(
        clippy::disallowed_types,
        clippy::disallowed_methods,
        reason = "tests build JSON fixtures; the non-test build checks production code"
    )
)]

pub mod admission;
pub mod redact;
pub mod refusals;
mod run;
pub mod sealing;

use std::collections::BTreeMap;
use std::sync::Arc;

use kube::api::TypeMeta;
pub use run::{Step, Stopped, effect, problem, run, run_to_end, to_end};
use serde::{Deserialize, Serialize};
#[expect(
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
use serde_json::Value;
use utoipa::ToSchema;
use zeabur_core::problem::{AppliedObject, Kind, Problem};
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_kube::k8s_openapi::jiff::Timestamp;
use zeabur_kube::{
    Cluster, Identity, ObjectTarget, Preconditions, ResourceRef, WriteBody, WriteRequest,
};
use zeabur_plan::{FieldManager, Fill, Write};

use crate::sealing::{self as token, PlanKey, TokenError};

/// The object a cluster write addresses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct WriteTarget {
    /// `apiVersion`.
    pub api_version: String,
    /// The kind.
    pub kind: String,
    /// The resource (plural).
    pub plural: String,
    /// The namespace; empty for a cluster-scoped object.
    #[serde(default)]
    pub namespace: String,
    /// The name.
    pub name: String,
}

impl WriteTarget {
    /// The object `name` of `resource` in `namespace` (empty for a cluster-scoped one).
    #[must_use]
    pub fn of(resource: &ResourceRef, namespace: &str, name: &str) -> Self {
        Self {
            api_version: resource.api_version(),
            kind: resource.kind.clone(),
            plural: resource.resource.clone(),
            namespace: namespace.to_owned(),
            name: name.to_owned(),
        }
    }

    /// The API group, empty for the core group.
    #[must_use]
    pub fn group(&self) -> &str {
        self.api_version
            .rsplit_once('/')
            .map_or("", |(group, _)| group)
    }

    /// Whether this is `plural` in `group`.
    #[must_use]
    pub fn is(&self, group: &str, plural: &str) -> bool {
        self.group() == group && self.plural == plural
    }

    /// The object as a request addresses it.
    #[must_use]
    pub fn object(&self) -> ObjectTarget {
        ObjectTarget {
            api_version: self.api_version.clone(),
            kind: self.kind.clone(),
            plural: self.plural.clone(),
            namespace: self.namespace.clone(),
            name: self.name.clone(),
        }
    }

    /// The object as a problem names it: its kind, name and namespace.
    #[must_use]
    pub fn shown(&self) -> String {
        if self.namespace.is_empty() {
            format!("{} {}", self.kind, self.name)
        } else {
            format!("{} {} in {}", self.kind, self.name, self.namespace)
        }
    }
}

/// One write of a cluster plan: shown with its YAML, and sent back to `apply` unchanged.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ClusterWrite {
    /// The object.
    pub target: WriteTarget,
    /// The write.
    pub write: Write,
    /// The Secret value the apply fills in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill: Option<Fill>,
    /// The object as it is, YAML; absent for a creation and for a Secret. The apply ignores it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before_yaml: Option<String>,
    /// The object as it will be, YAML, a Secret's values hidden; absent for a deletion. The
    /// apply ignores it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after_yaml: Option<String>,
}

impl ClusterWrite {
    /// `write` of `target`, shown as `before` and `after`.
    #[must_use]
    #[expect(
        clippy::disallowed_types,
        reason = "a plan write carries the raw object of any kind"
    )]
    pub fn new(
        target: WriteTarget,
        write: Write,
        before: Option<&Value>,
        after: Option<&Value>,
    ) -> Self {
        Self {
            target,
            write,
            fill: None,
            before_yaml: before.and_then(yaml),
            after_yaml: after.and_then(yaml),
        }
    }

    /// A creation of `target` from `body`, shown as `shown`.
    #[must_use]
    #[expect(
        clippy::disallowed_types,
        reason = "a plan write carries the raw object of any kind"
    )]
    pub fn create(target: WriteTarget, body: Value, shown: &Value) -> Self {
        Self::new(target, Write::Create { body }, None, Some(shown))
    }

    /// A deletion of `target`, made only if it still has `meta`'s uid and resourceVersion.
    #[must_use]
    pub fn delete(
        target: WriteTarget,
        uid: Option<String>,
        resource_version: Option<String>,
    ) -> Self {
        Self::new(
            target,
            Write::Delete {
                uid,
                resource_version,
            },
            None,
            None,
        )
    }
}

/// The YAML view of a raw object a plan shows.
#[must_use]
#[expect(
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
pub fn yaml(object: &Value) -> Option<String> {
    zeabur_graph::manifest::to_yaml(&zeabur_graph::manifest::clean(object)).ok()
}

/// Whether `object` carries a Zeabur Catalog template's label.
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
#[must_use]
pub fn of_template(object: &Value) -> bool {
    object
        .pointer("/metadata/labels")
        .and_then(|labels| labels.get(zeabur_catalog::templates::TEMPLATE_LABEL))
        .is_some()
}

/// Where an object has its uid.
const UID: &str = "/metadata/uid";

/// `body`, sent to the object with `uid` only. kube-apiserver takes the uid of an object as
/// immutable, and creates none for an apply that names one [k8s-validate-meta] [k8s-apply-uid].
///
/// [k8s-validate-meta]: https://github.com/kubernetes/kubernetes/blob/v1.34.0/staging/src/k8s.io/apimachinery/pkg/api/validation/objectmeta.go#L254
/// [k8s-apply-uid]: https://github.com/kubernetes/kubernetes/blob/v1.34.0/staging/src/k8s.io/apiserver/pkg/endpoints/handlers/patch.go#L601-L607
#[expect(
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
fn with_uid(body: &Value, uid: Option<&str>) -> Value {
    let mut body = body.clone();
    if let Some(uid) = uid {
        json_patch::merge(&mut body, &serde_json::json!({"metadata": {"uid": uid}}));
    }
    body
}

/// The uid of the object that `body` is sent to, when it names one.
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
pub(crate) fn uid_in(body: &WriteBody) -> Option<&str> {
    match body {
        WriteBody::JsonPatch(operations) | WriteBody::EphemeralContainers(operations) => operations
            .as_array()?
            .iter()
            .find(|op| {
                ["op", "path"].map(|key| op.get(key).and_then(Value::as_str))
                    == [Some("test"), Some(UID)]
            })?
            .get("value")?
            .as_str(),
        WriteBody::MergePatch(body)
        | WriteBody::Apply(body)
        | WriteBody::ApplyAs { object: body, .. } => body.pointer(UID)?.as_str(),
        WriteBody::Delete(preconditions) => preconditions.uid.as_deref(),
        WriteBody::Create(_) | WriteBody::CreateAs { .. } => None,
    }
}

/// Whether a later Zeabur version applies `object` again: it carries the digest of its file.
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
fn of_zeabur_version(object: &Value) -> bool {
    object
        .pointer("/metadata/annotations")
        .and_then(|annotations| annotations.get(zeabur_catalog::zeabur::SOURCE_DIGEST))
        .is_some()
}

/// What `write` sends.
///
/// A new object that a later version applies again is created with an apply, so that the manager
/// that applies it later owns its fields: `zeabur-catalog` for an object of a Zeabur Catalog
/// template, `zeabur` for one that Zeabur brings itself.
#[must_use]
pub fn body(write: &Write) -> WriteBody {
    match write {
        Write::Create { body } if of_template(body) => WriteBody::CreateAs {
            field_manager: FieldManager::Catalog.name(),
            object: body.clone(),
        },
        Write::Create { body } if of_zeabur_version(body) => WriteBody::CreateAs {
            field_manager: FieldManager::Zeabur.name(),
            object: body.clone(),
        },
        Write::Create { body } => WriteBody::Create(body.clone()),
        Write::Patch { uid, operations } => {
            let read = serde_json::json!({"op": "test", "path": UID, "value": uid});
            let operations = std::iter::once(read).chain(operations.iter().cloned());
            WriteBody::JsonPatch(operations.collect())
        }
        Write::MergePatch { uid, body } => WriteBody::MergePatch(with_uid(body, uid.as_deref())),
        Write::Apply {
            uid,
            body,
            field_manager: FieldManager::Zeabur,
            take,
        } if take.is_empty() => WriteBody::Apply(with_uid(body, uid.as_deref())),
        // Settings someone made since the plan are not overwritten.
        Write::Apply {
            uid: None,
            body,
            field_manager: FieldManager::Settings,
            ..
        } => WriteBody::CreateAs {
            field_manager: FieldManager::Settings.name(),
            object: body.clone(),
        },
        Write::Apply {
            uid,
            body,
            field_manager,
            take,
        } => WriteBody::ApplyAs {
            field_manager: field_manager.name(),
            object: with_uid(body, uid.as_deref()),
            force: *field_manager == FieldManager::Settings || !take.is_empty(),
        },
        Write::EphemeralContainers { operations } => {
            WriteBody::EphemeralContainers(Value::Array(operations.clone()))
        }
        Write::Delete {
            uid,
            resource_version,
        } => WriteBody::Delete(Preconditions {
            uid: uid.clone(),
            resource_version: resource_version.clone(),
            ..Preconditions::default()
        }),
    }
}

/// The request that sends `write` to `target`.
#[must_use]
pub fn request(target: &ObjectTarget, write: &Write) -> WriteRequest {
    WriteRequest {
        target: target.clone(),
        body: body(write),
        dry_run: false,
    }
}

/// Whether every `test` operation of a JSON Patch holds on `object`: the value at its path equals
/// the one it names [rfc6902-test].
///
/// [rfc6902-test]: https://www.rfc-editor.org/rfc/rfc6902#section-4.6
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
#[must_use]
pub fn tests_hold(operations: &Value, object: &Value) -> bool {
    operations.as_array().is_none_or(|operations| {
        operations
            .iter()
            .filter(|op| op.get("op").and_then(Value::as_str) == Some("test"))
            .all(|op| {
                let path = op.get("path").and_then(Value::as_str).unwrap_or("");
                object.pointer(path) == op.get("value")
            })
    })
}

/// Refuses the first of `writes` that this apply does not make: `reason` says why a write is
/// outside it, and a creation or apply whose body names another object is always outside.
///
/// # Errors
///
/// `400` naming the write and the reason.
pub fn in_scope(
    writes: &[ClusterWrite],
    reason: impl Fn(&ClusterWrite) -> Option<&'static str>,
) -> Result<(), Box<Problem>> {
    for (index, write) in writes.iter().enumerate() {
        if let Some(reason) = reason(write).or_else(|| names_another(write)) {
            let target = &write.target;
            return Err(Box::new(Problem::new(
                Kind::BadRequest,
                format!(
                    "Write {index} ({} {} {}) is not one this apply makes: {reason}.",
                    target.api_version, target.plural, target.name
                ),
            )));
        }
    }
    Ok(())
}

fn names_another(write: &ClusterWrite) -> Option<&'static str> {
    let target = &write.target;
    let meta = match body_meta(
        &write.write,
        &target.api_version,
        &target.kind,
        &target.name,
    )? {
        Ok(meta) => meta,
        Err(reason) => return Some(reason),
    };
    if meta.namespace.unwrap_or_default() != target.namespace {
        return Some("its body names another namespace");
    }
    None
}

/// The head of a create's or apply's body: what object it names.
#[derive(Deserialize)]
struct Head {
    #[serde(flatten)]
    types: TypeMeta,
    #[serde(default)]
    metadata: ObjectMeta,
}

/// The metadata of a create's or apply's body, when it names the object `name` of `kind` in
/// `api_version`; none for another write.
///
/// # Errors
///
/// When the body names another object, or its head does not read.
#[must_use]
pub fn body_meta(
    write: &Write,
    api_version: &str,
    kind: &str,
    name: &str,
) -> Option<Result<ObjectMeta, &'static str>> {
    let (Write::Create { body } | Write::Apply { body, .. }) = write else {
        return None;
    };
    let Ok(head) = Head::deserialize(body) else {
        return Some(Err("its body does not read as an object"));
    };
    if head.types.api_version != api_version
        || head.types.kind != kind
        || head.metadata.name.as_deref() != Some(name)
    {
        return Some(Err("its body names another object"));
    }
    Some(Ok(head.metadata))
}

/// The prefix of sealed values, also their associated data.
const SEALED_PREFIX: &str = "s1.";

/// What sealed values are bound to, sealed with them.
#[derive(Serialize, Deserialize)]
struct Sealed {
    target: (String, String, String, String),
    person: String,
    groups: Vec<String>,
    expires_at: i64,
    values: BTreeMap<String, String>,
}

fn bound(target: &WriteTarget) -> (String, String, String, String) {
    (
        target.api_version.clone(),
        target.kind.clone(),
        target.namespace.clone(),
        target.name.clone(),
    )
}

/// What a plan seals the values the person never saw with: the plan key, the person and an
/// expiry [`token::LIFETIME_SECONDS`] after the plan.
#[derive(Debug)]
pub struct Sealer {
    key: Arc<PlanKey>,
    person: Identity,
    expires_at: Timestamp,
}

impl Sealer {
    /// The sealer of a plan the person of `cluster` makes at `now`.
    ///
    /// # Errors
    ///
    /// What `whoami` answers when it fails; `500` when the expiry is out of range.
    pub async fn new(
        key: Arc<PlanKey>,
        now: Timestamp,
        cluster: &dyn Cluster,
    ) -> Result<Self, Box<Problem>> {
        let person = cluster
            .whoami()
            .await
            .map_err(|e| Box::new(e.into_problem("your identity")))?;
        Ok(Self {
            key,
            person,
            expires_at: token::expiry(now)?,
        })
    }

    /// The person it seals for.
    #[must_use]
    pub const fn person(&self) -> &Identity {
        &self.person
    }

    /// When the values it sealed stop opening.
    #[must_use]
    pub const fn expires_at(&self) -> Timestamp {
        self.expires_at
    }

    /// Puts `values` in the `stringData` of `write` as one sealed fill, bound to its object, the
    /// keys, the person and the expiry; the plan shows [`zeabur_plan::FILLED_AT_APPLY`] there.
    ///
    /// # Errors
    ///
    /// `500` when `write` has no `stringData` or the random number generator fails.
    pub fn seal(
        &self,
        write: &mut ClusterWrite,
        values: BTreeMap<String, String>,
    ) -> Result<(), Box<Problem>> {
        let keys: Vec<String> = values.keys().cloned().collect();
        let sealed = Sealed {
            target: bound(&write.target),
            person: self.person.username.clone(),
            groups: self.person.groups.clone(),
            expires_at: self.expires_at.as_second(),
            values,
        };
        let sealed = token::sign_as(&self.key, SEALED_PREFIX, &sealed).map_err(|_random| {
            Box::new(Problem::new(
                Kind::Internal,
                "The system random number generator failed, so Zeabur could not seal the plan.",
            ))
        })?;
        let placeholders = keys
            .iter()
            .map(|key| (key.clone(), zeabur_plan::FILLED_AT_APPLY.to_owned()));
        write.write.set_string_data(placeholders).ok_or_else(|| {
            Box::new(Problem::new(
                Kind::Internal,
                format!(
                    "Zeabur sealed values for {}, which writes no stringData.",
                    write.target.shown()
                ),
            ))
        })?;
        write.fill = Some(Fill::Sealed { keys, sealed });
        Ok(())
    }
}

/// Opens each sealed fill of `writes` into the `stringData` of its write, for `person` at `now`.
///
/// # Errors
///
/// `400` for a fill other than [`Fill::Sealed`], a value that does not open, one sealed for
/// another object, key or person, one past its expiry, or a write without `stringData`.
pub fn open_sealed(
    plan_key: &PlanKey,
    person: &Identity,
    now: Timestamp,
    writes: &mut [ClusterWrite],
) -> Result<(), Box<Problem>> {
    for write in writes {
        let Some(Fill::Sealed { keys, sealed }) = &write.fill else {
            continue;
        };
        let opened: Sealed = token::open_as(plan_key, SEALED_PREFIX, sealed).map_err(|e| {
            refuse_fill(
                &write.target,
                match e {
                    TokenError::Malformed => "the sealed values are malformed",
                    TokenError::Altered | TokenError::Expired => {
                        "the sealed values were altered or are not from this server"
                    }
                },
            )
        })?;
        let reason = if opened.target != bound(&write.target) {
            Some("the values were sealed for another object")
        } else if !opened.values.keys().eq(keys.iter()) {
            Some("the values were sealed for other keys")
        } else if (opened.person.as_str(), opened.groups.as_slice())
            != (person.username.as_str(), person.groups.as_slice())
        {
            Some("the values were sealed for someone else, or for other group memberships")
        } else if now.as_second() >= opened.expires_at {
            Some("the sealed values expired; make the plan again")
        } else {
            None
        };
        if let Some(reason) = reason {
            return Err(refuse_fill(&write.target, reason));
        }
        write
            .write
            .set_string_data(opened.values)
            .ok_or_else(|| refuse_fill(&write.target, "its write has no stringData"))?;
    }
    Ok(())
}

/// The `400` for a write of `target` whose fill the apply does not make, and `reason`.
#[must_use]
pub fn refuse_fill(target: &WriteTarget, reason: &str) -> Box<Problem> {
    Box::new(Problem::new(
        Kind::BadRequest,
        format!("The fill of {} is refused: {reason}.", target.shown()),
    ))
}

/// Sends `writes` in order and returns what kube-apiserver confirmed.
///
/// # Errors
///
/// What [`run_to_end()`] stops at.
pub async fn carry_out(
    cluster: &Arc<dyn Cluster>,
    writes: &[ClusterWrite],
) -> Result<Vec<AppliedObject>, Box<Problem>> {
    run_to_end(cluster, steps(writes)).await
}

/// The steps of a cluster plan, for use inside an apply that has more work to finish.
#[must_use]
pub fn steps(writes: &[ClusterWrite]) -> Vec<Step> {
    writes
        .iter()
        .map(|w| Step {
            request: request(&w.target.object(), &w.write),
            shown: w.target.shown(),
            change: None,
            owned: matches!(w.fill, Some(Fill::OwnerUid)),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use zeabur_kube::k8s_openapi::api::core::v1::Secret;

    use super::*;

    const HOUR: i64 = 60 * 60;

    fn person(name: &str) -> Identity {
        Identity {
            username: name.to_owned(),
            groups: vec!["admins".to_owned()],
            ..Identity::default()
        }
    }

    fn secret(name: &str) -> ClusterWrite {
        let target = WriteTarget::of(&ResourceRef::of::<Secret>(), "builder-system", name);
        let body = json!({"apiVersion": "v1", "kind": "Secret",
            "metadata": {"name": name, "namespace": "builder-system"}, "stringData": {}});
        ClusterWrite::create(target, body.clone(), &body)
    }

    /// A key, and a write of `github-app` with two values sealed for `ada` until an hour on.
    fn sealed() -> (Arc<PlanKey>, ClusterWrite) {
        let key = Arc::new(PlanKey::random().unwrap());
        let sealer = Sealer {
            key: Arc::clone(&key),
            person: person("ada"),
            expires_at: Timestamp::from_second(HOUR).unwrap(),
        };
        let mut write = secret("github-app");
        let values = BTreeMap::from([
            ("private-key".to_owned(), "PEM".to_owned()),
            ("webhook-secret".to_owned(), "hook".to_owned()),
        ]);
        sealer.seal(&mut write, values).unwrap();
        (key, write)
    }

    fn opened(key: &PlanKey, who: &str, at: i64, write: ClusterWrite) -> Result<Value, String> {
        let mut writes = [write];
        let now = Timestamp::from_second(at).map_err(|e| e.to_string())?;
        open_sealed(key, &person(who), now, &mut writes).map_err(|e| e.detail.clone())?;
        let [write] = writes;
        let Write::Create { body } = write.write else {
            unreachable!()
        };
        Ok(body["stringData"].clone())
    }

    #[test]
    fn a_sealed_value_opens_for_its_secret_key_and_person_in_time() {
        let (key, write) = sealed();
        assert_eq!(
            write.after_yaml.as_deref().map(|y| y.contains("PEM")),
            Some(false)
        );
        assert_eq!(
            opened(&key, "ada", 0, write),
            Ok(json!({"private-key": "PEM", "webhook-secret": "hook"}))
        );
    }

    #[test]
    fn a_sealed_value_moved_to_another_secret_is_refused() {
        let (key, sealed) = sealed();
        let mut write = secret("mine");
        write
            .write
            .set_string_data([("private-key".to_owned(), String::new())])
            .unwrap();
        write.fill = sealed.fill;
        let refused = opened(&key, "ada", 0, write).unwrap_err();
        assert!(refused.contains("another object"), "{refused}");
    }

    #[test]
    fn sealed_values_claimed_for_other_keys_are_refused() {
        let (key, mut write) = sealed();
        let Some(Fill::Sealed { keys, .. }) = &mut write.fill else {
            unreachable!()
        };
        keys.pop();
        let refused = opened(&key, "ada", 0, write).unwrap_err();
        assert!(refused.contains("other keys"), "{refused}");
    }

    #[test]
    fn a_sealed_value_is_refused_to_someone_else() {
        let (key, write) = sealed();
        let refused = opened(&key, "eve", 0, write).unwrap_err();
        assert!(refused.contains("someone else"), "{refused}");
    }

    #[test]
    fn a_sealed_value_is_refused_once_it_expires() {
        let (key, write) = sealed();
        let refused = opened(&key, "ada", HOUR, write).unwrap_err();
        assert!(refused.contains("expired"), "{refused}");
    }

    #[test]
    fn a_value_sealed_by_another_key_is_refused() {
        let (_, write) = sealed();
        let other = PlanKey::random().unwrap();
        let refused = opened(&other, "ada", 0, write).unwrap_err();
        assert!(refused.contains("altered"), "{refused}");
    }
}
