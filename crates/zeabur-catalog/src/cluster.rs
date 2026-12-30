//! The catalog engine's cluster calls over Zeabur's [`zeabur_kube::Cluster`], as the person.
//!
//! The engine plans and applies components ([`zeabur_catalog_engine::plan`],
//! [`zeabur_catalog_engine::apply`]); every read and write it makes goes through the person's
//! client, so kube-apiserver authorises each with the person's rights. Zeabur forces the apply of
//! the person's layer: a value the person saves replaces one `kubectl` set at the same key.

#![expect(
    clippy::disallowed_types,
    reason = "the engine's calls carry objects of any kind"
)]

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::Duration;

use kube::core::params::{DeleteParams, PropagationPolicy};
use kube::core::response::{Status as KubeStatus, StatusCause, StatusDetails, StatusSummary};
use kube::core::{ApiResource, DynamicObject};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest as _, Sha256};
use tokio::time::Instant;
use utoipa::ToSchema;
use zeabur_catalog_engine::cluster::{Cluster, ClusterError, Written};
use zeabur_catalog_engine::objects::{
    FIELD_MANAGER, INPUTS, SETTINGS_FIELD_MANAGER, ServedResource,
};
use zeabur_catalog_engine::plan::{Op, Write};
use zeabur_kube::k8s_openapi::api::core::v1::Secret;
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_kube::{
    ClusterExt as _, ObjectTarget, Preconditions, ResourceRef, WriteBody, WriteRequest,
};
use zeabur_model::kernel::denied::Denied;
use zeabur_model::status::Status;

/// The object holding a release's settings, as read by the engine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SettingsVersion {
    /// Identifies this object even if another takes its name.
    pub uid: String,
    /// The precondition for the write.
    pub resource_version: String,
    /// Only the settings, independent of status and other metadata.
    pub digest: String,
}

impl SettingsVersion {
    /// The chart values or the inputs of an inline release.
    #[must_use]
    #[expect(
        clippy::disallowed_methods,
        reason = "the raw Helm values before decoding"
    )]
    pub fn read(object: &DynamicObject) -> Self {
        let values = if object
            .types
            .as_ref()
            .is_some_and(|t| t.kind == "HelmChartConfig")
        {
            object.data.pointer("/spec/values").cloned()
        } else {
            object
                .metadata
                .annotations
                .as_ref()
                .and_then(|a| a.get(INPUTS))
                .and_then(|s| serde_json::from_str(s).ok())
        };
        Self {
            uid: object.metadata.uid.clone().unwrap_or_default(),
            resource_version: object.metadata.resource_version.clone().unwrap_or_default(),
            digest: settings_digest(
                values.unwrap_or_else(|| Value::Object(serde_json::Map::new())),
            ),
        }
    }
}

/// Map order does not change a setting.
#[must_use]
pub fn settings_digest(mut values: Value) -> String {
    values.sort_all_objects();
    hex::encode(Sha256::digest(values.to_string()))
}

/// The first read of each object in one plan, including a missing object.
pub type Reads = Mutex<BTreeMap<ObjectTarget, Option<SettingsVersion>>>;

/// The person's cluster, as the engine reads and writes it.
#[derive(Clone, Copy)]
pub struct PersonCluster<'a> {
    cluster: &'a dyn zeabur_kube::Cluster,
    reads: Option<&'a Reads>,
    denied: Option<&'a Mutex<Option<Denied>>>,
    webhooks_by: Option<Instant>,
}

impl<'a> PersonCluster<'a> {
    /// Use the caller's cluster for catalog operations.
    #[must_use]
    pub const fn new(cluster: &'a dyn zeabur_kube::Cluster) -> Self {
        Self {
            cluster,
            reads: None,
            denied: None,
            webhooks_by: None,
        }
    }

    /// Try an apply again until `deadline` while kube-apiserver cannot call a webhook for it.
    #[must_use]
    pub const fn waiting_for_webhooks(mut self, deadline: Instant) -> Self {
        self.webhooks_by = Some(deadline);
        self
    }

    /// Keep the request attributes which the engine error does not carry.
    #[must_use]
    pub const fn track_denials(mut self, denied: &'a Mutex<Option<Denied>>) -> Self {
        self.denied = Some(denied);
        self
    }

    fn read_error(&self, error: zeabur_kube::ClusterError, read: Denied) -> ClusterError {
        let error = from_zeabur(error);
        if error.is_refused()
            && let Some(slot) = self.denied
        {
            *slot
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(read);
        }
        error
    }

    /// Capture the version with the values, before the engine reads again for progress.
    #[must_use]
    pub const fn recording(mut self, reads: &'a Reads) -> Self {
        self.reads = Some(reads);
        self
    }
}

impl std::fmt::Debug for PersonCluster<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PersonCluster").finish_non_exhaustive()
    }
}

impl PersonCluster<'_> {
    async fn send(
        &self,
        resource: &ApiResource,
        namespace: Option<&str>,
        name: &str,
        body: WriteBody,
        dry_run: bool,
    ) -> Result<Written, ClusterError> {
        let request = WriteRequest {
            target: target(resource, namespace, name),
            body,
            dry_run,
        };
        let written = if matches!(
            request.body,
            WriteBody::Apply(_) | WriteBody::ApplyAs { .. } | WriteBody::CreateAs { .. }
        ) {
            apply_when_serving(self.webhooks_by, || self.cluster.write(&request)).await
        } else {
            self.cluster.write(&request).await
        }
        .map_err(from_zeabur)?;
        Ok(Written {
            uid: written.uid,
            resource_version: written.resource_version,
            generation: written.generation,
            warnings: written.warnings,
        })
    }

    async fn apply_as(
        &self,
        resource: &ApiResource,
        object: &DynamicObject,
        field_manager: &'static str,
        force: bool,
        dry_run: bool,
    ) -> Result<Written, ClusterError> {
        let name = object.metadata.name.as_deref().ok_or_else(|| {
            ClusterError::Decode(format!("{} has no metadata.name", resource.kind))
        })?;
        let namespace = object.metadata.namespace.as_deref();
        let body = apply_body(object, field_manager, force)?;
        self.send(resource, namespace, name, body, dry_run).await
    }
}

impl Cluster for PersonCluster<'_> {
    async fn version(&self) -> Result<String, ClusterError> {
        self.cluster.version().await.map_err(from_zeabur)
    }

    async fn served_resources(&self) -> Result<Vec<ServedResource>, ClusterError> {
        let served = self.cluster.served_resources().await.map_err(from_zeabur)?;
        Ok(served
            .into_iter()
            .map(|r| ServedResource {
                group: r.group,
                version: r.version,
                resource: r.resource,
                kind: r.kind,
                namespaced: r.namespaced,
                verbs: r.verbs,
            })
            .collect())
    }

    async fn get(
        &self,
        resource: &ApiResource,
        namespace: Option<&str>,
        name: &str,
    ) -> Result<Option<DynamicObject>, ClusterError> {
        let found = self
            .cluster
            .find_object(&resource_ref(resource), namespace, name)
            .await
            .map_err(|e| self.read_error(e, resource_ref(resource).got(namespace, name)))?;
        if let Some(reads) = self.reads {
            reads
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .entry(target(resource, namespace, name))
                .or_insert_with(|| found.as_ref().map(SettingsVersion::read));
        }
        Ok(found)
    }

    async fn list(
        &self,
        resource: &ApiResource,
        namespace: Option<&str>,
        label_selector: Option<&str>,
    ) -> Result<Vec<DynamicObject>, ClusterError> {
        let selector = Selector::parse(label_selector)?;
        let objects = self
            .cluster
            .list_objects(&resource_ref(resource), namespace)
            .await
            .map_err(|e| self.read_error(e, resource_ref(resource).listed_in(namespace)))?
            .unwrap_or_default();
        Ok(objects
            .into_iter()
            .filter(|o| selector.selects(&o.metadata))
            .collect())
    }

    async fn list_metadata(
        &self,
        resource: &ApiResource,
        namespace: Option<&str>,
        label_selector: Option<&str>,
    ) -> Result<Vec<ObjectMeta>, ClusterError> {
        let selector = Selector::parse(label_selector)?;
        let listed = self
            .cluster
            .list_metadata(&resource_ref(resource), namespace)
            .await
            .map_err(|e| self.read_error(e, resource_ref(resource).listed_in(namespace)))?
            .unwrap_or_default();
        Ok(listed.into_iter().filter(|m| selector.selects(m)).collect())
    }

    async fn secret_data(
        &self,
        namespace: &str,
        name: &str,
    ) -> Result<Option<BTreeMap<String, Vec<u8>>>, ClusterError> {
        let resource = ResourceRef::of::<Secret>();
        let refused = |e| self.read_error(e, resource.got(Some(namespace), name));
        let found = self
            .cluster
            .find_object(&resource, Some(namespace), name)
            .await
            .map_err(refused)?;
        if found.is_none() {
            return Ok(None);
        }
        match self.cluster.reveal_secret(namespace, name).await {
            Ok(values) => Ok(Some(values)),
            Err(zeabur_kube::ClusterError::Status(s)) if s.code == 404 => Ok(None),
            Err(e) => Err(refused(e)),
        }
    }

    async fn apply(
        &self,
        resource: &ApiResource,
        object: &DynamicObject,
        force: bool,
        dry_run: bool,
    ) -> Result<Written, ClusterError> {
        self.apply_as(resource, object, FIELD_MANAGER, force, dry_run)
            .await
    }

    async fn apply_settings(
        &self,
        resource: &ApiResource,
        object: &DynamicObject,
        dry_run: bool,
    ) -> Result<Written, ClusterError> {
        self.apply_as(resource, object, SETTINGS_FIELD_MANAGER, true, dry_run)
            .await
    }

    async fn delete(
        &self,
        resource: &ApiResource,
        namespace: Option<&str>,
        name: &str,
        params: &DeleteParams,
    ) -> Result<Written, ClusterError> {
        let body = WriteBody::Delete(Preconditions {
            uid: params.preconditions.as_ref().and_then(|p| p.uid.clone()),
            resource_version: (params.preconditions.as_ref())
                .and_then(|p| p.resource_version.clone()),
            grace_period_seconds: params.grace_period_seconds,
            foreground: matches!(
                params.propagation_policy,
                Some(PropagationPolicy::Foreground)
            ),
        });
        self.send(resource, namespace, name, body, params.dry_run)
            .await
    }
}

/// The engine's `write` as a request, to name it in a problem; `None` for one the engine does not
/// send: an object whose kind the cluster does not serve, or that is already gone.
#[must_use]
pub fn request(write: &Write) -> Option<WriteRequest> {
    let place = write.place.as_ref()?;
    let body = match &write.op {
        Op::Apply { force } => apply_body(&write.object, FIELD_MANAGER, *force).ok()?,
        Op::ApplySettings => apply_body(&write.object, SETTINGS_FIELD_MANAGER, true).ok()?,
        Op::Delete(preconditions) => {
            let preconditions = preconditions.as_ref()?;
            WriteBody::Delete(Preconditions {
                uid: preconditions.uid.clone(),
                resource_version: preconditions.resource_version.clone(),
                ..Preconditions::default()
            })
        }
    };
    Some(WriteRequest {
        target: target(&place.resource, place.namespace.as_deref(), &place.name),
        body,
        dry_run: false,
    })
}

/// An inline manifest that carries the inputs of its release.
#[must_use]
pub fn has_inputs(object: &DynamicObject) -> bool {
    object
        .metadata
        .annotations
        .as_ref()
        .is_some_and(|a| a.contains_key(INPUTS))
}

/// The server-side apply of `object` as `field_manager`. A settings write without a version
/// must create. For an update Kubernetes [checks the version] and [refuses to create with a UID].
///
/// [checks the version]: https://github.com/kubernetes/kubernetes/blob/v1.34.0/staging/src/k8s.io/apiserver/pkg/registry/generic/registry/store.go#L610-L680
/// [refuses to create with a UID]: https://github.com/kubernetes/kubernetes/blob/v1.34.0/staging/src/k8s.io/apiserver/pkg/endpoints/handlers/patch.go#L553-L563
fn apply_body(
    object: &DynamicObject,
    field_manager: &'static str,
    force: bool,
) -> Result<WriteBody, ClusterError> {
    let create = object.metadata.resource_version.is_none()
        && (field_manager == SETTINGS_FIELD_MANAGER || has_inputs(object));
    let object = serde_json::to_value(object).map_err(|e| ClusterError::Decode(e.to_string()))?;
    // Zeabur's client applies as `zeabur` by default.
    Ok(if create {
        WriteBody::CreateAs {
            field_manager,
            object,
        }
    } else if field_manager == FIELD_MANAGER && !force {
        WriteBody::Apply(object)
    } else {
        WriteBody::ApplyAs {
            field_manager,
            object,
            force,
        }
    })
}

/// The `key=value` terms of a label selector, the only form the engine sends.
struct Selector(Vec<(String, String)>);

impl Selector {
    fn parse(selector: Option<&str>) -> Result<Self, ClusterError> {
        let terms = selector
            .into_iter()
            .flat_map(|s| s.split(','))
            .filter(|t| !t.is_empty())
            .map(|term| {
                term.split_once('=')
                    .map(|(k, v)| (k.trim().to_owned(), v.trim().to_owned()))
                    .ok_or_else(|| {
                        ClusterError::Decode(format!("unsupported label selector {term}"))
                    })
            })
            .collect::<Result<_, _>>()?;
        Ok(Self(terms))
    }

    fn selects(&self, metadata: &ObjectMeta) -> bool {
        self.0.iter().all(|(key, value)| {
            metadata
                .labels
                .as_ref()
                .and_then(|l| l.get(key))
                .is_some_and(|v| v == value)
        })
    }
}

/// Zeabur's reference to `resource`.
#[must_use]
pub fn resource_ref(resource: &ApiResource) -> ResourceRef {
    ResourceRef::new(
        &resource.group,
        &resource.version,
        &resource.plural,
        &resource.kind,
    )
}

/// Zeabur's write target for the object `name` of `resource` in `namespace`.
#[must_use]
pub fn target(resource: &ApiResource, namespace: Option<&str>, name: &str) -> ObjectTarget {
    resource_ref(resource).target(namespace.unwrap_or_default(), name)
}

/// The engine's error for a call that Zeabur's client failed.
#[must_use]
pub fn from_zeabur(error: zeabur_kube::ClusterError) -> ClusterError {
    match error {
        zeabur_kube::ClusterError::Status(status) => ClusterError::from(kube_status(status)),
        zeabur_kube::ClusterError::Transport(e) => ClusterError::Transport(e),
        zeabur_kube::ClusterError::Decode(e) => ClusterError::Decode(e),
        zeabur_kube::ClusterError::InvalidName(name) => {
            ClusterError::from(kube_status(status_not_found(&name)))
        }
    }
}

/// Zeabur's error for a call of the engine that failed.
#[must_use]
pub fn to_zeabur(error: ClusterError) -> zeabur_kube::ClusterError {
    match error {
        ClusterError::Status(status) => {
            zeabur_kube::ClusterError::Status(zeabur_kube::kube_status(&status))
        }
        ClusterError::Transport(e) => zeabur_kube::ClusterError::Transport(e),
        ClusterError::Decode(e) => zeabur_kube::ClusterError::Decode(e),
        other => zeabur_kube::ClusterError::Decode(other.to_string()),
    }
}

fn status_not_found(name: &str) -> Status {
    Status::new(404, "NotFound", format!("no such object: {name}"))
}

fn kube_status(status: Status) -> KubeStatus {
    let details = status.details.map(|d| StatusDetails {
        name: d.name,
        group: d.group,
        kind: d.kind,
        uid: String::new(),
        causes: d
            .causes
            .into_iter()
            .map(|c| StatusCause {
                reason: c.reason,
                message: c.message,
                field: c.field,
            })
            .collect(),
        retry_after_seconds: d.retry_after_seconds.unwrap_or_default(),
    });
    KubeStatus {
        status: Some(StatusSummary::Failure),
        code: status.code,
        message: status.message,
        reason: status.reason,
        details,
        metadata: None,
    }
}

/// Whether kube-apiserver refused a write because it could not call a webhook whose
/// `failurePolicy` is `Fail`. The call or its answer failed: no endpoint, a refused connection, a
/// timeout or an untrusted certificate [k8s-mutating] [k8s-validating]. The answer of a webhook
/// that refuses the object starts with `admission webhook` [k8s-rejection].
///
/// [k8s-mutating]: https://github.com/kubernetes/kubernetes/blob/v1.34.0/staging/src/k8s.io/apiserver/pkg/admission/plugin/webhook/mutating/dispatcher.go#L204-L230
/// [k8s-validating]: https://github.com/kubernetes/kubernetes/blob/v1.34.0/staging/src/k8s.io/apiserver/pkg/admission/plugin/webhook/validating/dispatcher.go#L199-L220
/// [k8s-rejection]: https://github.com/kubernetes/kubernetes/blob/v1.34.0/staging/src/k8s.io/apiserver/pkg/admission/plugin/webhook/errors/statuserror.go
fn webhook_not_called(error: &zeabur_kube::ClusterError) -> bool {
    matches!(error, zeabur_kube::ClusterError::Status(status)
        if status.code == 500
            && status.message.starts_with("Internal error occurred: failed calling webhook"))
}

/// Repeats `apply` until `deadline` while [`webhook_not_called`]: a webhook's Deployment can be
/// ready before its server listens or its `caBundle` is set. The last answer is returned.
///
/// A cancelled write can still reach the cluster, so none is cancelled: no attempt starts when
/// less time is left than the last one took.
async fn apply_when_serving<T, F>(
    deadline: Option<Instant>,
    mut apply: impl FnMut() -> F,
) -> Result<T, zeabur_kube::ClusterError>
where
    F: Future<Output = Result<T, zeabur_kube::ClusterError>>,
{
    let mut delay = Duration::from_millis(500);
    loop {
        let start = Instant::now();
        let result = apply().await;
        let took = start.elapsed();
        let again = result.as_ref().is_err_and(webhook_not_called)
            && deadline.is_some_and(|deadline| Instant::now() + delay + took < deadline);
        if !again {
            return result;
        }
        tokio::time::sleep(delay).await;
        delay = (delay * 2).min(Duration::from_secs(5));
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::time::Instant;
    use zeabur_kube::ClusterError;

    use super::{Status, apply_when_serving};

    /// What kube-apiserver v1.34 answers when it cannot call a webhook: `NewInternalError` around
    /// `ErrCallingWebhook`.
    const NOT_CALLED: [&str; 4] = [
        "Internal error occurred: failed calling webhook \"validator.longhorn.io\": failed to call \
         webhook: Post \"https://longhorn-admission-webhook.longhorn-system.svc:9502/v1/webhook/validation?timeout=10s\": \
         no endpoints available for service \"longhorn-admission-webhook\"",
        "Internal error occurred: failed calling webhook \"webhook.cert-manager.io\": failed to call \
         webhook: Post \"https://cert-manager-webhook.cert-manager.svc:443/validate?timeout=30s\": \
         dial tcp 10.43.7.12:443: connect: connection refused",
        "Internal error occurred: failed calling webhook \"webhook.cert-manager.io\": failed to call \
         webhook: Post \"https://cert-manager-webhook.cert-manager.svc:443/validate?timeout=30s\": \
         context deadline exceeded",
        "Internal error occurred: failed calling webhook \"webhook.cert-manager.io\": failed to call \
         webhook: Post \"https://cert-manager-webhook.cert-manager.svc:443/validate?timeout=30s\": \
         tls: failed to verify certificate: x509: certificate signed by unknown authority",
    ];

    fn refused(code: u16, reason: &str, message: &str) -> ClusterError {
        ClusterError::Status(Status::new(code, reason, message))
    }

    #[tokio::test(start_paused = true)]
    async fn an_apply_waits_until_the_webhook_answers() {
        for message in NOT_CALLED {
            let start = Instant::now();
            let serves = start + Duration::from_secs(40);
            let result = apply_when_serving(Some(start + Duration::from_mins(1)), || async move {
                if Instant::now() < serves {
                    Err(refused(500, "InternalError", message))
                } else {
                    Ok(())
                }
            })
            .await;
            assert_eq!(result, Ok(()), "{message}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_webhook_that_never_answers_gives_kube_apiservers_answer_by_the_deadline() {
        for message in NOT_CALLED {
            let error = refused(500, "InternalError", message);
            let start = Instant::now();
            let limit = Duration::from_mins(1);
            let result = apply_when_serving::<(), _>(Some(start + limit), || {
                std::future::ready(Err(error.clone()))
            })
            .await;
            assert_eq!(result, Err(error.clone()), "{message}");
            assert!(start.elapsed() <= limit, "{message}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_slow_webhook_call_ends_by_the_deadline() {
        let [_, _, timed_out, _] = NOT_CALLED;
        let error = refused(500, "InternalError", timed_out);
        let start = Instant::now();
        let limit = Duration::from_secs(45);
        let result = apply_when_serving::<(), _>(Some(start + limit), || async {
            tokio::time::sleep(Duration::from_secs(20)).await;
            Err(error.clone())
        })
        .await;
        assert_eq!(result, Err(error.clone()));
        assert!(start.elapsed() <= limit, "{:?}", start.elapsed());
    }

    #[tokio::test(start_paused = true)]
    async fn other_answers_return_at_once() {
        let deadline = Some(Instant::now() + Duration::from_mins(1));
        let [no_endpoints, ..] = NOT_CALLED;
        let denied =
            format!("admission webhook \"a.example.com\" denied the request: {no_endpoints}");
        for (deadline, error) in [
            (None, refused(500, "InternalError", no_endpoints)),
            (deadline, refused(500, "", &denied)),
            (deadline, refused(403, "Forbidden", &denied)),
            (
                deadline,
                refused(
                    500,
                    "InternalError",
                    "Internal error occurred: etcdserver: no leader",
                ),
            ),
            (
                deadline,
                refused(
                    504,
                    "Timeout",
                    "Timeout: request did not complete within requested timeout",
                ),
            ),
            (
                deadline,
                ClusterError::Transport("connection reset".to_owned()),
            ),
        ] {
            let start = Instant::now();
            let result =
                apply_when_serving::<(), _>(deadline, || std::future::ready(Err(error.clone())))
                    .await;
            assert_eq!(result, Err(error));
            assert_eq!(start.elapsed(), Duration::ZERO);
        }
    }
}
