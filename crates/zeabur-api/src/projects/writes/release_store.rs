//! Store release records using the caller's client. Only explicit upgrade and
//! rollback requests read an individual release Secret. No Secret listing.
//!
//! Reserve the index with a [conditional write] before touching workloads.
//! If a reply is lost, leave the reservation in place for manual inspection.
//!
//! [conditional write]: https://kubernetes.io/docs/reference/using-api/api-concepts/#updates-to-existing-resources
#![expect(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "template manifests and Kubernetes JSON Patch wire bodies"
)]

use std::collections::BTreeMap;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde::Deserialize as _;
use serde_json::{Value, json};
use zeabur_catalog::templates::{INSTANCE_LABEL, annotate};
use zeabur_catalog::{Catalog, Rendered};
use zeabur_core::problem::{Kind, Problem};
use zeabur_kube::k8s_openapi::api::core::v1::{ConfigMap, Secret};
use zeabur_kube::{Cluster, ClusterExt as _, DynamicObject, ObjectTarget, WriteBody, WriteRequest};
use zeabur_plan::{Change, PlanRequest};
use zeabur_release::{
    Base, Identity, Index, Overlay, ReleaseError as Error, Revision, TYPE, checksum,
};

use crate::error::ApiError;
use crate::projects::templates;

pub(crate) const REV: &str = "templates.zeabur.com/release";
const HASH: &str = "templates.zeabur.com/release-digest";
const OWNER: &str = "templates.zeabur.com/release-index";

fn error(e: Error) -> ApiError {
    let kind = match e {
        Error::Invalid | Error::Size => Kind::Invalid,
        Error::Stale | Error::Conflict => Kind::Conflict,
    };
    ApiError::from(Problem::new(kind, e.to_string()))
}
fn invalid() -> ApiError {
    error(Error::Invalid)
}
fn target(id: &Identity, rev: Option<u32>) -> ObjectTarget {
    let (kind, plural, name) = rev.map_or_else(
        || ("ConfigMap", "configmaps", id.name()),
        |n| ("Secret", "secrets", id.secret(n)),
    );
    ObjectTarget {
        api_version: "v1".to_owned(),
        kind: kind.to_owned(),
        plural: plural.to_owned(),
        namespace: id.project.clone(),
        name,
    }
}
async fn read(cluster: &dyn Cluster, t: &ObjectTarget) -> Result<Option<DynamicObject>, ApiError> {
    cluster
        .find_object(&t.resource(), t.namespace(), &t.name)
        .await
        .map_err(|e| ApiError::from(e.into_problem("release metadata")))
}
async fn load(
    cluster: &dyn Cluster,
    id: &Identity,
    n: u32,
    index: &Index,
) -> Result<Revision, ApiError> {
    let digest = index.history.get(&n).ok_or_else(invalid)?;
    let t = target(id, Some(n));
    let object = read(cluster, &t).await?.ok_or_else(invalid)?;
    let Ok(secret) = Secret::deserialize(&object.data) else {
        return Err(invalid());
    };
    if secret.type_.as_deref() != Some(TYPE) || secret.immutable != Some(true) {
        return Err(invalid());
    }
    if object.metadata.labels.as_ref().and_then(|l| l.get(OWNER)) != Some(&id.name()) {
        return Err(invalid());
    }
    let values = cluster
        .reveal_secret(&id.project, &t.name)
        .await
        .map_err(|e| ApiError::from(e.into_problem("the selected release Secret")))?;
    let bytes = values.get("release").ok_or_else(invalid)?;
    Revision::decode(bytes, id, n, digest).map_err(error)
}

pub(in crate::projects) struct Candidate {
    id: Identity,
    index: Index,
    version: Option<String>,
    encoded: Vec<u8>,
    objects: BTreeMap<String, Value>,
}
impl Candidate {
    pub(in crate::projects) fn apply_to(&self, rendered: &mut Rendered) -> Result<(), ApiError> {
        for object in &mut rendered.objects {
            *object = self
                .objects
                .get(&templates::object_key(object))
                .ok_or_else(invalid)?
                .clone();
        }
        Ok(())
    }

    pub(super) fn restore_annotations(&self, annotations: &mut BTreeMap<String, String>) {
        if let Some(object) = self.objects.values().next() {
            for (key, value) in annotations {
                if let Some(saved) = object
                    .get("metadata")
                    .and_then(|m| m.get("annotations"))
                    .and_then(|a| a.get(key))
                    .and_then(Value::as_str)
                {
                    saved.clone_into(value);
                }
            }
        }
    }

    fn secret(&self) -> WriteRequest {
        let t = target(&self.id, Some(self.index.latest));
        let body = json!({"apiVersion":"v1","kind":"Secret","type":TYPE,"immutable":true,
            "metadata":{"namespace":self.id.project,"name":t.name,"labels":{(OWNER):self.id.name()}},
            "data":{"release":STANDARD.encode(&self.encoded)}});
        WriteRequest {
            target: t,
            body: WriteBody::Create(body),
            dry_run: true,
        }
    }
    fn reservation(&self) -> Result<WriteRequest, ApiError> {
        let t = target(&self.id, None);
        let value = serde_json::to_string(&self.index).map_err(|_e| invalid())?;
        let body = if let Some(version) = &self.version {
            WriteBody::JsonPatch(json!([
                {"op":"test","path":"/metadata/resourceVersion","value":version},
                {"op":"replace","path":"/data/index","value":value}
            ]))
        } else {
            WriteBody::Create(json!({"apiVersion":"v1","kind":"ConfigMap",
            "metadata":{"namespace":self.id.project,"name":t.name,"labels":{(OWNER):self.id.name()}},
            "data":{"index":value}}))
        };
        Ok(WriteRequest {
            target: t,
            body,
            dry_run: true,
        })
    }

    pub(super) async fn begin(&mut self, cluster: &dyn Cluster) -> Result<(), ApiError> {
        let mut reserve = self.reservation()?;
        reserve.dry_run = false;
        let version = write(cluster, &reserve).await?.ok_or_else(invalid)?;
        self.version = Some(version);
        let mut secret = self.secret();
        secret.dry_run = false;
        if let Err(failure) = write(cluster, &secret).await {
            self.finish(cluster, false).await?;
            return Err(failure);
        }
        Ok(())
    }
    pub(super) async fn finish(
        &mut self,
        cluster: &dyn Cluster,
        success: bool,
    ) -> Result<(), ApiError> {
        self.index
            .finish(self.index.latest, success)
            .map_err(error)?;
        let mut update = self.reservation()?;
        update.dry_run = false;
        write(cluster, &update).await?;
        Ok(())
    }
}

async fn write(cluster: &dyn Cluster, request: &WriteRequest) -> Result<Option<String>, ApiError> {
    cluster.write(request).await.map(|written| written.resource_version).map_err(|e| {
        // Admission errors may quote the entire Secret. Preserve the error kind only.
        let problem = e.into_problem("release record");
        ApiError::from(Problem::new(problem.kind, "Could not write the release record. Check Secret and ConfigMap permissions and the current revision."))
    })
}

pub(super) fn stamped(write: &super::ReviewedWrite) -> bool {
    match &write.write {
        zeabur_plan::Write::Create { body } | zeabur_plan::Write::Apply { body, .. } => body
            .pointer("/metadata/annotations/templates.zeabur.com~1release")
            .is_some(),
        zeabur_plan::Write::Patch { .. }
        | zeabur_plan::Write::MergePatch { .. }
        | zeabur_plan::Write::Delete { .. }
        | zeabur_plan::Write::EphemeralContainers { .. } => false,
    }
}

pub(super) fn requested(request: &PlanRequest) -> bool {
    request.changes.iter().any(|change| {
        matches!(change, Change::Template(t) if t.record_release)
            || matches!(change, Change::UpgradeTemplate(t) if t.release_revision.is_some() || t.restore_revision.is_some())
    })
}

fn snapshot(
    rendered: &Rendered,
    catalog: &str,
    domain: Option<&str>,
    inputs: &BTreeMap<String, String>,
) -> Result<Base, ApiError> {
    let mut objects = BTreeMap::new();
    for object in &rendered.objects {
        if object.get("kind").and_then(Value::as_str) == Some("Secret") {
            return Err(ApiError::from(Problem::new(
                Kind::Invalid,
                "This template contains a Secret manifest. Turn off deployment history to deploy it.",
            )));
        }
        if objects
            .insert(templates::object_key(object), object.clone())
            .is_some()
        {
            return Err(invalid());
        }
    }
    Ok(Base {
        catalog: catalog.to_owned(),
        domain: domain.map(str::to_owned),
        inputs: inputs.clone(),
        objects,
        generated: rendered
            .secrets
            .iter()
            .map(|(name, keys)| (name.clone(), keys.keys().cloned().collect()))
            .collect(),
    })
}

fn patches(edits: &BTreeMap<String, String>) -> Result<Overlay, ApiError> {
    edits
        .iter()
        .map(|(k, text)| {
            let operations = serde_json::from_str::<Value>(text).map_err(|_e| invalid())?;
            if !operations.is_array() {
                return Err(ApiError::from(Problem::new(
                    Kind::Invalid,
                    "Send YAML edits as JSON Patch when saving deployment history.",
                )));
            }
            Ok((k.clone(), operations))
        })
        .collect()
}

pub(in crate::projects) async fn current(
    cluster: &dyn Cluster,
    id: &Identity,
) -> Result<(Index, Option<String>), ApiError> {
    let Some(object) = read(cluster, &target(id, None)).await? else {
        return Ok((Index::default(), None));
    };
    if object.metadata.labels.as_ref().and_then(|l| l.get(OWNER)) != Some(&id.name()) {
        return Err(invalid());
    }
    let Ok(config) = ConfigMap::deserialize(&object.data) else {
        return Err(invalid());
    };
    let value = config
        .data
        .as_ref()
        .and_then(|d| d.get("index"))
        .ok_or_else(invalid)?;
    let index: Index = serde_json::from_str(value).map_err(|_e| invalid())?;
    let version = object.metadata.resource_version.ok_or_else(invalid)?;
    Ok((index, Some(version)))
}

pub(super) async fn prepare(
    cluster: &dyn Cluster,
    catalog: &Catalog,
    project: &str,
    issuer: Option<&str>,
    request: &PlanRequest,
) -> Result<Option<Candidate>, ApiError> {
    if !requested(request) {
        return Ok(None);
    }
    let (template, revision, domain, inputs, expected, restore, edits) =
        match request.changes.as_slice() {
            [prefix @ .., Change::Template(t)] if prefix.iter().all(|c|matches!(c, Change::Create{object,..} if object.get("kind").and_then(Value::as_str)==Some("Secret"))) => (
                &t.template,
                &t.revision,
                t.domain.as_deref(),
                &t.inputs,
                0,
                None,
                Some(&t.edits),
            ),
            [Change::UpgradeTemplate(t)] => (
                &t.template,
                &t.revision,
                t.domain.as_deref(),
                &t.inputs,
                t.release_revision.filter(|n| *n > 0).ok_or_else(invalid)?,
                t.restore_revision,
                None,
            ),
            _ => return Err(invalid()),
        };
    let offered = catalog
        .template(template)
        .map_err(|e| templates::problem(&e, 0, template))?;
    let (rendered, _) = templates::render(catalog, &offered, project, issuer, domain, inputs, 0)?;
    let id = Identity {
        project: project.to_owned(),
        template: template.clone(),
        instance: rendered
            .labels
            .get(INSTANCE_LABEL)
            .ok_or_else(invalid)?
            .clone(),
    };
    let (mut index, version) = current(cluster, &id).await?;
    if edits.is_some() && index.active > 0 {
        return Err(ApiError::from(Problem::new(
            Kind::Conflict,
            "This installation already has a deployment history. Upgrade it or choose a different instance name.",
        )));
    }
    if index.pending.is_some() || index.active != expected {
        return Err(error(Error::Stale));
    }
    let base = snapshot(&rendered, revision, domain, inputs)?;
    let number = index.latest.checked_add(1).ok_or_else(invalid)?;
    let record = if let Some(edits) = edits {
        Revision::new(id.clone(), number, base, patches(edits)?, None)
    } else {
        let previous = load(cluster, &id, restore.unwrap_or(expected), &index).await?;
        previous.next(number, base, restore.is_some())
    }
    .map_err(error)?;
    let mut objects = record.desired().map_err(error)?;
    let encoded = record.encode().map_err(error)?;
    let digest = checksum(&encoded);
    index.reserve(expected, digest.clone()).map_err(error)?;
    let marks = BTreeMap::from([
        (REV.to_owned(), number.to_string()),
        (HASH.to_owned(), digest),
    ]);
    for original in &rendered.objects {
        let key = templates::object_key(original);
        let object = objects.get_mut(&key).ok_or_else(invalid)?;
        let source = record.base().objects.get(&key).ok_or_else(invalid)?;
        if !templates::same_identity(source, object)
            || templates::object_key(object) != key
            || !templates::same_install(original, object)
        {
            return Err(invalid());
        }
        annotate(object, &marks);
    }
    let candidate = Candidate {
        id,
        index,
        version,
        encoded,
        objects,
    };
    write(cluster, &candidate.reservation()?).await?;
    write(cluster, &candidate.secret()).await?;
    Ok(Some(candidate))
}
