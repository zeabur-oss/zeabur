//! Scoped `SeaweedFS` charts. Only an administrator creates the settings layer. The server
//! can subsequently update that one layer, never a chart, Role, or binding.
#![expect(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    clippy::indexing_slicing,
    reason = "Helm values and dynamic Kubernetes objects"
)]

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use zeabur_catalog_engine::inputs::Values;
use zeabur_core::problem::{Denied, Kind, Problem};
use zeabur_kube::{Cluster, DynamicObject, ObjectTarget, ResourceRef, WriteBody, WriteRequest};
use zeabur_plan::Write;

use crate::error::ApiError;
use crate::projects::writes::ReviewedWrite;

pub(crate) const ID: &str = "seaweedfs-operator";
const GROUP: &str = "seaweed.seaweedfs.com";
const SYSTEM: &str = "kube-system";
const CONFIG: &str = "HelmChartConfig";
const RETRY: &str = "zeaburWatchRetry";
const UIDS: &str = "zeaburWatchUIDs";
const WATCH: &str = "watchNamespaces";
type Scope = BTreeMap<String, String>;

fn conflict(message: &str) -> ApiError {
    Problem::new(Kind::Conflict, format!("SeaweedFS: {message}")).into()
}

pub(crate) fn scoped(version: &str) -> bool {
    semver::Version::parse(version).is_ok_and(|v| v >= semver::Version::new(0, 2, 0))
}

async fn get(
    cluster: &dyn Cluster,
    group: &str,
    kind: &str,
    namespace: Option<&str>,
    name: &str,
) -> Result<Option<DynamicObject>, ApiError> {
    let plural = format!("{}s", kind.to_ascii_lowercase());
    let resource = ResourceRef::new(group, "v1", &plural, kind);
    match cluster.get_object(&resource, namespace, name).await {
        Ok(obj) => Ok(obj),
        Err(e) if e.is_not_found() => Ok(None),
        Err(e) => Err(e.into_problem(&format!("SeaweedFS {kind} {name}")).into()),
    }
}

fn managed(obj: &DynamicObject) -> bool {
    let Some(labels) = &obj.metadata.labels else {
        return false;
    };
    labels
        .get("catalog.zeabur.com/component")
        .is_some_and(|v| v == ID)
        && labels
            .get("app.kubernetes.io/managed-by")
            .is_some_and(|v| v == "zeabur")
}

async fn config(cluster: &dyn Cluster) -> Result<Option<DynamicObject>, ApiError> {
    let obj = get(cluster, "helm.cattle.io", CONFIG, Some(SYSTEM), ID).await?;
    if let Some(c) = &obj
        && (!managed(c)
            || !c.data["spec"]["values"].is_object()
            || c.data["spec"]["valuesContent"]
                .as_str()
                .is_some_and(|s| !s.trim().is_empty())
            || c.data["spec"]["valuesSecrets"]
                .as_array()
                .is_some_and(|a| !a.is_empty()))
    {
        return Err(conflict(
            "Review the existing HelmChartConfig before managing the watch.",
        ));
    }
    Ok(obj)
}

async fn namespace(cluster: &dyn Cluster, name: &str) -> Result<Option<String>, ApiError> {
    get(cluster, "", "Namespace", None, name)
        .await?
        .map(|o| {
            o.metadata
                .uid
                .ok_or_else(|| conflict("Missing namespace UID."))
        })
        .transpose()
}

fn names(value: &Value) -> Result<BTreeSet<String>, ApiError> {
    serde_json::from_value(value.clone())
        .map_err(|_error| conflict("Expected a list of namespace names."))
}

fn tracked(values: &Value) -> Result<Scope, ApiError> {
    values.get(UIDS).map_or_else(
        || Ok(Scope::new()),
        |v| {
            serde_json::from_value(v.clone())
                .map_err(|_error| conflict("Invalid namespace UID record."))
        },
    )
}

async fn live(cluster: &dyn Cluster, values: &Value) -> Result<Scope, ApiError> {
    let mut kept = Scope::new();
    for (name, uid) in tracked(values)? {
        if namespace(cluster, &name).await?.as_ref() == Some(&uid) {
            kept.insert(name, uid);
        }
    }
    Ok(kept)
}

/// Inventory every namespaced kind, including versions added since this server shipped.
/// Cross-check discovery against CRDs so a partial discovery response cannot empty the watch.
async fn discover(cluster: &dyn Cluster) -> Result<BTreeSet<String>, ApiError> {
    let crds = ResourceRef::new(
        "apiextensions.k8s.io",
        "v1",
        "customresourcedefinitions",
        "CustomResourceDefinition",
    );
    let incomplete =
        || conflict("Incomplete discovery. Check SeaweedFS CRDs and list permissions, then retry.");
    let mut required = BTreeSet::new();
    for crd in cluster
        .list_metadata(&crds, None)
        .await
        .map_err(|e| e.into_problem("SeaweedFS CRDs"))?
        .ok_or_else(incomplete)?
    {
        if let Some(name) = crd
            .name
            .ok_or_else(incomplete)?
            .strip_suffix(".seaweed.seaweedfs.com")
        {
            required.insert(name.to_owned());
        }
    }
    let mut found = BTreeSet::new();
    for r in cluster
        .served_resources()
        .await
        .map_err(|e| e.into_problem("SeaweedFS discovery"))?
        .into_iter()
        .filter(|r| r.group == GROUP && !r.resource.contains('/'))
    {
        required.remove(&r.resource);
        if r.namespaced {
            for obj in cluster
                .list_metadata(&r.as_ref(), None)
                .await
                .map_err(|e| e.into_problem(&r.resource))?
                .ok_or_else(incomplete)?
            {
                found.insert(obj.namespace.ok_or_else(incomplete)?);
            }
        }
    }
    if !required.is_empty() {
        return Err(incomplete());
    }
    Ok(found)
}

pub(crate) async fn plan(
    cluster: &dyn Cluster,
    given: &mut Values,
) -> Result<Option<String>, ApiError> {
    let current = config(cluster).await?;
    let old = current
        .as_ref()
        .map_or(&Value::Null, |c| &c.data["spec"]["values"]);
    let layer = given
        .entry(ID.into())
        .or_default()
        .releases
        .entry(ID.into())
        .or_insert_with(|| old.as_object().cloned().unwrap_or_default());
    let previous = tracked(old)?;
    let mut scope = live(cluster, old).await?;
    if let Some(retry) = old.get(RETRY) {
        layer.insert(RETRY.into(), retry.clone());
    }
    let mut selected = BTreeSet::new();
    for value in [old.get(WATCH), layer.get(WATCH)].into_iter().flatten() {
        selected.extend(
            names(value)?
                .into_iter()
                .filter(|n| !previous.contains_key(n)),
        );
    }
    selected.extend(discover(cluster).await?);
    for name in selected {
        let uid = namespace(cluster, &name).await?.ok_or_else(|| {
            conflict(&format!(
                "Namespace {name} is missing. Review the watch before upgrading."
            ))
        })?;
        scope.insert(name, uid);
    }
    let rbac = layer
        .entry("rbac")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or_else(|| conflict("Invalid rbac settings."))?;
    rbac.insert("clusterWide".into(), Value::Bool(false));
    rbac.insert("create".into(), Value::Bool(true));
    layer.insert(WATCH.into(), json!(scope.keys().collect::<Vec<_>>()));
    layer.insert(UIDS.into(), json!(scope));
    Ok(current.and_then(|obj| obj.metadata.resource_version))
}

// The controller defaults a config to uninstalling and reinstalling on failure, even
// when the chart specifies abort. Protect the release and reject stale admin writes.
pub(crate) fn protect(plan: &mut zeabur_catalog_engine::plan::Plan, version: Option<&String>) {
    for step in &mut plan.steps {
        if step.component != ID {
            continue;
        }
        for write in &mut step.writes {
            if write
                .object
                .types
                .as_ref()
                .is_some_and(|t| t.kind == CONFIG)
            {
                write.object.data["spec"]["failurePolicy"] = json!("retry");
                write.object.metadata.resource_version = version.cloned();
            }
        }
    }
}

/// Serialize with administrator upgrades. A version test protects against external changes.
pub(crate) static LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

async fn reconcile(
    cluster: &dyn Cluster,
    add: Option<(&str, &str)>,
    retry: bool,
) -> Result<Option<Scope>, ApiError> {
    let _guard = LOCK.lock().await;
    for _ in 0..6 {
        let Some(obj) = config(cluster).await? else {
            return Ok(None);
        };
        let values = &obj.data["spec"]["values"];
        if values.get(UIDS).is_none() {
            return Ok(None);
        }
        if values["rbac"]["clusterWide"] != false || values["rbac"]["create"] != true {
            return Err(conflict("Restore scoped RBAC in Cluster → Components."));
        }
        let old = tracked(values)?;
        if names(&values[WATCH])? != old.keys().cloned().collect() {
            return Err(conflict(
                "The watch was edited. Review SeaweedFS in Cluster → Components.",
            ));
        }
        let mut scope = live(cluster, values).await?;
        if let Some((project, uid)) = add {
            if namespace(cluster, project).await?.as_deref() != Some(uid) {
                return Err(conflict("The project changed."));
            }
            scope.insert(project.into(), uid.into());
        }
        if scope == old && !retry {
            return Ok(Some(scope));
        }
        let version = obj
            .metadata
            .resource_version
            .ok_or_else(|| conflict("Missing HelmChartConfig resource version."))?;
        let mut changes = vec![
            json!({"op":"test","path":"/metadata/resourceVersion","value":version}),
            json!({"op":"replace","path":"/spec/values/watchNamespaces","value":scope.keys().collect::<Vec<_>>()}),
            json!({"op":"replace","path":"/spec/values/zeaburWatchUIDs","value":scope}),
        ];
        if retry {
            changes
                .push(json!({"op":"add","path":format!("/spec/values/{RETRY}"),"value":version}));
        }
        let request = WriteRequest {
            target: ObjectTarget {
                api_version: "helm.cattle.io/v1".into(),
                kind: CONFIG.into(),
                plural: "helmchartconfigs".into(),
                namespace: SYSTEM.into(),
                name: ID.into(),
            },
            body: WriteBody::JsonPatch(Value::Array(changes)),
            dry_run: false,
        };
        match cluster.write(&request).await {
            Ok(_) => return Ok(Some(scope)),
            Err(e) if matches!(e.code(), Some(409 | 422)) => {}
            Err(e) => return Err(e.into_problem("the SeaweedFS watch").into()),
        }
    }
    Err(conflict(
        "The watch changed concurrently. Retry the request.",
    ))
}

pub(crate) fn cleanup(cluster: &Arc<dyn Cluster>) {
    let weak = Arc::downgrade(cluster);
    tokio::spawn(async move {
        while let Some(cluster) = weak.upgrade() {
            if let Err(error) = reconcile(cluster.as_ref(), None, false).await {
                tracing::warn!(?error, "could not reconcile SeaweedFS namespaces");
            }
            drop(cluster);
            tokio::time::sleep(Duration::from_secs(30)).await;
        }
    });
}

fn deployed(data: &Value, generation: Option<i64>, expected: &BTreeSet<String>) -> bool {
    let status = &data["status"];
    let replicas = data["spec"]["replicas"].as_i64().unwrap_or(1);
    generation.is_some()
        && status["observedGeneration"].as_i64() == generation
        && replicas > 0
        && ["updatedReplicas", "availableReplicas", "replicas"]
            .iter()
            .all(|k| status[k] == replicas)
        && data
            .pointer("/spec/template/spec/containers")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .flat_map(|c| c["args"].as_array().into_iter().flatten())
            .filter_map(Value::as_str)
            .filter_map(|s| s.strip_prefix("--watch-namespaces="))
            .any(|list| list.split(',').map(str::to_owned).collect::<BTreeSet<_>>() == *expected)
}

fn selected(data: &Value, expected: &BTreeSet<String>) -> bool {
    let Some(hooks) = data["webhooks"].as_array() else {
        return false;
    };
    !hooks.is_empty()
        && hooks.iter().all(|hook| {
            let selector = &hook["namespaceSelector"];
            let Some(rules) = selector["matchExpressions"].as_array() else {
                return false;
            };
            let [rule] = rules.as_slice() else {
                return false;
            };
            selector["matchLabels"]
                .as_object()
                .is_none_or(serde_json::Map::is_empty)
                && rule["key"] == "kubernetes.io/metadata.name"
                && rule["operator"] == "In"
                && names(&rule["values"]).is_ok_and(|n| n == *expected)
        })
}

async fn pending(
    cluster: &dyn Cluster,
    project: &str,
    scope: &Scope,
) -> Result<Option<&'static str>, ApiError> {
    let expected = scope.keys().cloned().collect();
    let rbac = "rbac.authorization.k8s.io";
    let role = "seaweedfs-operator-manager-role";
    let Some(r) = get(cluster, rbac, "Role", Some(project), role).await? else {
        return Ok(Some("Role"));
    };
    if !r.data["rules"].as_array().is_some_and(|rules| {
        rules.iter().any(|rule| {
            rule["apiGroups"] == json!([""])
                && rule["resourceNames"].is_null()
                && names(&rule["verbs"]).is_ok_and(|verbs| {
                    [
                        "get", "list", "watch", "create", "patch", "update", "delete",
                    ]
                    .iter()
                    .all(|v| verbs.contains(*v))
                })
                && rule["resources"]
                    .as_array()
                    .is_some_and(|rs| rs.iter().any(|v| v == "secrets"))
        })
    }) {
        return Ok(Some("Role rules"));
    }
    let Some(binding) = get(
        cluster,
        rbac,
        "RoleBinding",
        Some(project),
        "seaweedfs-operator-manager-rolebinding",
    )
    .await?
    else {
        return Ok(Some("RoleBinding"));
    };
    if binding.data["roleRef"]["kind"] != "Role"
        || binding.data["roleRef"]["name"] != role
        || !binding.data["subjects"].as_array().is_some_and(|s| {
            s.iter()
                .any(|v| v["kind"] == "ServiceAccount" && v["name"] == ID && v["namespace"] == ID)
        })
    {
        return Ok(Some("RoleBinding subject"));
    }
    for (kind, name) in [
        (
            "MutatingWebhookConfiguration",
            "seaweedfs-operator-mutating-webhook-configuration",
        ),
        (
            "ValidatingWebhookConfiguration",
            "seaweedfs-operator-validating-webhook-configuration",
        ),
    ] {
        if !get(cluster, "admissionregistration.k8s.io", kind, None, name)
            .await?
            .is_some_and(|obj| selected(&obj.data, &expected))
        {
            return Ok(Some(kind));
        }
    }
    if !get(cluster, "apps", "Deployment", Some(ID), ID)
        .await?
        .is_some_and(|obj| deployed(&obj.data, obj.metadata.generation, &expected))
    {
        return Ok(Some("operator rollout"));
    }
    Ok(None)
}

pub(crate) async fn ensure(
    server: Option<&dyn Cluster>,
    person: &dyn Cluster,
    project: &str,
    writes: &[ReviewedWrite],
) -> Result<(), ApiError> {
    let Some(write) = writes.iter().find(|w| {
        w.target.api_version == "seaweed.seaweedfs.com/v1"
            && matches!(w.target.plural.as_str(), "seaweeds" | "buckets")
            && matches!(w.write, Write::Create { .. } | Write::Apply { .. })
    }) else {
        return Ok(());
    };
    // Desktop and zeaburctl ui use the local kubeconfig for both component and
    // project writes. Propagate any refusal before creating dependent resources.
    let manager = server.unwrap_or(person);
    let Some(chart) = get(manager, "helm.cattle.io", "HelmChart", Some(SYSTEM), ID).await? else {
        return Ok(());
    };
    if !managed(&chart) || !chart.data["spec"]["version"].as_str().is_some_and(scoped) {
        return Ok(());
    }
    let uid = namespace(manager, project)
        .await?
        .ok_or_else(|| conflict("The project no longer exists."))?;
    let access = Denied::new("create", GROUP, &write.target.plural, Some(project), None);
    if !matches!(person.review_access(&access).await, Ok(true)) {
        return Err(Problem::new(
            Kind::Forbidden,
            "You cannot enable object storage in this project.",
        )
        .into());
    }
    let failed = chart.data["status"]["conditions"]
        .as_array()
        .is_some_and(|cs| {
            cs.iter()
                .any(|c| c["type"] == "Failed" && c["status"] == "True")
        });
    let mut scope = reconcile(manager, Some((project, &uid)), failed)
        .await?
        .ok_or_else(|| {
            conflict("Install the managed watch in Cluster → Components, then retry.")
        })?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(120);
    loop {
        if namespace(manager, project).await?.as_ref() != Some(&uid) {
            return Err(conflict("The project changed. Review it again."));
        }
        let Some(reason) = pending(manager, project, &scope).await? else {
            if namespace(manager, project).await?.as_ref() != Some(&uid) {
                return Err(conflict("The project changed. Review it again."));
            }
            return Ok(());
        };
        if tokio::time::Instant::now() >= deadline {
            return Err(conflict(&format!(
                "Waiting for {reason} in {project}. Check the seaweedfs-operator HelmChart in kube-system, then retry."
            )));
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
        let obj = config(manager)
            .await?
            .ok_or_else(|| conflict("The watch was removed."))?;
        scope = tracked(&obj.data["spec"]["values"])?;
        if scope.get(project) != Some(&uid) {
            return Err(conflict("The watch changed. Retry the request."));
        }
    }
}

#[cfg(test)]
mod tests;
