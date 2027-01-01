//! Which workloads each resource belongs to.

use std::collections::{BTreeMap, BTreeSet};

use k8s_openapi::api::autoscaling::v2::HorizontalPodAutoscaler;
use k8s_openapi::api::core::v1::{
    ConfigMap, PersistentVolumeClaim, PodSpec, PodTemplateSpec, Secret, Service as KubeService,
    Volume,
};
use k8s_openapi::api::networking::v1::Ingress;
use k8s_openapi::api::policy::v1::PodDisruptionBudget;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use k8s_openapi::{Metadata, Resource};
use zeabur_model::adapters::provenance::is_helm_release_secret;
use zeabur_model::adapters::selector;
use zeabur_model::kernel::object::api_group;
use zeabur_model::{
    Attribution, LocalObjectRef, NamespaceAttribution, ObjectReference, Ownership, Relation,
    RelationKind, WorkloadRef,
};

use crate::ownership::{ObjectKey, OwnerGraph};
use crate::snapshot::{Snapshot, name_of};
use crate::workload::{ContainerView, Workload, containers, workloads};

/// The ConfigMap kube-apiserver publishes into every namespace; nobody's configuration.
pub(crate) const ROOT_CA_CONFIG_MAP: &str = "kube-root-ca.crt";

/// The `type` of a service account token Secret.
const SERVICE_ACCOUNT_TOKEN_TYPE: &str = "kubernetes.io/service-account-token";

/// The ownership of a resource referenced by `owners`: none is an orphan, one owns it, more
/// share it. The owners come back sorted by kind then name, without duplicates.
#[must_use]
pub fn attribute(mut owners: Vec<WorkloadRef>) -> Attribution {
    owners.sort();
    owners.dedup();
    let ownership = match owners.len() {
        0 => Ownership::Orphan,
        1 => Ownership::Owned,
        _ => Ownership::Shared,
    };
    Attribution { ownership, owners }
}

/// Whether a Secret holds cluster or tool state rather than a person's configuration: a
/// service account token, or one of Helm's release records. Only its `type` is read.
#[must_use]
pub fn is_machinery_secret(secret: &Secret) -> bool {
    secret
        .type_
        .as_deref()
        .is_some_and(|kind| kind == SERVICE_ACCOUNT_TOKEN_TYPE || is_helm_release_secret(kind))
}

/// Every reference between a workload and an object of the namespace, of any kind, sorted,
/// without duplicates.
///
/// A reference counts whether or not the object exists: a dangling reference is still what
/// the workload says. Covered: `env` `valueFrom` and `envFrom` of every container, volumes
/// (also as projected volume sources), `imagePullSecrets`, the PVCs a StatefulSet's claim
/// templates created, the Services and `PodDisruptionBudgets` whose selector matches a workload's
/// pod labels, the Ingresses routing to those Services, the `HorizontalPodAutoscalers` whose
/// `scaleTargetRef` names a workload, and what owner references carry ([`OwnerGraph`]): the
/// owners of the objects a workload uses, and the objects whose owners are workloads or belong to
/// one.
#[must_use]
pub fn relations(snapshot: &Snapshot) -> Vec<Relation> {
    relations_of(snapshot, &workloads(snapshot), &OwnerGraph::new(snapshot))
}

/// [`relations`] of the workloads `all`.
///
/// Each join goes through an index rather than a scan, so the time follows the number of
/// relations found: a Service's selector is tried on the workloads carrying its rarest label
/// only, a claim template looks up the PVCs named after it, and an Ingress backend finds the
/// workloads its Service selects by the Service's name.
pub(crate) fn relations_of(
    snapshot: &Snapshot,
    all: &[Workload<'_>],
    graph: &OwnerGraph,
) -> Vec<Relation> {
    let mut out = Vec::new();
    let claims = sorted_names(&snapshot.persistent_volume_claims, |claim| &claim.metadata);
    for &workload in all {
        if let Some(template) = workload.pod_template() {
            pod_template_relations(workload, template, &mut out);
        }
        claim_template_relations(&claims, workload, &mut out);
    }
    let selected_from = out.len();
    let labels = LabelIndex::new(all);
    for service in &snapshot.services {
        selector_relations(all, &labels, service, &mut out);
    }
    let mut selected: BTreeMap<&str, Vec<&WorkloadRef>> = BTreeMap::new();
    for relation in out.get(selected_from..).unwrap_or_default() {
        selected
            .entry(relation.object.name.as_str())
            .or_default()
            .push(&relation.workload);
    }
    let mut routes = Vec::new();
    for ingress in &snapshot.ingresses {
        route_relations(&selected, &snapshot.ingresses, ingress, &mut routes);
    }
    out.append(&mut routes);
    for autoscaler in &snapshot.horizontal_pod_autoscalers {
        scale_target_relations(all, autoscaler, &mut out);
    }
    for budget in &snapshot.pod_disruption_budgets {
        budget_relations(all, budget, &mut out);
    }
    owner_relations(all, graph, &mut out);
    // Relations that compare equal are identical, so an unstable sort gives the same list.
    out.sort_unstable();
    out.dedup();
    out
}

/// The names of `objects`, sorted, so that the names starting with a prefix are one range.
fn sorted_names<T>(objects: &[T], meta: impl Fn(&T) -> &ObjectMeta) -> Vec<&str> {
    let mut names: Vec<&str> = objects.iter().map(|object| name_of(meta(object))).collect();
    names.sort_unstable();
    names
}

/// Pod template label `(key, value)` → the positions of the workloads carrying it, ascending.
struct LabelIndex<'a>(BTreeMap<(&'a str, &'a str), Vec<usize>>);

impl<'a> LabelIndex<'a> {
    fn new(all: &[Workload<'a>]) -> Self {
        let mut index: BTreeMap<(&str, &str), Vec<usize>> = BTreeMap::new();
        for (position, workload) in all.iter().enumerate() {
            for (key, value) in pod_labels(*workload).into_iter().flatten() {
                index
                    .entry((key.as_str(), value.as_str()))
                    .or_default()
                    .push(position);
            }
        }
        Self(index)
    }

    /// The positions of the workloads that may match `selector`, ascending: those carrying its
    /// rarest pair, none when one of its pairs is carried by none.
    fn candidates<'s>(&'s self, selector: &'s BTreeMap<String, String>) -> &'s [usize] {
        selector
            .iter()
            .map(|(key, value)| {
                self.0
                    .get(&(key.as_str(), value.as_str()))
                    .map_or(&[][..], Vec::as_slice)
            })
            .min_by_key(|positions| positions.len())
            .unwrap_or_default()
    }
}

/// The labels of a workload's pod template.
fn pod_labels(workload: Workload<'_>) -> Option<&BTreeMap<String, String>> {
    workload
        .pod_template()
        .and_then(|template| template.metadata.as_ref())
        .and_then(|meta| meta.labels.as_ref())
}

/// One relation from `workload` to `object`.
fn relation(
    workload: &WorkloadRef,
    object: LocalObjectRef,
    how: RelationKind,
    origin: ObjectReference,
) -> Relation {
    Relation {
        workload: workload.clone(),
        object,
        kind: how,
        origin,
    }
}

fn pod_template_relations(
    workload: Workload<'_>,
    template: &PodTemplateSpec,
    out: &mut Vec<Relation>,
) {
    let Some(spec) = template.spec.as_ref() else {
        return;
    };
    let owner = workload.reference();
    out.extend(
        spec_references(spec, &workload.pod_spec_path(), Some(workload))
            .into_iter()
            .map(|(object, how, path)| relation(&owner, object, how, workload.origin(path))),
    );
}

/// The objects pod spec `spec` at field path `base` names, each with how and the field path: the
/// `env` and `envFrom` of every container, volumes (also as projected volume sources) and
/// `imagePullSecrets`.
#[must_use]
pub fn spec_references(
    spec: &PodSpec,
    base: &str,
    template: Option<Workload<'_>>,
) -> Vec<(LocalObjectRef, RelationKind, String)> {
    let mut out = Vec::new();
    for container in containers(spec) {
        container_references(&container.path_in(base), container, &mut out);
    }
    for volume in spec.volumes.iter().flatten() {
        if template.is_some_and(|w| crate::mounts::claim_template(w, &volume.name).is_some()) {
            continue;
        }
        volume_references(
            &format!("{base}.volumes[name={}]", volume.name),
            volume,
            &mut out,
        );
    }
    out.extend(spec.image_pull_secrets.iter().flatten().map(|secret| {
        (
            LocalObjectRef::of::<Secret>(&secret.name),
            RelationKind::ImagePullSecret,
            format!("{base}.imagePullSecrets[name={}]", secret.name),
        )
    }));
    out
}

/// The `env` and `envFrom` references of one container at field path `path`.
fn container_references(
    path: &str,
    container: ContainerView<'_>,
    out: &mut Vec<(LocalObjectRef, RelationKind, String)>,
) {
    for variable in container.env {
        let Some(from) = variable.value_from.as_ref() else {
            continue;
        };
        let at =
            |selector: &str| format!("{path}.env[name={}].valueFrom.{selector}", variable.name);
        if let Some(reference) = &from.secret_key_ref {
            out.push((
                LocalObjectRef::of::<Secret>(&reference.name),
                RelationKind::EnvReference,
                at("secretKeyRef"),
            ));
        }
        if let Some(reference) = &from.config_map_key_ref {
            out.push((
                LocalObjectRef::of::<ConfigMap>(&reference.name),
                RelationKind::EnvReference,
                at("configMapKeyRef"),
            ));
        }
    }
    for (index, import) in container.env_from.iter().enumerate() {
        let at = |selector: &str| format!("{path}.envFrom[{index}].{selector}");
        if let Some(reference) = &import.secret_ref {
            out.push((
                LocalObjectRef::of::<Secret>(&reference.name),
                RelationKind::EnvImport,
                at("secretRef"),
            ));
        }
        if let Some(reference) = &import.config_map_ref {
            out.push((
                LocalObjectRef::of::<ConfigMap>(&reference.name),
                RelationKind::EnvImport,
                at("configMapRef"),
            ));
        }
    }
}

/// Whether a container mounts a single path from a volume that names `object`.
#[must_use]
pub fn mounts_subpath(spec: &PodSpec, object: &LocalObjectRef) -> bool {
    let mounts = containers(spec).flat_map(|c| c.volume_mounts).filter(|m| {
        m.sub_path.as_deref().is_some_and(|p| !p.is_empty())
            || m.sub_path_expr.as_deref().is_some_and(|p| !p.is_empty())
    });
    let mut references = Vec::new();
    for mount in mounts {
        if let Some(volume) = spec.volumes.iter().flatten().find(|v| v.name == mount.name) {
            volume_references("", volume, &mut references);
        }
    }
    references.iter().any(|(source, ..)| source == object)
}

/// The references of one pod volume at field path `path`, also as projected volume sources.
fn volume_references(
    path: &str,
    volume: &Volume,
    out: &mut Vec<(LocalObjectRef, RelationKind, String)>,
) {
    let mut add = |object: LocalObjectRef, selector: &str| {
        out.push((object, RelationKind::Volume, format!("{path}.{selector}")));
    };
    if let Some(name) = volume
        .secret
        .as_ref()
        .and_then(|s| s.secret_name.as_deref())
    {
        add(LocalObjectRef::of::<Secret>(name), "secret");
    }
    if let Some(secret) = volume
        .csi
        .as_ref()
        .and_then(|csi| csi.node_publish_secret_ref.as_ref())
    {
        add(
            LocalObjectRef::of::<Secret>(&secret.name),
            "csi.nodePublishSecretRef",
        );
    }
    if let Some(source) = &volume.config_map {
        add(LocalObjectRef::of::<ConfigMap>(&source.name), "configMap");
    }
    if let Some(source) = &volume.persistent_volume_claim {
        add(
            LocalObjectRef::of::<PersistentVolumeClaim>(&source.claim_name),
            "persistentVolumeClaim",
        );
    }
    let projected = volume
        .projected
        .iter()
        .flat_map(|projected| projected.sources.iter().flatten());
    for (index, source) in projected.enumerate() {
        if let Some(secret) = &source.secret {
            add(
                LocalObjectRef::of::<Secret>(&secret.name),
                &format!("projected.sources[{index}].secret"),
            );
        }
        if let Some(config_map) = &source.config_map {
            add(
                LocalObjectRef::of::<ConfigMap>(&config_map.name),
                &format!("projected.sources[{index}].configMap"),
            );
        }
    }
}

/// The PVCs a StatefulSet's claim templates created, matched by their name
/// `<template>-<set>-<ordinal>`.
fn claim_template_relations(claims: &[&str], workload: Workload<'_>, out: &mut Vec<Relation>) {
    let owner = workload.reference();
    let set_name = workload.name();
    for template in workload.claim_templates() {
        let template_name = name_of(&template.metadata);
        let prefix = format!("{template_name}-{set_name}-");
        let first = claims.partition_point(|claim| *claim < prefix.as_str());
        let named = claims
            .get(first..)
            .unwrap_or_default()
            .iter()
            .take_while(|claim| claim.starts_with(&prefix));
        out.extend(
            named
                .filter(|&&claim_name| {
                    created_by_claim_template(claim_name, template_name, set_name)
                })
                .map(|&claim_name| {
                    relation(
                        &owner,
                        LocalObjectRef::of::<PersistentVolumeClaim>(claim_name),
                        RelationKind::ClaimTemplate,
                        workload.origin(format!("spec.volumeClaimTemplates[name={template_name}]")),
                    )
                }),
        );
    }
}

/// Whether `claim` is named `<template>-<set>-<ordinal>`.
///
/// The rest after the prefix must be the ordinal alone, or a set named `db` would claim the PVCs
/// of one named `db-replica`.
#[must_use]
pub fn created_by_claim_template(claim: &str, template: &str, set: &str) -> bool {
    claim
        .strip_prefix(template)
        .and_then(|rest| rest.strip_prefix('-'))
        .and_then(|rest| rest.strip_prefix(set))
        .and_then(|rest| rest.strip_prefix('-'))
        .is_some_and(is_ordinal)
}

/// Whether a StatefulSet can use this decimal spelling of a replica ordinal.
#[must_use]
pub fn is_ordinal(value: &str) -> bool {
    value == "0"
        || (!value.is_empty()
            && !value.starts_with('0')
            && value.bytes().all(|b| b.is_ascii_digit()))
}

/// The workloads whose pod labels a Service's selector matches. A Service without a selector
/// selects nothing (its endpoints are managed by hand).
fn selector_relations(
    all: &[Workload<'_>],
    labels: &LabelIndex<'_>,
    service: &KubeService,
    out: &mut Vec<Relation>,
) {
    let name = name_of(&service.metadata);
    let Some(selector) = service
        .spec
        .as_ref()
        .and_then(|spec| spec.selector.as_ref())
        .filter(|selector| !selector.is_empty())
    else {
        return;
    };
    for workload in labels
        .candidates(selector)
        .iter()
        .filter_map(|&position| all.get(position))
    {
        if selects(selector, pod_labels(*workload)) {
            out.push(relation(
                &workload.reference(),
                LocalObjectRef::of::<KubeService>(name),
                RelationKind::Selector,
                ObjectReference::field("Service", name, "spec.selector".to_owned()),
            ));
        }
    }
}

/// Whether a Service's `selector` selects pods labelled `labels`. An empty selector selects
/// nothing: a Service without one has endpoints managed by hand.
pub(crate) fn selects(
    selector: &BTreeMap<String, String>,
    labels: Option<&BTreeMap<String, String>>,
) -> bool {
    !selector.is_empty()
        && selector
            .iter()
            .all(|(key, value)| labels.and_then(|labels| labels.get(key)) == Some(value))
}

/// An Ingress belongs to the workloads its backend Services select (`selected`, by Service
/// name), and so do the Secrets its `spec.tls` names. A maintenance Ingress belongs to the
/// workloads of the Ingress that owns it.
fn route_relations(
    selected: &BTreeMap<&str, Vec<&WorkloadRef>>,
    ingresses: &[Ingress],
    ingress: &Ingress,
    out: &mut Vec<Relation>,
) {
    let name = name_of(&ingress.metadata);
    let (routed, owned) = match crate::maintenance_of(ingress) {
        Some((owner, _)) => match ingresses
            .iter()
            .find(|i| i.metadata.uid.as_ref() == Some(&owner.uid))
        {
            Some(owner) => (owner, true),
            None => return,
        },
        None => (ingress, false),
    };
    let mut routed_to: Vec<&WorkloadRef> = Vec::new();
    for (service, path) in ingress_backends(routed) {
        let path = if owned {
            "metadata.ownerReferences".to_owned()
        } else {
            path
        };
        let workloads = selected.get(service).into_iter().flatten().copied();
        out.extend(workloads.clone().map(|workload| {
            relation(
                workload,
                LocalObjectRef::of::<Ingress>(name),
                RelationKind::Route,
                ObjectReference::field("Ingress", name, path.clone()),
            )
        }));
        routed_to.extend(workloads);
    }
    let tls = ingress
        .spec
        .iter()
        .flat_map(|spec| spec.tls.iter().flatten());
    for (index, secret) in tls.enumerate() {
        let Some(secret_name) = secret.secret_name.as_deref() else {
            continue;
        };
        out.extend(routed_to.iter().map(|&workload| {
            relation(
                workload,
                LocalObjectRef::of::<Secret>(secret_name),
                RelationKind::Route,
                ObjectReference::field("Ingress", name, format!("spec.tls[{index}].secretName")),
            )
        }));
    }
}

/// The workloads a `HorizontalPodAutoscaler`'s `scaleTargetRef` names.
fn scale_target_relations(
    all: &[Workload<'_>],
    autoscaler: &HorizontalPodAutoscaler,
    out: &mut Vec<Relation>,
) {
    let Some(target) = autoscaler.spec.as_ref().map(|spec| &spec.scale_target_ref) else {
        return;
    };
    let name = name_of(&autoscaler.metadata);
    let group = api_group(target.api_version.as_deref().unwrap_or_default());
    out.extend(
        all.iter()
            .filter(|workload| {
                let key = workload.key();
                key.group == group && key.kind == target.kind && key.name == target.name
            })
            .map(|workload| {
                relation(
                    &workload.reference(),
                    LocalObjectRef::of::<HorizontalPodAutoscaler>(name),
                    RelationKind::ScaleTarget,
                    ObjectReference::field(
                        HorizontalPodAutoscaler::KIND,
                        name,
                        "spec.scaleTargetRef".to_owned(),
                    ),
                )
            }),
    );
}

/// The workloads whose pod labels a `PodDisruptionBudget`'s selector matches. A budget without a
/// selector selects no pods, one with an empty selector every pod of the namespace.
fn budget_relations(all: &[Workload<'_>], budget: &PodDisruptionBudget, out: &mut Vec<Relation>) {
    let Some(chosen) = budget.spec.as_ref().and_then(|spec| spec.selector.as_ref()) else {
        return;
    };
    let name = name_of(&budget.metadata);
    let none = BTreeMap::new();
    out.extend(
        all.iter()
            .filter(|workload| selector::matches(chosen, pod_labels(**workload).unwrap_or(&none)))
            .map(|workload| {
                relation(
                    &workload.reference(),
                    LocalObjectRef::of::<PodDisruptionBudget>(name),
                    RelationKind::Selector,
                    ObjectReference::field(
                        PodDisruptionBudget::KIND,
                        name,
                        "spec.selector".to_owned(),
                    ),
                )
            }),
    );
}

/// The relations owner references carry, by two rules:
///
/// 1. The top of the owner chain of an object a workload uses belongs to that workload, unless the
///    top is a workload, has one below it or is a database. An External Secrets `ExternalSecret`
///    that writes the Secret a service reads goes with the service.
/// 2. An object belongs to the workloads of its nearest owner that is a workload or belongs to one,
///    such as a K8up `Restore` that a claim owns.
fn owner_relations(all: &[Workload<'_>], graph: &OwnerGraph, out: &mut Vec<Relation>) {
    let by_key: BTreeMap<ObjectKey, WorkloadRef> = all
        .iter()
        .map(|workload| (workload.key(), workload.reference()))
        .collect();
    let placed: BTreeSet<ObjectKey> = by_key.keys().map(|key| graph.root(key).clone()).collect();
    let mut nodes: BTreeMap<LocalObjectRef, Vec<&ObjectKey>> = BTreeMap::new();
    for key in graph.nodes() {
        nodes.entry(local(key)).or_default().push(key);
    }
    // An owner that is gone while another object has its name: what names it by uid says nothing
    // about that object.
    let is_replaced = |key: &ObjectKey| {
        let named = nodes.get(&local(key));
        !graph.is_read(key) && named.into_iter().flatten().any(|key| graph.is_read(key))
    };
    let mut used: BTreeMap<&ObjectKey, Vec<WorkloadRef>> = BTreeMap::new();
    for relation in out.iter() {
        let named = nodes.get(&relation.object).into_iter().flatten();
        for &key in named.filter(|key| !is_replaced(key)) {
            used.entry(key).or_default().push(relation.workload.clone());
        }
    }
    let mut found = Vec::new();
    for (&key, workloads) in &used {
        let top = graph.root(key);
        if top == key || placed.contains(top) || is_replaced(top) || graph.database(top).is_some() {
            continue;
        }
        found.extend(
            workloads
                .iter()
                .map(|workload| (workload.clone(), top, key)),
        );
    }
    for (workload, top, _) in &found {
        used.entry(top).or_default().push(workload.clone());
    }
    for key in graph.dependents() {
        if by_key.contains_key(key) {
            continue;
        }
        if let Some(workload) = graph
            .referenced_owners(key)
            .iter()
            .find_map(|owner| by_key.get(*owner))
        {
            out.push(owner_relation(workload, key, key, RelationKind::Owner));
        }
        let owners = graph.owners(key);
        if let Some(workloads) = owners.iter().find_map(|owner| used.get(*owner)) {
            out.extend(
                workloads
                    .iter()
                    .map(|workload| owner_relation(workload, key, key, RelationKind::ThroughOwner)),
            );
        }
    }
    for (workload, top, key) in &found {
        out.push(owner_relation(
            workload,
            top,
            key,
            RelationKind::ThroughOwner,
        ));
    }
}

/// `workload` to `object`, through the owner references of `named`.
fn owner_relation(
    workload: &WorkloadRef,
    object: &ObjectKey,
    named: &ObjectKey,
    how: RelationKind,
) -> Relation {
    relation(
        workload,
        local(object),
        how,
        ObjectReference::field(
            &named.kind,
            &named.name,
            "metadata.ownerReferences".to_owned(),
        ),
    )
}

fn local(key: &ObjectKey) -> LocalObjectRef {
    LocalObjectRef::new(&key.group, &key.kind, &key.name)
}

/// Whether every backend, including the default, is a Service accepted by name.
pub fn ingress_routes_only_to<'a>(
    ingress: &'a Ingress,
    mut accepts: impl FnMut(&'a str) -> bool,
) -> bool {
    let Some(spec) = &ingress.spec else {
        return false;
    };
    let paths = spec
        .rules
        .iter()
        .flatten()
        .filter_map(|rule| rule.http.as_ref())
        .flat_map(|http| &http.paths)
        .map(|path| &path.backend);
    spec.default_backend.iter().chain(paths).all(|backend| {
        backend.resource.is_none() && backend.service.as_ref().is_some_and(|s| accepts(&s.name))
    })
}

/// The Services an Ingress routes to, with the field path naming each.
#[must_use]
pub fn ingress_backends(ingress: &Ingress) -> Vec<(&str, String)> {
    let Some(spec) = ingress.spec.as_ref() else {
        return Vec::new();
    };
    let default = spec
        .default_backend
        .as_ref()
        .and_then(|backend| backend.service.as_ref())
        .map(|service| {
            (
                service.name.as_str(),
                "spec.defaultBackend.service".to_owned(),
            )
        });
    let rules = spec
        .rules
        .iter()
        .flatten()
        .enumerate()
        .flat_map(|(rule, value)| {
            value
                .http
                .iter()
                .flat_map(|http| http.paths.iter().enumerate())
                .filter_map(move |(path, entry)| {
                    entry.backend.service.as_ref().map(|service| {
                        (
                            service.name.as_str(),
                            format!("spec.rules[{rule}].http.paths[{path}].backend.service"),
                        )
                    })
                })
        });
    default.into_iter().chain(rules).collect()
}

/// The attribution of every object of the namespace, of any kind, from its [`relations`]: the
/// references between it and workloads, and the owner references that lead from it to one.
#[must_use]
pub fn attribution(snapshot: &Snapshot) -> NamespaceAttribution {
    let all = workloads(snapshot);
    let graph = OwnerGraph::new(snapshot);
    attribution_of(snapshot, &all, &relations_of(snapshot, &all, &graph))
}

/// [`attribution`] from the workloads `all` and their [`relations`].
pub(crate) fn attribution_of(
    snapshot: &Snapshot,
    all: &[Workload<'_>],
    relations: &[Relation],
) -> NamespaceAttribution {
    let mut owners: BTreeMap<&LocalObjectRef, Vec<&WorkloadRef>> = BTreeMap::new();
    for relation in relations {
        owners
            .entry(&relation.object)
            .or_default()
            .push(&relation.workload);
    }
    let objects = objects(snapshot)
        .map(|object| {
            let mut found = owners.get(&object).cloned().unwrap_or_default();
            // A workload often reaches an object more than one way; clone each owner once.
            found.sort_unstable();
            found.dedup();
            let attribution = attribute(found.into_iter().cloned().collect());
            (object, attribution)
        })
        .collect();
    NamespaceAttribution {
        objects,
        workloads: all.iter().map(|workload| workload.reference()).collect(),
    }
}

/// Every object of the snapshot other than workloads and pods, without the root CA ConfigMap
/// and machinery Secrets.
fn objects(snapshot: &Snapshot) -> impl Iterator<Item = LocalObjectRef> + '_ {
    fn named<K: Resource + Metadata<Ty = ObjectMeta>>(
        objects: &[K],
    ) -> impl Iterator<Item = LocalObjectRef> {
        objects
            .iter()
            .map(|object| LocalObjectRef::of::<K>(name_of(object.metadata())))
    }
    let config_maps = snapshot
        .config_maps
        .iter()
        .map(|object| name_of(&object.metadata))
        .filter(|name| *name != ROOT_CA_CONFIG_MAP)
        .map(LocalObjectRef::of::<ConfigMap>);
    let secrets = snapshot
        .secrets
        .iter()
        .filter(|secret| !is_machinery_secret(secret))
        .map(|object| LocalObjectRef::of::<Secret>(name_of(&object.metadata)));
    let others = snapshot.others.iter().map(|object| {
        LocalObjectRef::new(
            api_group(&object.api_version),
            &object.kind,
            name_of(&object.metadata),
        )
    });
    let owners = snapshot.owners.iter().map(|object| {
        LocalObjectRef::new(
            api_group(&object.api_version),
            &object.kind,
            name_of(&object.metadata),
        )
    });
    config_maps
        .chain(secrets)
        .chain(named(&snapshot.persistent_volume_claims))
        .chain(named(&snapshot.services))
        .chain(named(&snapshot.ingresses))
        .chain(named(&snapshot.horizontal_pod_autoscalers))
        .chain(named(&snapshot.pod_disruption_budgets))
        .chain(others)
        .chain(owners)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csi_publish_secrets_are_volume_dependencies() {
        let spec = serde_json::from_value(serde_json::json!({
            "containers": [], "volumes": [{"name":"data","csi":{
                "driver":"storage.example","nodePublishSecretRef":{"name":"publish"}
            }}]
        }))
        .unwrap();
        assert!(spec_references(&spec, "spec", None).contains(&(
            LocalObjectRef::of::<Secret>("publish"),
            RelationKind::Volume,
            "spec.volumes[name=data].csi.nodePublishSecretRef".into()
        )));
    }
}
