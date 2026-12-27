//! The relations between the objects of a placement, from [`crate::evidence()`], the routes, the
//! owner references and the fields that the catalog's declarations name.

use std::collections::{BTreeMap, BTreeSet};

use k8s_openapi::api::autoscaling::v2::HorizontalPodAutoscaler;
use k8s_openapi::api::core::v1::{Pod, Secret, Service};
use k8s_openapi::api::networking::v1::Ingress;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::LabelSelector;
#[expect(
    clippy::disallowed_types,
    reason = "the graph reads objects of any kind as on the wire"
)]
use serde_json::Value;
use zeabur_catalog_format::placement::{NameField, Parent, RefField, Selects};
use zeabur_model::adapters::{api_group, selector};
use zeabur_model::http_route::{GATEWAY_GROUP, HttpRouteExt as _};
use zeabur_model::placement::RelationTarget;
use zeabur_model::{LocalObjectRef, RelationKind, WorkloadKind, WorkloadRef};

use super::objects::{HTTP_ROUTE, Node, Objects, is, local};
use super::{Input, declared_kind};
use crate::ownership::{ObjectKey, OwnerGraph};
use crate::snapshot::name_of;
use crate::{evidence, ingress_backends, maintenance_of};

/// The two objects of a relation and its kind.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Ends {
    pub(super) from: LocalObjectRef,
    pub(super) to: LocalObjectRef,
    pub(super) kind: RelationKind,
}

/// The rest of a relation.
#[derive(Debug, Clone)]
pub(super) struct Link {
    pub(super) field_paths: Vec<String>,
    /// The generated object that holds the fields.
    pub(super) held_by: Option<LocalObjectRef>,
    pub(super) target: RelationTarget,
    /// `to` controls `from`.
    pub(super) controls: bool,
    /// Whether the relation can give an object a place.
    pub(super) places: bool,
}

/// What a workload or pod uses, or what selects it.
struct Use<'e> {
    /// The workload or pod.
    holder: LocalObjectRef,
    object: &'e LocalObjectRef,
    kind: RelationKind,
    path: Option<&'e String>,
}

impl Use<'_> {
    /// The relation, with `listing` in place of the workload or pod it lists.
    fn ends(&self, listing: LocalObjectRef) -> Ends {
        let (from, to) = if self.kind == RelationKind::Selector {
            (self.object.clone(), listing)
        } else {
            (listing, self.object.clone())
        };
        Ends {
            from,
            to,
            kind: self.kind,
        }
    }
}

/// Every relation, each once, with every field that makes it.
pub(super) fn links(input: &Input<'_>, objects: &Objects<'_>) -> BTreeMap<Ends, Link> {
    let mut links = Links {
        objects,
        found: BTreeMap::new(),
    };
    links.templates_and_pods(input);
    links.routes(input);
    links.scale_targets(input);
    links.owners();
    links.declared();
    links.found
}

struct Links<'o, 'a> {
    objects: &'o Objects<'a>,
    found: BTreeMap<Ends, Link>,
}

impl Links<'_, '_> {
    fn add(
        &mut self,
        from: &LocalObjectRef,
        to: &LocalObjectRef,
        kind: RelationKind,
        path: Option<String>,
    ) -> Option<&mut Link> {
        let known = self.objects.nodes.contains_key(from) && !self.objects.is_machinery(to);
        if !known || from == to {
            return None;
        }
        let target = self.target(to);
        let link = self
            .found
            .entry(Ends {
                from: from.clone(),
                to: to.clone(),
                kind,
            })
            .or_insert_with(|| Link {
                field_paths: Vec::new(),
                held_by: None,
                target,
                controls: false,
                places: true,
            });
        if let Some(path) = path
            && !link.field_paths.contains(&path)
        {
            link.field_paths.push(path);
        }
        Some(link)
    }

    fn target(&self, object: &LocalObjectRef) -> RelationTarget {
        match self.objects.nodes.get(object) {
            Some(node) if node.metadata.is_some() => RelationTarget::Found,
            None if self.objects.is_kind_read(object) => RelationTarget::Missing,
            Some(_) | None => RelationTarget::Unknown,
        }
    }

    /// What pod templates and pods name, and what selects them. Routes and owner references are
    /// read apart, from the object that holds the field.
    fn templates_and_pods(&mut self, input: &Input<'_>) {
        let evidence = evidence(input.snapshot);
        let relations = evidence.relations().iter().map(|r| Use {
            holder: workload_object(&r.workload),
            object: &r.object,
            kind: r.kind,
            path: r.origin.field_path.as_ref(),
        });
        let pods = evidence.pods().iter().map(|used| Use {
            holder: LocalObjectRef::of::<Pod>(&used.pod),
            object: &used.object,
            kind: used.kind,
            path: used.origin.field_path.as_ref(),
        });
        let mut generated = Vec::new();
        for found in relations.chain(pods) {
            match found.kind {
                RelationKind::EnvReference
                | RelationKind::EnvImport
                | RelationKind::Volume
                | RelationKind::ClaimTemplate
                | RelationKind::ImagePullSecret
                | RelationKind::Selector => {}
                RelationKind::Route
                | RelationKind::ScaleTarget
                | RelationKind::Owner
                | RelationKind::ThroughOwner
                | RelationKind::Declared => continue,
            }
            let listing = self.objects.listing(&found.holder);
            if listing == found.holder {
                let ends = found.ends(listing);
                self.add(&ends.from, &ends.to, ends.kind, found.path.cloned());
            } else {
                generated.push((listing, found));
            }
        }
        let of_listed: BTreeSet<Ends> = self.found.keys().cloned().collect();
        for (listing, found) in generated {
            let ends = found.ends(listing);
            let held_by = (found.kind != RelationKind::Selector).then_some(found.holder);
            let by_another = self
                .found
                .get(&ends)
                .is_some_and(|link| link.held_by != held_by);
            if of_listed.contains(&ends) || by_another {
                continue;
            }
            if let Some(link) = self.add(&ends.from, &ends.to, ends.kind, found.path.cloned()) {
                link.held_by = held_by;
            }
        }
    }

    /// The Services and TLS Secrets that Ingresses name, and the Services `HTTPRoute`s name. A
    /// maintenance Ingress goes with the Ingress that owns it, not with the page server.
    fn routes(&mut self, input: &Input<'_>) {
        for ingress in &input.snapshot.ingresses {
            let from = LocalObjectRef::of::<Ingress>(name_of(&ingress.metadata));
            if maintenance_of(ingress).is_none() {
                for (service, path) in ingress_backends(ingress) {
                    let to = LocalObjectRef::of::<Service>(service);
                    self.add(&from, &to, RelationKind::Route, Some(path));
                }
            }
            let tls = ingress.spec.iter().flat_map(|s| s.tls.iter().flatten());
            for (index, tls) in tls.enumerate() {
                if let Some(name) = &tls.secret_name {
                    let to = LocalObjectRef::of::<Secret>(name);
                    let path = format!("spec.tls[{index}].secretName");
                    self.add(&from, &to, RelationKind::Route, Some(path));
                }
            }
        }
        for route in input.http_routes {
            let from = LocalObjectRef::new(GATEWAY_GROUP, HTTP_ROUTE, route.route_name());
            for (path, service) in route.local_service_refs() {
                let to = LocalObjectRef::of::<Service>(service);
                self.add(&from, &to, RelationKind::Route, Some(path));
            }
        }
    }

    fn scale_targets(&mut self, input: &Input<'_>) {
        for autoscaler in &input.snapshot.horizontal_pod_autoscalers {
            let Some(spec) = &autoscaler.spec else {
                continue;
            };
            let target = &spec.scale_target_ref;
            let group = api_group(target.api_version.as_deref().unwrap_or_default());
            self.add(
                &LocalObjectRef::of::<HorizontalPodAutoscaler>(name_of(&autoscaler.metadata)),
                &LocalObjectRef::new(group, &target.kind, &target.name),
                RelationKind::ScaleTarget,
                Some("spec.scaleTargetRef".to_owned()),
            );
        }
    }

    fn owners(&mut self) {
        let objects = self.objects;
        for (name, node) in &objects.nodes {
            for owner in node.metadata.into_iter().flat_map(OwnerGraph::references) {
                let key = ObjectKey::owner(&node.key.namespace, owner);
                let gone = objects.is_replaced(&key);
                let to = local(objects.listed(&key));
                let path = Some("metadata.ownerReferences".to_owned());
                if let Some(link) = self.add(name, &to, RelationKind::Owner, path) {
                    link.controls |= owner.controller == Some(true);
                    if gone {
                        link.target = RelationTarget::Missing;
                        link.places = false;
                    }
                }
            }
        }
    }

    /// The parents that the declaration of each object names. A controller places its object
    /// before a declaration does.
    fn declared(&mut self) {
        let objects = self.objects;
        for (name, node) in &objects.nodes {
            let parent = node.declaration.and_then(|d| Some((d, d.parent.as_ref()?)));
            let (Some((declaration, parent)), Some(object)) = (parent, node.object) else {
                continue;
            };
            let kind = declared_kind(declaration);
            let controlled = !objects.graph.owners(&node.key).is_empty();
            let path = parent_path(parent).map(str::to_owned);
            for to in parents(&objects.nodes, parent, object) {
                if let Some(link) = self.add(name, &to, kind, path.clone()) {
                    link.places = !controlled;
                }
            }
        }
    }
}

/// The field of `parent` that names or selects the parent.
pub(super) fn parent_path(parent: &Parent) -> Option<&str> {
    let named = parent.name.as_ref().map(|name| name.path.as_str());
    let referenced = parent.reference.as_ref().map(|r| r.path.as_str());
    let selected = parent
        .selects
        .as_ref()
        .and_then(|selects| selects.selectors_path.as_deref());
    named.or(referenced).or(selected)
}

/// The objects `parent` names in `object`, whether they exist or not, or selects.
///
/// Edge: `object` is of a declared kind; the declaration names the fields to read.
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "`object` is of a declared kind; the declaration names the fields to read"
)]
fn parents(
    nodes: &BTreeMap<LocalObjectRef, Node<'_>>,
    parent: &Parent,
    object: &Value,
) -> Vec<LocalObjectRef> {
    if let Some(NameField {
        path,
        api_version,
        kind,
    }) = &parent.name
    {
        return field(object, path)
            .and_then(Value::as_str)
            .map(|name| LocalObjectRef::new(api_group(api_version), kind, name))
            .into_iter()
            .collect();
    }
    if let Some(RefField { path, default }) = &parent.reference {
        let Some(reference) = field(object, path) else {
            return Vec::new();
        };
        let member = |name: &str| reference.get(name).and_then(Value::as_str);
        let group = member("group")
            .or_else(|| member("apiVersion").map(api_group))
            .or_else(|| default.api_version.as_deref().map(api_group));
        let kind = member("kind").or(default.kind.as_deref());
        return match (group, kind, member("name")) {
            (Some(group), Some(kind), Some(name)) => vec![LocalObjectRef::new(group, kind, name)],
            _ => Vec::new(),
        };
    }
    parent
        .selects
        .as_ref()
        .map_or_else(Vec::new, |selects| selected(nodes, selects, object))
}

/// The objects of the kind `selects` names that `object` selects.
///
/// Edge: `object` is of a declared kind; the declaration names the selector field.
#[expect(
    clippy::disallowed_types,
    reason = "`object` is of a declared kind; the declaration names the selector field"
)]
fn selected(
    nodes: &BTreeMap<LocalObjectRef, Node<'_>>,
    selects: &Selects,
    object: &Value,
) -> Vec<LocalObjectRef> {
    let at = selects
        .selectors_path
        .as_deref()
        .and_then(|path| field(object, path));
    let selectors: Option<Vec<LabelSelector>> = match at {
        None | Some(Value::Null) => Some(Vec::new()),
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| serde_json::from_value(item.clone()).ok())
            .collect(),
        Some(one) => serde_json::from_value(one.clone()).ok().map(|s| vec![s]),
    };
    // A selector the reader cannot parse selects nothing.
    let Some(selectors) = selectors else {
        return Vec::new();
    };
    let group = api_group(&selects.api_version);
    let empty = BTreeMap::new();
    nodes
        .iter()
        .filter(|(_, node)| is(&node.key, group, &selects.kind))
        .filter_map(|(name, node)| Some((name, node.metadata?)))
        .filter(|(_, metadata)| {
            let annotations = metadata.annotations.as_ref().unwrap_or(&empty);
            selects
                .match_annotations
                .iter()
                .all(|(k, v)| annotations.get(k) == Some(v))
        })
        .filter(|(_, metadata)| {
            let labels = metadata.labels.as_ref().unwrap_or(&empty);
            selectors.is_empty() || selectors.iter().any(|s| selector::matches(s, labels))
        })
        .map(|(name, _)| name.clone())
        .collect()
}

fn workload_object(workload: &WorkloadRef) -> LocalObjectRef {
    let group = match workload.kind {
        WorkloadKind::CronJob | WorkloadKind::Job => "batch",
        WorkloadKind::DaemonSet | WorkloadKind::Deployment | WorkloadKind::StatefulSet => "apps",
    };
    LocalObjectRef::new(group, workload.kind.as_str(), &workload.name)
}

/// The value at a dot-delimited field `path` of `object`.
///
/// Edge: `path` comes from a catalogue declaration, so the field has no type here.
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "`path` comes from a catalogue declaration, so the field has no type here"
)]
fn field<'v>(object: &'v Value, path: &str) -> Option<&'v Value> {
    path.split('.').try_fold(object, |at, name| at.get(name))
}
