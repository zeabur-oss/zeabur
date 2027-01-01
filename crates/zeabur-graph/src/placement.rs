//! What each object of a project belongs to, how the objects relate, and which custom objects
//! belong to nothing: Other resources.
//!
//! A root is what other objects belong to ([`RootKind`]). An object belongs to every root that
//! relations lead to, one after another:
//!
//! 1. An owner reference [k8s-owners]: the object goes with its owner. The controller of an object
//!    that a service uses goes with that service too, unless it is a root: an `ExternalSecret` goes
//!    with the Secret it writes.
//! 2. The catalog's declaration for its `apiVersion` and kind: the field that names its parent in
//!    its own namespace. An object with a controller goes with that instead.
//! 3. A reference of a built-in kind ([`crate::evidence()`]): an Ingress goes with the Service it
//!    routes to, a Service with the workload it selects, a `HorizontalPodAutoscaler` or
//!    `PodDisruptionBudget` with its target. A ConfigMap, a Secret or a claim goes with the
//!    workload that names it, and a TLS Secret with its Ingress.
//!
//! An object that no relation leads to a root from says why ([`UnplacedReason`]). A connection
//! read from a variable's value ([`crate::connections()`]) is not a relation and places nothing.
//!
//! Pods, ReplicaSets and controlled Jobs are not listed: the object that makes them counts them,
//! and what only they name is a relation of that object.
//!
//! An object's readiness is kstatus's [`readiness::generic`](zeabur_model::readiness::generic).
//!
//! [k8s-owners]: https://kubernetes.io/docs/concepts/overview/working-with-objects/owners-dependents/

mod links;
mod objects;

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use k8s_openapi::Resource;
use k8s_openapi::api::autoscaling::v2::HorizontalPodAutoscaler;
use k8s_openapi::api::core::v1::{ConfigMap, PersistentVolumeClaim, Pod, Secret, Service};
use k8s_openapi::api::networking::v1::Ingress;
use k8s_openapi::api::policy::v1::PodDisruptionBudget;
use zeabur_catalog_format::placement::{Capability, Placement as Declaration};
use zeabur_model::http_route::{GATEWAY_GROUP, HttpRoute};
use zeabur_model::kernel::object::api_group;
use zeabur_model::placement::{
    KindRef, ObjectRelation, OtherResource, PlacedObject, ProjectPlacement, RelationTarget, Root,
    RootKind, Tie, Unplaced, UnplacedReason, health,
};
use zeabur_model::{LocalObjectRef, RelationKind};

use self::links::{Ends, Link, links, parent_path};
use self::objects::{HTTP_ROUTE, Node, Objects, WORKLOADS, local};
pub use self::objects::{LISTED_KINDS, ListedKind};
use crate::ownership::ObjectKey;
use crate::{Snapshot, controller_of};

/// What a placement is computed from.
#[derive(Debug, Clone, Copy)]
pub struct Input<'a> {
    /// The project's objects.
    pub snapshot: &'a Snapshot,
    /// The project's `HTTPRoute`s.
    pub http_routes: &'a [HttpRoute],
    /// The catalog's declarations.
    pub declarations: &'a [Declaration],
    /// The kinds of which every object was read. An object of another kind that the project does
    /// not hold may exist.
    pub read_kinds: &'a BTreeSet<KindRef>,
}

/// The placement of the objects of `input`.
#[must_use]
pub fn place(input: &Input<'_>) -> ProjectPlacement {
    let objects = Objects::new(input);
    let links = links(input, &objects);
    let reach = Placer::new(input.snapshot, &objects, &links);
    let roots = reach.roots();
    let mut generated = objects.generated();
    let none = Vec::new();
    let roots_of = |name: &LocalObjectRef| roots.get(name).unwrap_or(&none);
    let mut other = Vec::new();
    let placed = objects
        .nodes
        .iter()
        .map(|(name, node)| {
            let roots = roots_of(name);
            if node.custom
                && node.metadata.is_some()
                && roots.is_empty()
                && objects.graph.root(&node.key) == &node.key
            {
                other.push(OtherResource {
                    object: name.clone(),
                    api_version: node.api_version.clone(),
                    readiness: node.readiness,
                    health: health(node.readiness),
                    cells: Vec::new(),
                });
            }
            let has_place = roots
                .iter()
                .any(|root| root.kind != RootKind::Volume || root.object != *name);
            PlacedObject {
                object: name.clone(),
                api_version: node.api_version.clone(),
                resource: node.resource.clone(),
                created_at: node
                    .metadata
                    .and_then(|meta| meta.creation_timestamp.as_ref())
                    .map(|time| time.0),
                unread: node.metadata.is_none(),
                roots: roots.clone(),
                made_by: node
                    .metadata
                    .and_then(controller_of)
                    .map(|owner| ObjectKey::owner(&node.key.namespace, owner))
                    .map(|owner| local(objects.listed(&owner))),
                generated: generated.remove(name).unwrap_or_default(),
                unplaced: (!has_place).then(|| reach.unplaced(name, node)),
            }
        })
        .collect();
    ProjectPlacement {
        objects: placed,
        relations: links.into_iter().map(relation).collect(),
        other,
        columns: Vec::new(),
    }
}

fn relation((ends, link): (Ends, Link)) -> ObjectRelation {
    ObjectRelation {
        from: ends.from,
        to: ends.to,
        kind: ends.kind,
        field_paths: link.field_paths,
        held_by: link.held_by,
        target: link.target,
    }
}

/// The relations of each object.
struct Placer<'p, 'a> {
    snapshot: &'p Snapshot,
    objects: &'p Objects<'a>,
    /// The relations of an object, made by its own fields or by another object's.
    of: BTreeMap<&'p LocalObjectRef, Vec<(&'p Ends, &'p Link)>>,
}

impl<'p, 'a> Placer<'p, 'a> {
    fn new(
        snapshot: &'p Snapshot,
        objects: &'p Objects<'a>,
        links: &'p BTreeMap<Ends, Link>,
    ) -> Self {
        let mut of: BTreeMap<&LocalObjectRef, Vec<(&Ends, &Link)>> = BTreeMap::new();
        for (ends, link) in links {
            of.entry(&ends.from).or_default().push((ends, link));
            of.entry(&ends.to).or_default().push((ends, link));
        }
        Self {
            snapshot,
            objects,
            of,
        }
    }

    fn links(&self, object: &LocalObjectRef) -> impl Iterator<Item = (&'p Ends, &'p Link)> {
        self.of.get(object).into_iter().flatten().copied()
    }

    /// The roots of each object, sorted.
    fn roots(&self) -> BTreeMap<&'p LocalObjectRef, Vec<Root>> {
        let mut out: BTreeMap<&LocalObjectRef, Vec<Root>> = BTreeMap::new();
        for (name, node) in &self.objects.nodes {
            let Some(kind) = node.role else {
                continue;
            };
            for (object, step) in self.members(name, node) {
                out.entry(object).or_default().push(Root {
                    kind,
                    object: name.clone(),
                    rule: step.map(|(rule, _)| rule),
                    through: step
                        .map(|(_, through)| through)
                        .filter(|through| *through != name)
                        .cloned(),
                });
            }
        }
        for roots in out.values_mut() {
            roots.sort_unstable();
        }
        out
    }

    /// The objects that belong to `root`, itself first, each with the relation that a shortest
    /// path from the root ends with and the object at its other end.
    fn members(
        &self,
        root: &'p LocalObjectRef,
        node: &Node<'_>,
    ) -> BTreeMap<&'p LocalObjectRef, Option<(RelationKind, &'p LocalObjectRef)>> {
        let mut found = BTreeMap::from([(root, None)]);
        let mut next = VecDeque::from([root]);
        while let Some(at) = next.pop_front() {
            for (ends, link) in self.links(at) {
                let Some(object) = self.brings(root, node, at, ends, link) else {
                    continue;
                };
                if !found.contains_key(object) {
                    found.insert(object, Some((ends.kind, at)));
                    next.push_back(object);
                }
            }
        }
        found
    }

    /// The object that a relation of `at` brings to the root of `at`; `None` when it brings none.
    /// Of the roots, only a volume also belongs to another root.
    fn brings(
        &self,
        root: &LocalObjectRef,
        root_node: &Node<'_>,
        at: &LocalObjectRef,
        ends: &'p Ends,
        link: &Link,
    ) -> Option<&'p LocalObjectRef> {
        let other = if ends.from == *at {
            &ends.to
        } else {
            &ends.from
        };
        let node = self.objects.nodes.get(other)?;
        if !link.places || !matches!(node.role, None | Some(RootKind::Volume)) || other == root {
            return None;
        }
        let belongs = if is_held(ends) { &ends.to } else { &ends.from };
        if belongs == other {
            return Some(other);
        }
        let top = self
            .objects
            .nodes
            .get(&local(self.objects.graph.root(&node.key)));
        let above_root = self
            .objects
            .graph
            .owners(&root_node.key)
            .contains(&&node.key);
        let in_another_root = top.is_some_and(|top| top.role.is_some());
        (link.controls && (above_root || !in_another_root)).then_some(other)
    }

    /// Why `name` has no place.
    fn unplaced(&self, name: &LocalObjectRef, node: &Node<'_>) -> Unplaced {
        Unplaced {
            reason: self.reason(name, node),
            tied_by: ties(name, node),
        }
    }

    fn reason(&self, name: &LocalObjectRef, node: &Node<'_>) -> UnplacedReason {
        let named = |target: RelationTarget| {
            self.links(name)
                .filter(|(ends, link)| {
                    !is_held(ends) && ends.from == *name && link.target == target
                })
                .map(|(ends, link)| {
                    let field_path = link.field_paths.first().cloned().unwrap_or_default();
                    (ends.to.clone(), field_path)
                })
                .next()
        };
        if let Some((object, field_path)) = named(RelationTarget::Unknown) {
            return UnplacedReason::UnreadParent { object, field_path };
        }
        let tied = self.links(name).find_map(|(ends, link)| {
            let other = if ends.from == *name {
                &ends.to
            } else {
                &ends.from
            };
            let belongs = if is_held(ends) { &ends.to } else { &ends.from };
            (link.target == RelationTarget::Found && link.places && belongs == name)
                .then_some(other)
        });
        if let Some(object) = tied {
            return UnplacedReason::OnlyTiedTo {
                object: object.clone(),
            };
        }
        if let Some((object, field_path)) = named(RelationTarget::Missing) {
            return UnplacedReason::Missing { object, field_path };
        }
        let selects_nothing = self.selects_nothing(name, node);
        let can_name = ties(name, node)
            .iter()
            .any(|tie| tie.field_path.is_some() && tie.kind != RelationKind::Owner);
        if can_name && selects_nothing.is_none() {
            return UnplacedReason::NamesNothing;
        }
        let kinds = self.objects.unread_of(kinds_naming(name, node));
        if !kinds.is_empty() {
            return UnplacedReason::UnreadKinds { kinds };
        }
        selects_nothing.unwrap_or(UnplacedReason::NotReferenced)
    }

    /// Why `name` has no place when it selects objects; `None` when it selects nothing by design.
    fn selects_nothing(&self, name: &LocalObjectRef, node: &Node<'_>) -> Option<UnplacedReason> {
        let has_selector = match (name.group.as_str(), name.kind.as_str()) {
            (Service::GROUP, Service::KIND) => self
                .snapshot
                .services
                .iter()
                .find(|service| service.metadata.name.as_ref() == Some(&name.name))
                .and_then(|service| service.spec.as_ref()?.selector.as_ref())
                .is_some_and(|selector| !selector.is_empty()),
            (PodDisruptionBudget::GROUP, PodDisruptionBudget::KIND) => self
                .snapshot
                .pod_disruption_budgets
                .iter()
                .find(|budget| budget.metadata.name.as_ref() == Some(&name.name))
                .is_some_and(|b| b.spec.as_ref().is_some_and(|spec| spec.selector.is_some())),
            _ => {
                let parent = node.declaration?.parent.as_ref()?;
                return parent
                    .selects
                    .is_some()
                    .then(|| UnplacedReason::SelectsNothing {
                        field_path: parent_path(parent).map(str::to_owned),
                    });
            }
        };
        has_selector.then(|| UnplacedReason::SelectsNothing {
            field_path: Some("spec.selector".to_owned()),
        })
    }
}

/// The relations that can give an object of the kind of `name` a place.
fn ties(name: &LocalObjectRef, node: &Node<'_>) -> Vec<Tie> {
    let named_by = |kinds: &[RelationKind]| {
        kinds
            .iter()
            .map(|kind| Tie {
                kind: *kind,
                field_path: None,
            })
            .collect()
    };
    let names = |kind: RelationKind, path: &str| {
        vec![Tie {
            kind,
            field_path: Some(path.to_owned()),
        }]
    };
    match (name.group.as_str(), name.kind.as_str()) {
        (ConfigMap::GROUP, ConfigMap::KIND) => named_by(&[
            RelationKind::EnvReference,
            RelationKind::EnvImport,
            RelationKind::Volume,
        ]),
        (Secret::GROUP, Secret::KIND) => named_by(&[
            RelationKind::EnvReference,
            RelationKind::EnvImport,
            RelationKind::Volume,
            RelationKind::ImagePullSecret,
            RelationKind::Route,
        ]),
        (PersistentVolumeClaim::GROUP, PersistentVolumeClaim::KIND) => {
            named_by(&[RelationKind::Volume])
        }
        (Service::GROUP, Service::KIND)
        | (PodDisruptionBudget::GROUP, PodDisruptionBudget::KIND) => {
            names(RelationKind::Selector, "spec.selector")
        }
        (Ingress::GROUP, Ingress::KIND) => names(
            RelationKind::Route,
            "spec.rules[].http.paths[].backend.service",
        ),
        (GATEWAY_GROUP, HTTP_ROUTE) => names(RelationKind::Route, "spec.rules[].backendRefs"),
        (HorizontalPodAutoscaler::GROUP, HorizontalPodAutoscaler::KIND) => {
            names(RelationKind::ScaleTarget, "spec.scaleTargetRef")
        }
        _ => node
            .declaration
            .and_then(|declaration| {
                Some(Tie {
                    kind: declared_kind(declaration),
                    field_path: parent_path(declaration.parent.as_ref()?).map(str::to_owned),
                })
            })
            .map_or_else(
                || names(RelationKind::Owner, "metadata.ownerReferences"),
                |tie| vec![tie],
            ),
    }
}

/// The kinds whose objects could give an object of the kind of `name` a place by naming it, or by
/// being what it selects.
fn kinds_naming<'k>(name: &LocalObjectRef, node: &Node<'k>) -> Vec<(&'k str, &'k str)> {
    let mut kinds: Vec<(&str, &str)> = WORKLOADS.to_vec();
    kinds.push((Pod::GROUP, Pod::KIND));
    if let Some(selects) = node
        .declaration
        .and_then(|d| d.parent.as_ref()?.selects.as_ref())
    {
        return vec![(api_group(&selects.api_version), selects.kind.as_str())];
    }
    if name.group == Secret::GROUP && name.kind == Secret::KIND {
        kinds.push((Ingress::GROUP, Ingress::KIND));
    } else if node.custom {
        return LISTED_KINDS.iter().map(|k| (k.group, k.kind)).collect();
    }
    kinds
}

/// How an object relates to the parent its declaration names.
fn declared_kind(declaration: &Declaration) -> RelationKind {
    if declaration.capability == Capability::Scaling {
        RelationKind::ScaleTarget
    } else {
        RelationKind::Declared
    }
}

/// Whether `to` belongs to `from`, as what a pod uses and the certificate of an Ingress do.
/// Otherwise `from` belongs to `to`.
fn is_held(ends: &Ends) -> bool {
    match ends.kind {
        RelationKind::EnvReference
        | RelationKind::EnvImport
        | RelationKind::Volume
        | RelationKind::ClaimTemplate
        | RelationKind::ImagePullSecret => true,
        RelationKind::Route => ends.to.kind == Secret::KIND,
        RelationKind::Selector
        | RelationKind::ScaleTarget
        | RelationKind::Owner
        | RelationKind::ThroughOwner
        | RelationKind::Declared => false,
    }
}
