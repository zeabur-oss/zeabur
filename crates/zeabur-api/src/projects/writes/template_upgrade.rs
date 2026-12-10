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
use zeabur_catalog::{Catalog, Template};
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
    let (objects, annotations) = templates::render(
        catalog,
        &template,
        project,
        cluster_issuer,
        upgrade.domain.as_deref(),
        &upgrade.inputs,
    )
    .map_err(|e| templates::problem(&e, 0, &upgrade.template))?;
    let placed = if template.architectures.is_empty() {
        Vec::new()
    } else {
        let placement = templates::Placement {
            template: upgrade.template.clone(),
            architectures: template.architectures.clone(),
            selected: zeabur_catalog_engine::install::selects_architecture(&Value::Array(
                objects.clone(),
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
    for (name, keys) in template.generated_inputs() {
        let target = target_of(&served, project, "v1", Secret::KIND, name)?;
        let found = read(cluster, &target).await?;
        let missing: BTreeMap<String, Random> = keys
            .into_iter()
            .filter(|(key, _)| !holds_key(found.as_ref(), key))
            .map(|(key, how)| (key.to_owned(), random(how)))
            .collect();
        let body = generated_secret(&template, &annotations, project, name, &missing);
        let fills = if missing.is_empty() {
            Vec::new()
        } else {
            vec![Fill::Random { values: missing }]
        };
        planned.push(generated_write(target, found, body, fills));
    }
    for body in objects {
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
    if let Some(found) = &found {
        let live = serde_json::to_value(found).map_err(|e| internal(&e))?;
        let owned = live
            .pointer("/metadata/managedFields")
            .and_then(Value::as_array)
            .and_then(|entries| {
                entries.iter().find(|e| {
                    e["manager"] == CATALOG_FIELD_MANAGER
                        && e["operation"] == "Apply"
                        && e.get("subresource").is_none()
                })
            })
            .and_then(|e| e.get("fieldsV1"));
        keep_switched_sources(&mut body, &live, owned);
    }
    let mut take = Vec::new();
    for conflict in &conflicts {
        if taken.contains(&&conflict.field) {
            take.push(conflict.field.clone());
        } else {
            remove_field(&mut body, &conflict.field);
        }
    }
    let resource_version = found
        .as_ref()
        .and_then(|f| f.metadata.resource_version.clone());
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
        write: Write::Apply {
            body: body.clone(),
            field_manager: FieldManager::Catalog,
            take,
        },
        change: None,
        warnings: Vec::new(),
        raw_before: None,
        raw_after: body,
        fills,
        after_from_dry_run: found.is_some(),
        conflicts,
    })
}

/// Leaves out of `body` each environment variable that sets `value` where `live` sets
/// `valueFrom`, or the other way round, unless `zeabur-catalog` owns the live source (`owned`, its
/// `fieldsV1`, follows the walk): then the template switched it. Only one of the two may be set,
/// and the person's switch removed the template's field, so no conflict names it; the person's
/// variable stays whole. Lists are matched by `name`, as server-side apply merges containers and
/// variables, and as `fieldsV1` keys them (`k:{"name":…}`) [k8s-fields-v1].
///
/// [k8s-fields-v1]: https://kubernetes.io/docs/reference/using-api/server-side-apply/#field-management
fn keep_switched_sources(body: &mut Value, live: &Value, owned: Option<&Value>) {
    match (body, live) {
        (Value::Object(body), Value::Object(live)) => {
            for (key, child) in body.iter_mut() {
                if let Some(live) = live.get(key) {
                    let owned = owned.and_then(|o| o.get(format!("f:{key}")));
                    keep_switched_sources(child, live, owned);
                }
            }
        }
        (Value::Array(items), Value::Array(live)) => {
            items.retain_mut(|item| {
                let Some(name) = item.get("name").cloned() else {
                    return true;
                };
                let Some(other) = live.iter().find(|l| l.get("name") == Some(&name)) else {
                    return true;
                };
                let owned = owned.and_then(|o| o.get(format!("k:{}", json!({"name": name}))));
                let source = |v: &Value| (v.get("value").is_some(), v.get("valueFrom").is_some());
                let switched_by_person = match (source(item), source(other)) {
                    ((true, false), (false, true)) => {
                        owned.and_then(|o| o.get("f:valueFrom")).is_none()
                    }
                    ((false, true), (true, false)) => {
                        owned.and_then(|o| o.get("f:value")).is_none()
                    }
                    _ => false,
                };
                if !switched_by_person {
                    keep_switched_sources(item, other, owned);
                }
                !switched_by_person
            });
        }
        _ => {}
    }
}

/// The write of a generated Secret. A missing one is created, so a second apply, or one after
/// another writer created it, is refused instead of giving it other values. One that exists gets
/// a merge patch: its create recorded the generated values as `zeabur-catalog`'s, so an apply
/// that leaves them out would remove them; the patch sets the labels, the annotations and the
/// missing keys, and removes nothing. A patch that fills in keys names the `resourceVersion`
/// read, so a second apply of it, or one after another write, is refused the same way.
fn generated_write(
    target: ObjectTarget,
    found: Option<DynamicObject>,
    mut body: Value,
    fills: Vec<Fill>,
) -> PlannedObject {
    let exists = found.is_some();
    let resource_version = found.and_then(|f| f.metadata.resource_version);
    if !fills.is_empty()
        && let Some(version) = &resource_version
        && let Some(metadata) = body.get_mut("metadata").and_then(Value::as_object_mut)
    {
        metadata.insert("resourceVersion".to_owned(), json!(version));
    }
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
        write: if exists {
            Write::MergePatch { body: body.clone() }
        } else {
            Write::Create { body: body.clone() }
        },
        change: None,
        warnings: Vec::new(),
        raw_before: None,
        raw_after: body,
        fills,
        after_from_dry_run: exists,
        conflicts: Vec::new(),
    }
}

/// The body of a generated Secret: its labels and annotations, and a stand-in for each key of
/// `missing`, which the apply fills in.
fn generated_secret(
    template: &Template,
    annotations: &BTreeMap<String, String>,
    project: &str,
    name: &str,
    missing: &BTreeMap<String, Random>,
) -> Value {
    let mut body = json!({
        "apiVersion": "v1",
        "kind": Secret::KIND,
        "metadata": {"name": name, "namespace": project, "labels": template.labels},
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

fn internal(e: &serde_json::Error) -> ApiError {
    ApiError::from(Problem::new(Kind::Internal, e.to_string()))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::keep_switched_sources;

    fn container(env: &serde_json::Value) -> serde_json::Value {
        json!({"spec": {"containers": [{"name": "app", "env": env}]}})
    }

    /// The live `fieldsV1` of `zeabur-catalog`, owning `source` of variable `A`.
    fn owning(source: &str) -> serde_json::Value {
        json!({"f:spec": {"f:containers": {r#"k:{"name":"app"}"#: {"f:env": {
            r#"k:{"name":"A"}"#: {"f:name": {}, (format!("f:{source}")): {}}}}}}})
    }

    #[test]
    fn a_variable_the_person_switched_is_left_out_and_one_the_template_switched_is_kept() {
        let template =
            container(&json!([{"name": "A", "value": "1"}, {"name": "B", "value": "2"}]));
        let reference = json!({"secretKeyRef": {"name": "s", "key": "a"}});
        let live =
            container(&json!([{"name": "A", "valueFrom": reference}, {"name": "B", "value": "2"}]));

        // The person switched A: zeabur-catalog owns no `valueFrom`.
        let mut body = template.clone();
        keep_switched_sources(&mut body, &live, Some(&owning("value")));
        assert_eq!(body, container(&json!([{"name": "B", "value": "2"}])));
        let mut body = template.clone();
        keep_switched_sources(&mut body, &live, None);
        assert_eq!(body, container(&json!([{"name": "B", "value": "2"}])));

        // The new revision switches A to a value: zeabur-catalog owns the live `valueFrom`.
        let mut body = template.clone();
        keep_switched_sources(&mut body, &live, Some(&owning("valueFrom")));
        assert_eq!(body, template);
    }
}
