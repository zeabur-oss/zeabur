//! The namespaces a chart's controller watches, for a release whose catalog entry has `watch`.
//!
//! `watch.namespaces` points into the release's values at a list of namespace names, and
//! `watch.all`, when the chart has it, at a boolean that watches every namespace. The person sets
//! both in their layer, so the choice goes through the plan and is written with the person's own
//! credentials, like every other value.
//!
//! The plan of an install or upgrade completes the layer before the engine plans it:
//!
//! - A layer that sets neither value lists the namespaces that hold objects of the component's
//!   `detection.crds`, so an upgrade to a chart that watches only its own namespace keeps every
//!   store it manages.
//! - A listed namespace that no longer exists leaves the list: Helm would fail to create the Role
//!   of the chart in it. The plan names it.
//! - Without `all`, a list that leaves out a namespace that still holds such objects is a problem
//!   of the release, and `apply` refuses it: the controller would stop managing those objects.
//!
//! The objects are read with one list of each CRD's kind across the cluster. A CRD that exists
//! while its kind is not served, or whose list does not answer, stops the plan: a partial answer
//! would drop namespaces from the list.

use std::collections::{BTreeMap, BTreeSet};

use json_patch::jsonptr::{Pointer, PointerBuf};
use serde::{Deserialize, Serialize};
use serde_json::Map;
use utoipa::ToSchema;
use zeabur_catalog::api::Snapshot;
use zeabur_catalog::format::component::Watch;
use zeabur_catalog_engine::facts::Facts;
use zeabur_catalog_engine::inputs::{ReleaseSettings, Values};
use zeabur_core::names::LABEL_PROJECT;
use zeabur_core::problem::{Kind, Problem};
use zeabur_kube::{Cluster, ResourceRef};

use super::ChartValue;
use crate::error::ApiError;

/// The namespaces a chart release's controller watches, as the plan's layer sets them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseWatch {
    /// JSON Pointer into the layer to the list of namespace names.
    pub namespaces_at: String,
    /// JSON Pointer into the layer to the boolean that watches every namespace; absent when the
    /// chart has none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub all_at: Option<String>,
    /// The layer watches every namespace.
    pub all: bool,
    /// The namespaces the layer lists, sorted.
    pub namespaces: Vec<String>,
    /// The namespaces that hold objects of the component's CRDs, sorted. A layer that sets
    /// neither value lists these.
    pub needed: Vec<String>,
    /// The namespaces of `needed` the list leaves out while the layer does not watch every
    /// namespace. `apply` refuses while one is here.
    pub left_out: Vec<String>,
    /// The namespaces the layer listed that no longer exist. The plan leaves them out.
    pub gone: Vec<String>,
    /// The project namespaces (label `zeabur.com/project: "true"`), sorted.
    pub projects: Vec<String>,
    /// What the component's RBAC lets it do, in English, from the catalog.
    pub summary: String,
}

/// The namespaces each release with `watch` watches, by component and release.
pub(super) type Watches = BTreeMap<(String, String), ReleaseWatch>;

/// What the cluster says about namespaces, read once per plan.
struct Namespaces {
    existing: BTreeSet<String>,
    projects: Vec<String>,
}

/// Completes `given` for the releases of `settings` whose catalog entry has `watch`, and says what
/// each watches. `settings` are the releases of a first plan; a release `given` leaves out keeps
/// the layer on the cluster, which `settings` holds. Returns whether `given` changed, so the
/// caller plans again with it.
pub(super) async fn complete(
    cluster: &dyn Cluster,
    snapshot: &Snapshot,
    facts: &Facts,
    settings: &[ReleaseSettings],
    given: &mut Values,
) -> Result<(Watches, bool), ApiError> {
    let mut watches = Watches::new();
    let mut changed = false;
    let mut namespaces = None;
    let mut holders = BTreeMap::new();
    for release in settings {
        let Some(file) = snapshot.components.get(&release.component) else {
            continue;
        };
        let Some(watch) = file
            .declaration
            .release(&release.release)
            .and_then(|r| r.helm())
            .and_then(|r| r.watch.as_ref())
        else {
            continue;
        };
        let pointers = Pointers::parse(watch)?;
        let namespaces = match &namespaces {
            Some(n) => n,
            None => namespaces.insert(read_namespaces(cluster).await?),
        };
        if !holders.contains_key(&release.component) {
            let found = holding(cluster, facts, &file.declaration.detection.crds).await?;
            holders.insert(release.component.clone(), found);
        }
        let needed = holders.get(&release.component).cloned().unwrap_or_default();
        let (view, layer) = decide(
            &pointers,
            &release.layer,
            &release.catalog,
            &needed,
            namespaces,
        );
        if let Some(layer) = layer {
            given
                .entry(release.component.clone())
                .or_default()
                .releases
                .insert(release.release.clone(), layer);
            changed = true;
        }
        watches.insert(
            (release.component.clone(), release.release.clone()),
            ReleaseWatch {
                summary: file.declaration.security.summary.trim().to_owned(),
                ..view
            },
        );
    }
    Ok((watches, changed))
}

/// The `409` of `apply` while a release's list leaves out namespaces that hold its objects.
pub(super) fn refusal(watches: &Watches) -> Option<ApiError> {
    let (component, watch) = watches
        .iter()
        .find(|(_, w)| !w.left_out.is_empty())
        .map(|((component, _), w)| (component, w))?;
    Some(ApiError::from(Problem::new(
        Kind::Conflict,
        left_out(component, &watch.left_out),
    )))
}

/// The problem of a release whose list leaves out `namespaces`.
pub(super) fn left_out(component: &str, namespaces: &[String]) -> String {
    format!(
        "{component} would stop managing its objects in {}. Add them to the namespaces it \
         watches, or watch every namespace.",
        namespaces.join(", ")
    )
}

/// The parsed pointers of a `watch`.
struct Pointers {
    namespaces: PointerBuf,
    all: Option<PointerBuf>,
}

impl Pointers {
    fn parse(watch: &Watch) -> Result<Self, ApiError> {
        let parse = |p: &str| {
            PointerBuf::parse(p).map_err(|e| {
                ApiError::from(Problem::new(
                    Kind::Internal,
                    format!("The catalog's watch pointer {p} does not parse: {e}"),
                ))
            })
        };
        Ok(Self {
            namespaces: parse(&watch.namespaces)?,
            all: watch.all.as_deref().map(parse).transpose()?,
        })
    }
}

/// What a release watches, and the layer the plan writes in place of `layer` when it changes.
fn decide(
    pointers: &Pointers,
    layer: &Map<String, ChartValue>,
    catalog: &Map<String, ChartValue>,
    needed: &BTreeSet<String>,
    namespaces: &Namespaces,
) -> (ReleaseWatch, Option<Map<String, ChartValue>>) {
    let layer_value = ChartValue::Object(layer.clone());
    let catalog_value = ChartValue::Object(catalog.clone());
    let at = |p: &Pointer, v: &ChartValue| p.resolve(v).ok().cloned();
    let all_set = pointers
        .all
        .as_ref()
        .and_then(|p| at(p, &layer_value))
        .is_some();
    let all = pointers
        .all
        .as_ref()
        .and_then(|p| at(p, &layer_value).or_else(|| at(p, &catalog_value)))
        .is_some_and(|v| v == ChartValue::Bool(true));
    let listed = at(&pointers.namespaces, &layer_value);
    let defaulted = listed.is_none() && !all_set && !all;
    let names: BTreeSet<String> = if defaulted {
        needed.clone()
    } else {
        listed
            .or_else(|| at(&pointers.namespaces, &catalog_value))
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default()
    };
    let (kept, gone): (BTreeSet<String>, BTreeSet<String>) = names
        .into_iter()
        .partition(|n| namespaces.existing.contains(n));
    let left_out = if all {
        Vec::new()
    } else {
        needed.difference(&kept).cloned().collect()
    };
    let new_layer = (defaulted || !gone.is_empty()).then(|| {
        let mut value = layer_value.clone();
        let list = ChartValue::Array(kept.iter().cloned().map(ChartValue::String).collect());
        // Assigning only fails on a scalar in the way, which the schema refuses as a problem of
        // the release.
        if pointers.namespaces.assign(&mut value, list).is_ok()
            && let ChartValue::Object(map) = value
        {
            map
        } else {
            layer.clone()
        }
    });
    let view = ReleaseWatch {
        namespaces_at: pointers.namespaces.to_string(),
        all_at: pointers.all.as_ref().map(ToString::to_string),
        all,
        namespaces: kept.into_iter().collect(),
        needed: needed.iter().cloned().collect(),
        left_out,
        gone: gone.into_iter().collect(),
        projects: namespaces.projects.clone(),
        summary: String::new(),
    };
    (view, new_layer)
}

async fn read_namespaces(cluster: &dyn Cluster) -> Result<Namespaces, ApiError> {
    let all = cluster
        .namespaces()
        .await
        .map_err(|e| ApiError::from(e.into_problem("namespaces")))?;
    let mut existing = BTreeSet::new();
    let mut projects = Vec::new();
    for namespace in all {
        let Some(name) = namespace.metadata.name else {
            continue;
        };
        let project = namespace
            .metadata
            .labels
            .as_ref()
            .and_then(|l| l.get(LABEL_PROJECT))
            .is_some_and(|v| v == "true");
        if project {
            projects.push(name.clone());
        }
        existing.insert(name);
    }
    projects.sort();
    Ok(Namespaces { existing, projects })
}

/// The namespaces that hold objects of `crds`. A CRD the cluster lacks holds none.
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
