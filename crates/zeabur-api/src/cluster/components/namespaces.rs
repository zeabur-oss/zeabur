//! Settings that list namespaces: a list of strings with `format: namespace` in a release's
//! `settings`, such as the namespaces a chart's controller watches.
//!
//! For each release with such a setting, the plan reads the namespaces that hold objects of the
//! component's `detection.crds`, so the page can mark them. When the values list namespaces at
//! that setting, the plan warns about the namespaces that hold objects and are not listed, and
//! about listed namespaces that do not exist: Helm cannot create a Role in a namespace that does
//! not exist. The reads use the person's credentials.

use std::collections::{BTreeMap, BTreeSet};

use json_patch::jsonptr::PointerBuf;
use serde_json::{Map, Value};
use zeabur_catalog::api::Snapshot;
use zeabur_catalog_engine::facts::Facts;
use zeabur_catalog_engine::inputs::ReleaseSettings;
use zeabur_core::problem::{Kind, Problem};
use zeabur_kube::{Cluster, ResourceRef};

use super::ComponentWarning;
use crate::error::ApiError;

/// The namespaces that hold objects of each release's component, by component and release, for
/// the releases with a setting that lists namespaces.
pub(super) type Holders = BTreeMap<(String, String), Vec<String>>;

/// The JSON Pointers into a release's values of every list of `format: namespace` strings in
/// `schema`, through `properties` and `items`.
#[expect(
    clippy::disallowed_types,
    reason = "a JSON Schema of any chart's values"
)]
pub(super) fn namespace_lists(schema: &Map<String, Value>) -> Vec<PointerBuf> {
    fn walk(schema: &Map<String, Value>, at: &PointerBuf, found: &mut Vec<PointerBuf>) {
        let lists_namespaces = schema
            .get("items")
            .and_then(Value::as_object)
            .and_then(|items| items.get("format"))
            .is_some_and(|f| f == "namespace");
        if lists_namespaces {
            found.push(at.clone());
        }
        let properties = schema.get("properties").and_then(Value::as_object);
        for (key, child) in properties.into_iter().flatten() {
            if let Some(child) = child.as_object() {
                let mut next = at.clone();
                next.push_back(key.as_str());
                walk(child, &next, found);
            }
        }
    }
    let mut found = Vec::new();
    walk(schema, &PointerBuf::new(), &mut found);
    found
}

/// The namespaces each release lists at `pointer`: the person's layer, else the catalog's.
/// Helm replaces a list, so the merged value is the layer's when it has one.
#[expect(clippy::disallowed_types, reason = "chart values of any chart's shape")]
fn listed(release: &ReleaseSettings, pointer: &PointerBuf) -> Vec<String> {
    let layer = Value::Object(release.layer.clone());
    let catalog = Value::Object(release.catalog.clone());
    pointer
        .resolve(&layer)
        .or_else(|_| pointer.resolve(&catalog))
        .ok()
        .and_then(Value::as_array)
        .map_or_default(|list| {
            list.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
}

/// The namespaces holding objects of each release with a namespace list, and the warnings of the
/// lists that leave out such a namespace or name one that does not exist.
pub(super) async fn check(
    cluster: &dyn Cluster,
    snapshot: &Snapshot,
    facts: &Facts,
    settings: &[ReleaseSettings],
) -> Result<(Holders, Vec<ComponentWarning>), ApiError> {
    let mut holders = Holders::new();
    let mut warnings = Vec::new();
    let mut by_component: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut existing: Option<BTreeSet<String>> = None;
    for release in settings {
        let lists = namespace_lists(&release.schema);
        if lists.is_empty() {
            continue;
        }
        let Some(file) = snapshot.components.get(&release.component) else {
            continue;
        };
        if !by_component.contains_key(&release.component) {
            let found = holding(cluster, facts, &file.declaration.detection.crds).await?;
            by_component.insert(release.component.clone(), found);
        }
        let held = by_component
            .get(&release.component)
            .cloned()
            .unwrap_or_default();
        for pointer in &lists {
            let names: BTreeSet<String> = listed(release, pointer).into_iter().collect();
            if names.is_empty() {
                continue;
            }
            let existing = match &existing {
                Some(e) => e,
                None => existing.insert(read_namespaces(cluster).await?),
            };
            let left_out: Vec<String> = held.difference(&names).cloned().collect();
            let missing: Vec<String> = names.difference(existing).cloned().collect();
            if !left_out.is_empty() || !missing.is_empty() {
                warnings.push(ComponentWarning::NamespacesLeftOut {
                    component: release.component.clone(),
                    release: release.release.clone(),
                    setting: pointer.to_string(),
                    left_out,
                    missing,
                });
            }
        }
        holders.insert(
            (release.component.clone(), release.release.clone()),
            held.into_iter().collect(),
        );
    }
    Ok((holders, warnings))
}

async fn read_namespaces(cluster: &dyn Cluster) -> Result<BTreeSet<String>, ApiError> {
    Ok(cluster
        .namespaces()
        .await
        .map_err(|e| ApiError::from(e.into_problem("namespaces")))?
        .into_iter()
        .filter_map(|n| n.metadata.name)
        .collect())
}

/// The namespaces that hold objects of `crds`. A CRD the cluster lacks holds none. A CRD that
/// exists while its kind is not served, or whose list does not answer, stops the plan: a partial
/// answer would leave namespaces out.
async fn holding(
    cluster: &dyn Cluster,
    facts: &Facts,
    crds: &[String],
) -> Result<BTreeSet<String>, ApiError> {
    let incomplete = |crd: &str| {
        ApiError::from(Problem::new(
            Kind::Conflict,
            format!(
                "Zeabur could not list every {crd} object, so it cannot tell which namespaces \
                 hold them. Check that kube-apiserver serves the CRD, then review the plan again."
            ),
        ))
    };
    if facts
        .cluster
        .unreadable
        .iter()
        .any(|u| u.resource == "customresourcedefinitions.apiextensions.k8s.io")
    {
        return Err(incomplete("CustomResourceDefinition"));
    }
    let mut found = BTreeSet::new();
    for crd in crds {
        if !facts.cluster.crds.contains(crd) {
            continue;
        }
        let served = facts
            .served
            .iter()
            .find(|r| format!("{}.{}", r.resource, r.group) == *crd)
            .ok_or_else(|| incomplete(crd))?;
        if !served.namespaced {
            continue;
        }
        let resource = ResourceRef::new(
            &served.group,
            &served.version,
            &served.resource,
            &served.kind,
        );
        let listed = cluster
            .list_metadata(&resource, None)
            .await
            .map_err(|e| ApiError::from(e.into_problem(crd)))?
            .ok_or_else(|| incomplete(crd))?;
        for object in listed {
            found.insert(object.namespace.ok_or_else(|| incomplete(crd))?);
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn finds_lists_of_namespaces_through_properties() {
        let schema = json!({
            "type": "object",
            "properties": {
                "watchNamespaces": {
                    "type": "array",
                    "items": {"type": "string", "format": "namespace"},
                },
                "rbac": {"type": "object", "properties": {"clusterWide": {"type": "boolean"}}},
                "nested": {"type": "object", "properties": {"teams": {
                    "type": "array",
                    "items": {"type": "string", "format": "namespace"},
                }}},
                "tags": {"type": "array", "items": {"type": "string"}},
            },
        });
        let found: Vec<String> = namespace_lists(schema.as_object().unwrap())
            .iter()
            .map(ToString::to_string)
            .collect();
        assert!(found.contains(&"/watchNamespaces".to_owned()));
        assert!(found.contains(&"/nested/teams".to_owned()));
        assert!(!found.contains(&"/tags".to_owned()));
    }
}
