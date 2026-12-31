//! The plan of an `upgradeTemplate` change: a server-side apply of the template's new render as
//! `zeabur-catalog`, the manager the template's install wrote it as.
//!
//! A field that another manager owns with another value is one the person changed, in Zeabur or
//! with `kubectl`: the non-forced dry run of the apply names each in a `409 Conflict`
//! [ssa-conflicts]. The plan keeps the person's value: the field is left out of the apply. A field
//! the change lists in `take` gets the template's value: the apply is forced. A field only
//! `zeabur-catalog` owns that the new render leaves out is removed by the apply
//! [ssa-removal].
//!
//! A field the person removed has no owner, so no conflict names it, and the apply sets it again.
//! When that leaves the object invalid, such as a variable with both `value` and `valueFrom`,
//! kube-apiserver refuses the dry run, and the plan asks the person to change the object by hand
//! ([`refused`]).
//!
//! The generated Secrets keep their values: the apply sends only their metadata, and a new value
//! for a key the new revision generates and the Secret lacks.
//!
//! [ssa-conflicts]: https://kubernetes.io/docs/reference/using-api/server-side-apply/#conflicts
//! [ssa-removal]: https://kubernetes.io/docs/reference/using-api/server-side-apply/#field-management

#![expect(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "templates render objects of any kind"
)]

use std::collections::BTreeMap;

use serde_json::{Value, json};
use zeabur_catalog::Catalog;
use zeabur_core::message::Message;
use zeabur_core::problem::{Kind, Problem};
use zeabur_kube::k8s_openapi::Resource as _;
use zeabur_kube::k8s_openapi::api::core::v1::Secret;
use zeabur_kube::{Cluster, ClusterExt as _, DynamicObject, ObjectTarget};
use zeabur_model::kernel::names::CATALOG_FIELD_MANAGER;
use zeabur_plan::{
    Change, FILLED_AT_APPLY, FieldManager, Fill, Plan, PlanRequest, PlannedObject, Random,
    RandomEncoding, ServedKind, Target, TemplateUpgrade, Write,
};

use super::creations::served_kind;
use crate::conflicts::{conflicts, remove_field};
use crate::error::ApiError;
use crate::projects::templates;

/// The plan of `request`'s one `upgradeTemplate` change in `project`.
///
/// # Errors
///
/// What [`templates`] refuses for the template, its domain, its inputs and the nodes'
/// architectures; `400` for a rendered kind
/// the cluster does not serve or one outside the namespace; what kube-apiserver answers the reads
/// and the dry runs.
pub(super) async fn compute(
    cluster: &dyn Cluster,
    catalog: &Catalog,
    cluster_issuer: Option<&str>,
    project: &str,
    request: &PlanRequest,
    candidate: Option<&super::release_store::Candidate>,
) -> Result<Plan, ApiError> {
    let Some(Change::UpgradeTemplate(upgrade)) = request.changes.first() else {
        return Err(ApiError::from(Problem::new(
            Kind::BadRequest,
            "A template's upgrade is planned on its own.",
        )));
    };
    let template = catalog
        .template(&upgrade.template)
        .map_err(|e| templates::problem(&e, 0, &upgrade.template))?;
    let (mut rendered, mut annotations) = templates::render(
        catalog,
        &template,
        project,
        cluster_issuer,
        upgrade.domain.as_deref(),
        &upgrade.inputs,
        0,
    )?;
    if let Some(candidate) = candidate {
        candidate.apply_to(&mut rendered)?;
        candidate.restore_annotations(&mut annotations);
    }
    let placed = if template.architectures.is_empty() {
        Vec::new()
    } else {
        let placement = templates::Placement {
            template: upgrade.template.clone(),
            architectures: template.architectures.clone(),
            selected: zeabur_catalog_engine::install::selects_architecture(&Value::Array(
                rendered.objects.clone(),
            )),
        };
        templates::place(&[placement], &super::node_architectures(cluster).await)?
    };
    let served: Vec<ServedKind> = cluster
        .served_resources()
        .await
        .map_err(|e| ApiError::from(e.into_problem("the cluster's APIs")))?
        .iter()
        .map(served_kind)
        .collect();
    let mut planned = Vec::new();
    for (name, keys) in &rendered.secrets {
        let target = target_of(&served, project, "v1", Secret::KIND, name)?;
        let found = read(cluster, &target).await?;
        let missing: BTreeMap<String, Random> = keys
            .iter()
            .filter(|(key, _)| !holds_key(found.as_ref(), key))
            .map(|(key, how)| (key.clone(), random(*how)))
            .collect();
        if upgrade.restore_revision.is_some() && !missing.is_empty() {
            return Err(ApiError::from(Problem::new(
                Kind::Conflict,
                "Restore the missing generated credentials before restoring this version.",
            )));
        }
        let body = generated_secret(&rendered.labels, &annotations, project, name, &missing);
        let fills = if missing.is_empty() {
            Vec::new()
        } else {
            vec![Fill::Random { values: missing }]
        };
        planned.push(generated_write(target, found, body, fills));
    }
    for body in rendered.objects {
        let target = target_of(
            &served,
            project,
            &text(&body, "/apiVersion"),
            &text(&body, "/kind"),
            &text(&body, "/metadata/name"),
        )?;
        let found = read(cluster, &target).await?;
        planned.push(plan_object(cluster, upgrade, target, found, body, Vec::new()).await?);
    }
    Ok(Plan {
        objects: planned,
        impact: Vec::new(),
        warnings: placed,
    })
}

/// The planned apply of `body` to `target`, which is `found` now: the fields `upgrade` does not
/// take over are left out, and the write is forced when it takes any. The plan's dry run gives
/// the object before and after ([`PlannedObject::answered`]).
async fn plan_object(
    cluster: &dyn Cluster,
    upgrade: &TemplateUpgrade,
    target: ObjectTarget,
    found: Option<DynamicObject>,
    mut body: Value,
    fills: Vec<Fill>,
) -> Result<PlannedObject, ApiError> {
    let recorded = found
        .as_ref()
        .and_then(|o| o.metadata.annotations.as_ref())
        .and_then(|a| a.get(super::release_store::REV));
    if recorded.is_some() && upgrade.release_revision.is_none() {
        return Err(ApiError::from(Problem::new(
            Kind::Conflict,
            "Review the saved release before upgrading.",
        )));
    }
    if upgrade.release_revision.is_none()
        && let Some(saved) = found
            .as_ref()
            .and_then(|object| object.metadata.annotations.as_ref())
            .and_then(|annotations| annotations.get(templates::removals::ANNOTATION))
    {
        templates::removals::replay(&mut body, saved)
            .map_err(|message| ApiError::from(Problem::new(Kind::Invalid, message)))?;
    }
    let conflicts = if found.is_some() {
        let object: DynamicObject =
            serde_json::from_value(body.clone()).map_err(|e| internal(&e))?;
        conflicts(
            cluster,
            &target,
            CATALOG_FIELD_MANAGER,
            &object,
            found.as_ref(),
        )
        .await?
    } else {
        Vec::new()
    };
    let taken: Vec<&String> = upgrade
        .take
        .iter()
        .filter(|t| {
            t.kind == target.kind
                && t.name == target.name
                && t.namespace.as_deref().is_none_or(|n| n == target.namespace)
        })
        .flat_map(|t| &t.fields)
        .collect();
    let mut take = Vec::new();
    for conflict in &conflicts {
        if taken.contains(&&conflict.field) {
            take.push(conflict.clone());
        } else {
            remove_field(&mut body, &conflict.field);
        }
    }
    let (resource_version, uid) = found
        .as_ref()
        .map_or_default(|f| (f.metadata.resource_version.clone(), f.metadata.uid.clone()));
    // A forced apply takes every field that conflicts, so it holds only for the object as read.
    if !take.is_empty() {
        pin(&mut body, resource_version.as_deref());
    }
    Ok(PlannedObject {
        target: Target {
            api_version: target.api_version,
            kind: target.kind,
            plural: target.plural,
            name: target.name,
        },
        before: None,
        after: None,
        before_yaml: None,
        after_yaml: None,
        changes: Vec::new(),
        owners: Vec::new(),
        resource_version,
        uid: uid.clone(),
        write: if uid.is_some() {
            Write::Apply {
                uid,
                body,
                field_manager: FieldManager::Catalog,
                take,
            }
        } else {
            Write::create(body)
        },
        change: None,
        warnings: Vec::new(),
        waits: false,
        raw_before: None,
        fills,
        after_from_dry_run: found.is_some(),
        conflicts,
    })
}

/// The write of a generated Secret. A missing one is created, so a second apply, or one after
/// another writer created it, is refused instead of giving it other values. One that exists gets
/// a merge patch: its create recorded the generated values as `zeabur-catalog`'s, so an apply
/// that leaves them out would remove them; the patch sets the labels, the annotations and the
/// missing keys, and removes nothing. It names the `resourceVersion` read, so a second apply of
/// it, or one after another write, is refused the same way.
fn generated_write(
    target: ObjectTarget,
    found: Option<DynamicObject>,
    mut body: Value,
    fills: Vec<Fill>,
) -> PlannedObject {
    let exists = found.is_some();
    let (resource_version, uid) =
        found.map_or_default(|f| (f.metadata.resource_version, f.metadata.uid));
    pin(&mut body, resource_version.as_deref());
    PlannedObject {
        target: Target {
            api_version: target.api_version,
            kind: target.kind,
            plural: target.plural,
            name: target.name,
        },
        before: None,
        after: None,
        before_yaml: None,
        after_yaml: None,
        changes: Vec::new(),
        owners: Vec::new(),
        resource_version,
        uid: uid.clone(),
        write: if exists {
            Write::MergePatch { uid, body }
        } else {
            Write::create(body)
        },
        change: None,
        warnings: Vec::new(),
        waits: false,
        raw_before: None,
        fills,
        after_from_dry_run: exists,
        conflicts: Vec::new(),
    }
}

/// Makes `body` a write of the object at `version` only.
fn pin(body: &mut Value, version: Option<&str>) {
    if let Some(version) = version
        && let Some(metadata) = body.get_mut("metadata").and_then(Value::as_object_mut)
    {
        metadata.insert("resourceVersion".to_owned(), json!(version));
    }
}

/// The body of a generated Secret: its labels and annotations, and a stand-in for each key of
/// `missing`, which the apply fills in.
fn generated_secret(
    labels: &BTreeMap<String, String>,
    annotations: &BTreeMap<String, String>,
    project: &str,
    name: &str,
    missing: &BTreeMap<String, Random>,
) -> Value {
    let mut body = json!({
        "apiVersion": "v1",
        "kind": Secret::KIND,
        "metadata": {"name": name, "namespace": project, "labels": labels},
        "type": "Opaque",
    });
    zeabur_catalog::templates::annotate(&mut body, annotations);
    if !missing.is_empty()
        && let Some(fields) = body.as_object_mut()
    {
        let values: serde_json::Map<String, Value> = missing
            .keys()
            .map(|key| (key.clone(), json!(FILLED_AT_APPLY)))
            .collect();
        fields.insert("stringData".to_owned(), Value::Object(values));
    }
    body
}

/// Whether the Secret `found` holds `key`.
fn holds_key(found: Option<&DynamicObject>, key: &str) -> bool {
    found
        .and_then(|f| f.data.get("data"))
        .and_then(|data| data.get(key))
        .is_some()
}

const fn random(how: zeabur_catalog::Generated) -> Random {
    Random {
        bytes: how.bytes,
        encoding: match how.encoding {
            zeabur_catalog::Encoding::Base64url => RandomEncoding::Base64url,
            zeabur_catalog::Encoding::Hex => RandomEncoding::Hex,
        },
    }
}

/// The object `name` of `kind` in `project`, refused when the cluster does not serve the kind or
/// it is not namespaced.
fn target_of(
    served: &[ServedKind],
    project: &str,
    api_version: &str,
    kind: &str,
    name: &str,
) -> Result<ObjectTarget, ApiError> {
    match zeabur_plan::resolve(served, api_version, kind) {
        Some((plural, true)) => Ok(ObjectTarget {
            api_version: api_version.to_owned(),
            kind: kind.to_owned(),
            plural,
            namespace: project.to_owned(),
            name: name.to_owned(),
        }),
        Some((_, false)) => Err(ApiError::from(Problem::new(
            Kind::BadRequest,
            format!("The template renders {kind} {name}, which is not in a namespace."),
        ))),
        None => Err(ApiError::from(Problem::new(
            Kind::BadRequest,
            format!("The cluster does not serve {api_version} {kind}, which the template renders."),
        ))),
    }
}

async fn read(
    cluster: &dyn Cluster,
    target: &ObjectTarget,
) -> Result<Option<DynamicObject>, ApiError> {
    cluster
        .find_object(&target.resource(), target.namespace(), &target.name)
        .await
        .map_err(|e| ApiError::from(e.into_problem(&format!("{} {}", target.kind, target.name))))
}

fn text(object: &Value, pointer: &str) -> String {
    object
        .pointer(pointer)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

/// `error` with the fix for an upgrade whose dry run kube-apiserver refuses as invalid: a field
/// the person removed comes back from the template next to the one they set instead.
pub(super) fn refused(mut error: ApiError) -> ApiError {
    if error.0.kind == Kind::Invalid {
        error.0.fix_for_occasion(
            "The upgrade would bring back a field you removed, next to the one you set instead. \
             Change it back by hand, then upgrade again.",
            Message::new("problem.invalid.fix.templateUpgrade"),
        );
    }
    error
}

fn internal(e: &serde_json::Error) -> ApiError {
    ApiError::from(Problem::new(Kind::Internal, e.to_string()))
}

#[cfg(test)]
mod tests {
    use zeabur_kube::memory::MemoryCluster;
    use zeabur_kube::{WriteBody, WriteRequest};

    use super::*;

    /// A conflict does not show what a Secret holds, so the apply can't tell a changed value from
    /// the reviewed one.
    #[tokio::test]
    async fn a_field_taken_over_in_a_secret_names_the_version_that_was_reviewed() {
        let cluster = MemoryCluster::default();
        let target = ObjectTarget {
            api_version: "v1".to_owned(),
            kind: Secret::KIND.to_owned(),
            plural: "secrets".to_owned(),
            namespace: "shop".to_owned(),
            name: "keys".to_owned(),
        };
        let body = |owner: &str| {
            json!({"apiVersion": "v1", "kind": "Secret",
                "metadata": {"name": "keys", "namespace": "shop", "labels": {"owner": owner}}})
        };
        cluster
            .write(&WriteRequest {
                target: target.clone(),
                body: WriteBody::CreateAs {
                    field_manager: "kubectl",
                    object: body("person"),
                },
                dry_run: false,
            })
            .await
            .unwrap();
        let upgrade: TemplateUpgrade = serde_json::from_value(json!({
            "template": "site", "revision": "r1",
            "take": [{"kind": "Secret", "name": "keys", "fields": [".metadata.labels.owner"]}]
        }))
        .unwrap();
        let found = read(&cluster, &target).await.unwrap();
        let version = found.as_ref().unwrap().metadata.resource_version.clone();
        let planned = plan_object(&cluster, &upgrade, target, found, body("site"), Vec::new())
            .await
            .unwrap();
        let Write::Apply { body, take, .. } = planned.write else {
            panic!("{:?}", planned.write);
        };
        assert_eq!(take[0].field, ".metadata.labels.owner");
        assert_eq!(body["metadata"]["resourceVersion"], json!(version));
    }
}
