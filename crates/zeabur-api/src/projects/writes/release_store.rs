//! The release records of a template: a Secret for each revision, and a ConfigMap that indexes
//! them. Only an upgrade or a rollback reads a revision's Secret, as the person. No Secret listing.
//!
//! A record is two writes of the plan, before the template's objects: the Secret, then the index.
//! The index is a [conditional write], so of two upgrades planned from one revision the second is
//! refused before it touches a workload. An apply that stops after the index leaves the revision
//! active and partly applied. The plan of what is left ([`recorded`]) is of that same revision,
//! and the next upgrade or rollback starts from it.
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
use zeabur_kube::{
    Cluster, ClusterError, ClusterExt as _, DynamicObject, ObjectTarget, WriteRequest,
};
use zeabur_plan::{Change, PlanRequest, PlannedObject, ResumedObject, Target, Write};
use zeabur_release::{
    Base, Identity, Index, Overlay, ReleaseError as Error, Revision, TYPE, checksum,
};

use crate::error::ApiError;
use crate::projects::templates;

pub(crate) const REV: &str = "templates.zeabur.com/release";
const HASH: &str = "templates.zeabur.com/release-digest";
const OWNER: &str = "templates.zeabur.com/release-index";
/// How many numbers a new revision tries, each step twice as far from the active one. An apply that
/// stopped after its Secret leaves a number taken that no index names.
const NUMBERS: u32 = 16;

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
    objects: BTreeMap<String, Value>,
    /// The writes that record the revision.
    pub(super) record: Vec<PlannedObject>,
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
}

/// A confirmed revision Secret can identify the active record even if the index reply was lost.
/// `already_recorded` checks its digest before resuming.
fn recorded(id: &Identity, active: u32, uid: Option<&str>, resume: &[ResumedObject]) -> bool {
    let Some(uid) = uid else {
        return false;
    };
    let index = id.name();
    let secret = id.secret(active);
    resume.iter().any(|o| {
        o.done
            && !o.deletes
            && o.target.api_version == "v1"
            && ((o.target.kind == "ConfigMap"
                && o.target.name == index
                && o.uid.as_deref() == Some(uid))
                || (o.target.kind == "Secret" && o.target.name == secret))
    })
}

/// The Secret that holds revision `n`.
fn secret(id: &Identity, n: u32, encoded: &[u8]) -> (ObjectTarget, Write) {
    let t = target(id, Some(n));
    let body = json!({"apiVersion":"v1","kind":"Secret","type":TYPE,"immutable":true,
        "metadata":{"namespace":id.project,"name":t.name,"labels":{(OWNER):id.name()}},
        "data":{"release":STANDARD.encode(encoded)}});
    (t, Write::Create { body })
}

/// The write that takes the index from `held` to `index`.
fn indexed(
    id: &Identity,
    index: &Index,
    held: Option<&DynamicObject>,
) -> Result<(ObjectTarget, Write), ApiError> {
    let t = target(id, None);
    let value = serde_json::to_string(index).map_err(|_e| invalid())?;
    let write = if let Some(held) = held {
        let version = held
            .metadata
            .resource_version
            .as_ref()
            .ok_or_else(invalid)?;
        Write::patch(
            held.metadata.uid.as_deref(),
            vec![
                json!({"op":"test","path":"/metadata/resourceVersion","value":version}),
                json!({"op":"replace","path":"/data/index","value":value}),
            ],
        )
    } else {
        Write::Create {
            body: json!({"apiVersion":"v1","kind":"ConfigMap",
                "metadata":{"namespace":id.project,"name":t.name,"labels":{(OWNER):id.name()}},
                "data":{"index":value}}),
        }
    };
    Ok((t, write))
}

/// Dry-runs `write` of `t`, which is `held` now, and returns it as a plan shows it; `None` when an
/// object it creates exists.
async fn tried(
    cluster: &dyn Cluster,
    t: ObjectTarget,
    write: Write,
    held: Option<&DynamicObject>,
) -> Result<Option<PlannedObject>, ApiError> {
    let request = WriteRequest {
        dry_run: true,
        ..zeabur_apply::request(&t, &write)
    };
    let answer = match cluster.write(&request).await {
        Ok(written) => written.object.ok_or_else(invalid)?,
        Err(ClusterError::Status(status)) if status.reason == "AlreadyExists" => return Ok(None),
        Err(e) if t.kind == "ConfigMap" => {
            let problem = zeabur_apply::refusals::refused(
                cluster,
                "release index",
                &request,
                e,
                &zeabur_apply::redact::SecretValues::default(),
            )
            .await;
            return Err(ApiError::from(problem));
        }
        Err(e) => {
            // Admission errors may quote the entire Secret. Preserve the error kind only.
            let problem = e.into_problem("release record");
            return Err(ApiError::from(Problem::new(
                problem.kind,
                "Could not write the release record. Check Secret and ConfigMap permissions and the current revision.",
            )));
        }
    };
    let held = held
        .map(serde_json::to_value)
        .transpose()
        .map_err(|_e| invalid())?;
    let mut planned = PlannedObject {
        target: Target {
            api_version: t.api_version,
            kind: t.kind,
            plural: t.plural,
            name: t.name,
        },
        before: None,
        after: None,
        before_yaml: None,
        after_yaml: None,
        changes: Vec::new(),
        owners: Vec::new(),
        resource_version: None,
        uid: None,
        write,
        change: None,
        warnings: Vec::new(),
        raw_before: None,
        fills: Vec::new(),
        after_from_dry_run: false,
        conflicts: Vec::new(),
    };
    planned
        .answered(held.as_ref(), &answer, &[])
        .map_err(super::plan_problem)?;
    Ok(Some(planned))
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

/// The index of `id` with its ConfigMap as read; `None` before the first revision.
pub(in crate::projects) async fn current(
    cluster: &dyn Cluster,
    id: &Identity,
) -> Result<Option<(Index, DynamicObject)>, ApiError> {
    let Some(object) = read(cluster, &target(id, None)).await? else {
        return Ok(None);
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
    Ok(Some((index, object)))
}

fn creates_secret(change: &Change) -> bool {
    matches!(zeabur_plan::created_object(change), Some(Ok(object))
        if object.get("kind").and_then(Value::as_str) == Some("Secret"))
}

pub(super) async fn prepare(
    cluster: &dyn Cluster,
    catalog: &Catalog,
    project: &str,
    issuer: Option<&str>,
    request: &PlanRequest,
    resume: &[ResumedObject],
) -> Result<Option<Candidate>, ApiError> {
    if !requested(request) {
        return Ok(None);
    }
    let (template, revision, domain, inputs, expected, restore, edits) =
        match request.changes.as_slice() {
            [prefix @ .., Change::Template(t)] if prefix.iter().all(creates_secret) => (
                &t.template,
                &t.revision,
                t.domain.as_deref(),
                &t.inputs,
                None,
                None,
                Some(&t.edits),
            ),
            [Change::UpgradeTemplate(t)] => (
                &t.template,
                &t.revision,
                t.domain.as_deref(),
                &t.inputs,
                Some(t.release_revision.filter(|n| *n > 0).ok_or_else(invalid)?),
                t.restore_revision,
                None,
            ),
            _ => return Err(invalid()),
        };
    let offered = catalog
        .template(template)
        .map_err(|e| templates::problem(&e, 0, template))?;
    let (rendered, _) = templates::render(catalog, &offered, project, issuer, domain, inputs, 0)?;
    let instance = rendered.labels.get(INSTANCE_LABEL).ok_or_else(invalid)?;
    let id = Identity {
        project: project.to_owned(),
        template: template.clone(),
        instance: instance.clone(),
    };
    let (mut index, held) = current(cluster, &id)
        .await?
        .map_or_else(Default::default, |(index, object)| (index, Some(object)));
    let uid = held.as_ref().and_then(|h| h.metadata.uid.as_deref());
    let recorded = recorded(&id, index.active, uid, resume);
    let active = expected.unwrap_or(index.active);
    if index.active != active && !recorded {
        return Err(error(Error::Stale));
    }
    let base = snapshot(&rendered, revision, domain, inputs)?;
    let previous = if edits.is_none() {
        Some(load(cluster, &id, restore.unwrap_or(active), &index).await?)
    } else {
        None
    };
    let revision = |number: u32| -> Result<(Revision, Vec<u8>), ApiError> {
        let record = match (&previous, edits) {
            (Some(previous), _) => previous
                .clone()
                .next(number, base.clone(), restore.is_some()),
            (None, edits) => Revision::new(
                id.clone(),
                number,
                base.clone(),
                patches(edits.ok_or_else(invalid)?)?,
                None,
            ),
        }
        .map_err(error)?;
        let encoded = record.encode().map_err(error)?;
        Ok((record, encoded))
    };
    if recorded {
        let (record, encoded) = revision(index.active)?;
        return already_recorded(&index, &record, &encoded, &rendered).map(Some);
    }
    let mut numbers = (0..NUMBERS).filter_map(|n| active.checked_add(1 << n));
    let (number, record, encoded, saved) = loop {
        let number = numbers.next().ok_or_else(invalid)?;
        let (record, encoded) = revision(number)?;
        let (t, write) = secret(&id, number, &encoded);
        if let Some(saved) = tried(cluster, t, write, None).await? {
            break (number, record, encoded, saved);
        }
    };
    let digest = checksum(&encoded);
    index.record(number, digest.clone());
    let (t, write) = indexed(&id, &index, held.as_ref())?;
    let indexed = tried(cluster, t, write, held.as_ref())
        .await?
        .ok_or_else(|| error(Error::Stale))?;
    Ok(Some(Candidate {
        objects: marked(&record, &rendered, number, digest)?,
        record: vec![saved, indexed],
    }))
}

/// The active revision of `index`, which the stopped apply recorded: only its objects are left.
fn already_recorded(
    index: &Index,
    record: &Revision,
    encoded: &[u8],
    rendered: &Rendered,
) -> Result<Candidate, ApiError> {
    let digest = checksum(encoded);
    // Another upgrade recorded the active revision since.
    if index.history.get(&index.active) != Some(&digest) {
        return Err(error(Error::Stale));
    }
    Ok(Candidate {
        objects: marked(record, rendered, index.active, digest)?,
        record: Vec::new(),
    })
}

/// The objects `record` asks for, each marked as revision `number` and still the object the
/// template `rendered`.
fn marked(
    record: &Revision,
    rendered: &Rendered,
    number: u32,
    digest: String,
) -> Result<BTreeMap<String, Value>, ApiError> {
    let mut objects = record.desired().map_err(error)?;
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
    Ok(objects)
}
