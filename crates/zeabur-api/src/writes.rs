//! The writes a cluster plan shows and its apply sends back, and how an apply sends them.
//!
//! A plan returns each write as it will be sent; the apply takes them back and sends them as the
//! person, after checking each is one that family writes. A JSON Patch carries a `test` of the
//! `resourceVersion` or `generation` the plan read, so an object changed since the plan is
//! refused by kube-apiserver. A value the person never saw, such as a GitHub App's private key,
//! travels sealed ([`Fill::Sealed`]) and bound to its object, its key, the person and an expiry.

use std::collections::BTreeMap;
use std::sync::Arc;

use kube::api::TypeMeta;
use serde::{Deserialize, Serialize};
#[expect(
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
use serde_json::Value;
use utoipa::ToSchema;
use zeabur_core::problem::{Denied, Kind, Problem};
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_kube::k8s_openapi::jiff::Timestamp;
use zeabur_kube::{
    Cluster, ClusterError, Identity, ObjectTarget, Preconditions, ResourceRef, WriteBody,
    WriteRequest, Written,
};
use zeabur_model::id::ObjectKey;
use zeabur_plan::{FieldManager, Fill, Write};

use crate::cluster::s3_destinations;
use crate::error::{ApiError, read_problem};
use crate::handlers::AppState;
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

    pub(crate) fn object(&self) -> ObjectTarget {
        ObjectTarget {
            api_version: self.api_version.clone(),
            kind: self.kind.clone(),
            plural: self.plural.clone(),
            namespace: self.namespace.clone(),
            name: self.name.clone(),
        }
    }

    fn shown(&self) -> String {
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
                foreground: false,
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
pub(crate) fn of_template(object: &Value) -> bool {
    object
        .pointer("/metadata/labels")
        .and_then(|labels| labels.get(zeabur_catalog::templates::TEMPLATE_LABEL))
        .is_some()
}

/// What `write` sends. A new object of a Zeabur Catalog template, which carries the template's
/// label, is created as the field manager `zeabur-catalog`.
#[must_use]
pub(crate) fn body(write: &Write) -> WriteBody {
    match write {
        Write::Create { body } if of_template(body) => WriteBody::CreateAs {
            field_manager: FieldManager::Catalog.name(),
            object: body.clone(),
        },
        Write::Create { body } => WriteBody::Create(body.clone()),
        Write::Patch { operations } => WriteBody::JsonPatch(Value::Array(operations.clone())),
        Write::MergePatch { body } => WriteBody::MergePatch(body.clone()),
        Write::Apply {
            body,
            field_manager: FieldManager::Zeabur,
            take,
        } if take.is_empty() => WriteBody::Apply(body.clone()),
        Write::Apply {
            body,
            field_manager,
            take,
        } => WriteBody::ApplyAs {
            field_manager: field_manager.name(),
            object: body.clone(),
            force: !take.is_empty(),
        },
        Write::EphemeralContainers { operations } => {
            WriteBody::EphemeralContainers(Value::Array(operations.clone()))
        }
        Write::Delete {
            uid,
            resource_version,
            foreground,
        } => WriteBody::Delete(Preconditions {
            uid: uid.clone(),
            resource_version: resource_version.clone(),
            grace_period_seconds: None,
            foreground: *foreground,
        }),
    }
}

/// The request that sends `write` to `target`.
#[must_use]
pub(crate) fn request(target: &ObjectTarget, write: &Write) -> WriteRequest {
    WriteRequest {
        target: target.clone(),
        body: body(write),
        dry_run: false,
    }
}

/// A write kube-apiserver refused, or whose answer was lost.
#[derive(Debug)]
pub(crate) struct Refused {
    /// Which write, by its place in the list sent.
    pub(crate) index: usize,
    /// Whether the refusal came from a dry run. Earlier steps may already have succeeded.
    pub(crate) dry_run: bool,
    /// What kube-apiserver answered.
    pub(crate) error: ClusterError,
    /// What was written before it.
    pub(crate) written: Vec<Written>,
}

/// Dry-runs every write of `requests`, then writes them in order, so a refusal in the dry run
/// stops the apply before it changes anything.
///
/// kube-apiserver makes the `default` ServiceAccount of a new namespace on its own, and may be
/// first; a creation of it that meets one is sent again as the patch that switches its token off.
///
/// # Errors
///
/// The first write refused or lost, with what was written before it.
pub(crate) async fn send(
    cluster: &dyn Cluster,
    requests: &[WriteRequest],
) -> Result<Vec<Written>, Refused> {
    // An object deleted and made again, such as a binding whose role changes, cannot be tried
    // before the deletion is real, so only each object's first write is tried.
    let mut tried = std::collections::BTreeSet::new();
    for (index, request) in requests.iter().enumerate() {
        let target = &request.target;
        let key = ObjectKey::new(
            &target.api_version,
            &target.plural,
            &target.namespace,
            &target.name,
        );
        if !tried.insert(key) {
            continue;
        }
        let dry = WriteRequest {
            dry_run: true,
            ..request.clone()
        };
        if let Err(error) = write_once(cluster, &dry).await {
            return Err(Refused {
                index,
                dry_run: true,
                error,
                written: Vec::new(),
            });
        }
    }
    let mut written = Vec::new();
    for (index, request) in requests.iter().enumerate() {
        match write_once(cluster, request).await {
            Ok(answer) => written.push(answer),
            Err(error) => {
                return Err(Refused {
                    index,
                    dry_run: false,
                    error,
                    written,
                });
            }
        }
    }
    Ok(written)
}

async fn write_once(
    cluster: &dyn Cluster,
    request: &WriteRequest,
) -> Result<Written, ClusterError> {
    let result = cluster.write(request).await;
    let taken = matches!(&result, Err(e) if e.code() == Some(409));
    if taken
        && request.target.kind == "ServiceAccount"
        && request.target.name == zeabur_plan::DEFAULT_ACCOUNT
        && matches!(request.body, WriteBody::Create(_))
    {
        return cluster
            .write(&WriteRequest {
                body: WriteBody::JsonPatch(serde_json::json!([
                    {"op": "add", "path": "/automountServiceAccountToken", "value": false}
                ])),
                ..request.clone()
            })
            .await;
    }
    result
}

/// The verb kube-apiserver checks for `body`.
const fn verb(body: &WriteBody) -> &'static str {
    match body {
        WriteBody::Create(_) | WriteBody::CreateAs { .. } => "create",
        WriteBody::Delete(_) => "delete",
        WriteBody::JsonPatch(_)
        | WriteBody::MergePatch(_)
        | WriteBody::Apply(_)
        | WriteBody::ApplyAs { .. }
        | WriteBody::EphemeralContainers(_) => "patch",
    }
}

/// The problem for `refused`, a refusal of one of `requests`: the object changed since the plan,
/// the access the person lacks, and what was written before it.
///
/// A failed JSON Patch `test` is answered `422 Invalid` like any invalid object, and its message is
/// not an interface; so on a `422` to a patch the object is read again, and a `test` that no
/// longer holds is `409 changed`.
pub(crate) async fn problem(
    cluster: &dyn Cluster,
    requests: &[WriteRequest],
    refused: Refused,
) -> ApiError {
    let Some(request) = requests.get(refused.index) else {
        return ApiError::from(refused.error.into_problem("a write"));
    };
    let target = &request.target;
    let shown = if target.namespace.is_empty() {
        format!("{} {}", target.kind, target.name)
    } else {
        format!("{} {} in {}", target.kind, target.name, target.namespace)
    };
    if let (ClusterError::Status(status), WriteBody::JsonPatch(operations)) =
        (&refused.error, &request.body)
        && status.code == 422
        && moved(cluster, target, operations).await
    {
        let mut problem = Problem::new(
            Kind::Changed,
            format!("{shown} changed after the plan was made."),
        );
        problem.summary = problem.summary.with("name", &shown);
        return ApiError::from(already_written(problem, requests, &refused.written));
    }
    let lost = refused.error.is_lost() && !refused.dry_run;
    let verb = verb(&request.body);
    let group = target
        .api_version
        .rsplit_once('/')
        .map_or("", |(group, _)| group);
    let mut problem = *read_problem(
        refused.error,
        &shown,
        Denied::new(
            verb,
            group,
            &target.plural,
            (!target.namespace.is_empty()).then_some(target.namespace.as_str()),
            (verb != "create").then_some(target.name.as_str()),
        ),
    )
    .0;
    if lost {
        problem.detail = format!(
            "The answer to the write of {shown} was lost, so it may or may not be written. {}",
            problem.detail
        );
    }
    ApiError::from(already_written(problem, requests, &refused.written))
}

fn already_written(
    mut problem: Problem,
    requests: &[WriteRequest],
    written: &[Written],
) -> Problem {
    if !written.is_empty() {
        let done: Vec<String> = requests
            .iter()
            .take(written.len())
            .map(|r| format!("{} {}", r.target.kind, r.target.name))
            .collect();
        problem.detail = format!("{} Already written: {}.", problem.detail, done.join(", "));
    }
    problem
}

/// Whether `target` no longer holds a `test` of `operations`, read again as the person.
#[expect(
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
async fn moved(cluster: &dyn Cluster, target: &ObjectTarget, operations: &Value) -> bool {
    let (group, version) = target
        .api_version
        .rsplit_once('/')
        .unwrap_or(("", target.api_version.as_str()));
    let resource = ResourceRef::new(group, version, &target.plural, &target.kind);
    let namespace = (!target.namespace.is_empty()).then_some(target.namespace.as_str());
    match cluster.get_object(&resource, namespace, &target.name).await {
        Ok(Some(current)) => {
            serde_json::to_value(&current).is_ok_and(|current| !tests_hold(operations, &current))
        }
        Ok(None) => true,
        Err(_) => false,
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
pub(crate) fn tests_hold(operations: &Value, object: &Value) -> bool {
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
pub(crate) fn in_scope(
    writes: &[ClusterWrite],
    reason: impl Fn(&ClusterWrite) -> Option<&'static str>,
) -> Result<(), ApiError> {
    for (index, write) in writes.iter().enumerate() {
        if let Some(reason) = reason(write).or_else(|| names_another(write)) {
            let target = &write.target;
            return Err(ApiError::from(Problem::new(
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
pub(crate) fn body_meta(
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
pub(crate) struct Sealer {
    key: Arc<PlanKey>,
    person: Identity,
    expires_at: Timestamp,
}

impl Sealer {
    /// The sealer of a plan the person of `cluster` makes now.
    ///
    /// # Errors
    ///
    /// `500` without a plan key; what `whoami` answers when it fails.
    pub(crate) async fn new(state: &AppState, cluster: &dyn Cluster) -> Result<Self, ApiError> {
        let key = plan_key(state)?;
        let person = cluster
            .whoami()
            .await
            .map_err(|e| ApiError::from(e.into_problem("your identity")))?;
        Ok(Self {
            key,
            person,
            expires_at: token::expiry((state.clock)())?,
        })
    }

    /// The person it seals for.
    pub(crate) const fn person(&self) -> &Identity {
        &self.person
    }

    /// When the values it sealed stop opening.
    pub(crate) const fn expires_at(&self) -> Timestamp {
        self.expires_at
    }

    /// Puts `values` in the `stringData` of `write` as one sealed fill, bound to its object, the
    /// keys, the person and the expiry; the plan shows [`zeabur_plan::FILLED_AT_APPLY`] there.
    ///
    /// # Errors
    ///
    /// `500` when `write` has no `stringData` or the random number generator fails.
    pub(crate) fn seal(
        &self,
        write: &mut ClusterWrite,
        values: BTreeMap<String, String>,
    ) -> Result<(), ApiError> {
        let keys: Vec<String> = values.keys().cloned().collect();
        let sealed = Sealed {
            target: bound(&write.target),
            person: self.person.username.clone(),
            groups: self.person.groups.clone(),
            expires_at: self.expires_at.as_second(),
            values,
        };
        let sealed = token::sign_as(&self.key, SEALED_PREFIX, &sealed).map_err(|_random| {
            ApiError::from(Problem::new(
                Kind::Internal,
                "The system random number generator failed, so Zeabur could not seal the plan.",
            ))
        })?;
        let placeholders = keys
            .iter()
            .map(|key| (key.clone(), zeabur_plan::FILLED_AT_APPLY.to_owned()));
        write.write.set_string_data(placeholders).ok_or_else(|| {
            ApiError::from(Problem::new(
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

/// The key plans seal with.
///
/// # Errors
///
/// `500` when the server could not make one when it started.
pub(crate) fn plan_key(state: &AppState) -> Result<Arc<PlanKey>, ApiError> {
    state.plan_key.clone().ok_or_else(|| {
        ApiError::from(Problem::new(
            Kind::Internal,
            "Zeabur could not make a token key when it started, so it cannot plan changes.",
        ))
    })
}

/// Opens each sealed fill of `writes` into the `stringData` of its write, for `person` at `now`.
///
/// # Errors
///
/// `400` for a fill other than [`Fill::Sealed`], a value that does not open, one sealed for
/// another object, key or person, one past its expiry, or a write without `stringData`.
pub(crate) fn open_sealed(
    plan_key: &PlanKey,
    person: &Identity,
    now: Timestamp,
    writes: &mut [ClusterWrite],
) -> Result<(), ApiError> {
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

/// Writes into the `stringData` of each write the keys of the S3 destination its fill names, read
/// now as the person, so a write never carries keys older than the destination's.
///
/// # Errors
///
/// What [`s3_destinations::keys`] refuses; `400` for a deploy key, which a cluster plan never
/// fills, or a write without `stringData`.
async fn fill_copies(cluster: &dyn Cluster, writes: &mut [ClusterWrite]) -> Result<(), ApiError> {
    for write in writes {
        let values = match &write.fill {
            None | Some(Fill::Sealed { .. }) => continue,
            Some(Fill::DeployKey) => {
                return Err(refuse_fill(
                    &write.target,
                    "a cluster plan never makes a deploy key",
                ));
            }
            Some(Fill::Random { .. }) => {
                return Err(refuse_fill(
                    &write.target,
                    "a cluster plan never makes a random value",
                ));
            }
            Some(Fill::S3Keys(copy)) => {
                let (access, secret) = s3_destinations::keys(cluster, &copy.destination).await?;
                vec![
                    (copy.access_key_id.clone(), access),
                    (copy.secret_access_key.clone(), secret),
                ]
            }
            Some(Fill::S3CredentialsFile { destination, key }) => {
                let (access, secret) = s3_destinations::keys(cluster, destination).await?;
                vec![(
                    key.clone(),
                    zeabur_modules::velero::cluster::credentials_file(&access, &secret),
                )]
            }
        };
        write
            .write
            .set_string_data(values)
            .ok_or_else(|| refuse_fill(&write.target, "its write has no stringData"))?;
    }
    Ok(())
}

fn refuse_fill(target: &WriteTarget, reason: &str) -> ApiError {
    ApiError::from(Problem::new(
        Kind::BadRequest,
        format!("The fill of {} is refused: {reason}.", target.shown()),
    ))
}

/// Opens the sealed fills of `writes` for the person of `cluster`, then sends them as the person
/// and returns them as `Kind/name`.
///
/// # Errors
///
/// What [`open_sealed`] refuses; the first write refused, as [`problem`] says it.
pub(crate) async fn apply(
    state: &AppState,
    cluster: &dyn Cluster,
    mut writes: Vec<ClusterWrite>,
) -> Result<Vec<String>, ApiError> {
    if writes
        .iter()
        .any(|w| matches!(w.fill, Some(Fill::Sealed { .. })))
    {
        let person = cluster
            .whoami()
            .await
            .map_err(|e| ApiError::from(e.into_problem("your identity")))?;
        open_sealed(&*plan_key(state)?, &person, (state.clock)(), &mut writes)?;
    }
    fill_copies(cluster, &mut writes).await?;
    // kube-apiserver refuses a dry run in a namespace that does not exist yet, so a Namespace
    // created is sent first, on its own.
    let (namespaces, rest): (Vec<&ClusterWrite>, Vec<&ClusterWrite>) = writes
        .iter()
        .partition(|w| w.target.is("", "namespaces") && matches!(w.write, Write::Create { .. }));
    let split = namespaces.len();
    let requests: Vec<_> = namespaces
        .into_iter()
        .chain(rest)
        .map(|w| request(&w.target.object(), &w.write))
        .collect();
    let (first, second) = requests.split_at(split);
    let mut written = match send(cluster, first).await {
        Ok(written) => written,
        Err(refused) => return Err(problem(cluster, first, refused).await),
    };
    if let Err(mut refused) = send(cluster, second).await {
        // Report the refusal against the full list in send order, even on a second-step dry run.
        refused.index += split;
        written.append(&mut refused.written);
        refused.written = written;
        return Err(problem(cluster, &requests, refused).await);
    }
    Ok(writes
        .iter()
        .map(|w| format!("{}/{}", w.target.kind, w.target.name))
        .collect())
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

    #[tokio::test]
    async fn a_replacement_only_preflights_the_delete_but_other_namespaces_are_independent() {
        let cluster = zeabur_kube::memory::MemoryCluster::new(Default::default());
        let create = |namespace: &str| WriteRequest {
            target: ResourceRef::of::<Secret>().target(namespace, "shared"),
            body: WriteBody::Create(json!({"apiVersion":"v1", "kind":"Secret",
                "metadata":{"namespace":namespace, "name":"shared"}})),
            dry_run: false,
        };
        let existing = cluster.write(&create("first")).await.unwrap();
        let delete = WriteRequest {
            target: ResourceRef::of::<Secret>().target("first", "shared"),
            body: WriteBody::Delete(Preconditions {
                uid: existing.uid.clone(),
                ..Preconditions::default()
            }),
            dry_run: false,
        };
        let written = send(&cluster, &[delete, create("first"), create("second")])
            .await
            .unwrap();
        assert_eq!(cluster.inspect(|s| s.dry_runs), Some(2));
        assert_eq!(written.len(), 3);
        assert_ne!(written[1].uid, existing.uid);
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
        open_sealed(key, &person(who), now, &mut writes).map_err(|e| e.0.detail.clone())?;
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
