//! What ties an object to a workload or a live pod, read from the fields of the snapshot's
//! objects.
//!
//! - **Relations** ([`crate::relations`]): what a workload's pod template names (`env`, `envFrom`,
//!   volumes, projected volume sources, `imagePullSecrets`), what selects its pod labels, what
//!   routes or scales to it, the claims its claim templates made, and what owner references tie to
//!   it.
//! - **Pod uses** ([`PodUse`]): what a live pod's own spec names and the Services that select its
//!   labels, with where its controller chain leads. A pod made on its own has no template, and an
//!   old pod of a rollout can still use what the template no longer names.
//!
//! Each piece names the field it was read from. A connection read from a variable's value
//! ([`crate::connections()`]) is not evidence of use: [`Evidence`] has no place for one.

use k8s_openapi::api::core::v1::{PersistentVolumeClaim, PodSpec, Service as KubeService};
use zeabur_model::{LocalObjectRef, ObjectReference, Relation, RelationKind, WorkloadRef};

use crate::attribution::{relations_of, selects, spec_references};
use crate::ownership::OwnerGraph;
use crate::pods::{Chain, Controllers};
use crate::snapshot::{Snapshot, name_of};
use crate::workload::workloads;

/// The relations and pod uses of one snapshot ([`evidence`]).
#[derive(Debug, Clone)]
pub struct Evidence {
    relations: Vec<Relation>,
    pods: Vec<PodUse>,
}

/// An object a live pod uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PodUse {
    /// The pod.
    pub pod: String,
    /// Where the pod's controller chain leads.
    pub controller: Controller,
    /// The object it uses.
    pub object: LocalObjectRef,
    /// How it uses it: as a template would ([`RelationKind::EnvReference`],
    /// [`RelationKind::EnvImport`], [`RelationKind::Volume`], [`RelationKind::ImagePullSecret`]),
    /// or [`RelationKind::Selector`] for a Service that selects its labels.
    pub kind: RelationKind,
    /// The field the use is read from: in the pod, or a Service's `spec.selector`.
    pub origin: ObjectReference,
}

/// Where a pod's controller `ownerReference` chain leads ([`crate::pods_of`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Controller {
    /// To this workload, by uid.
    Workload(WorkloadRef),
    /// To no workload: the pod has no controller, or a controller of another kind.
    NoWorkload,
    /// To a workload of this uid that the snapshot does not hold: deleted, or made again with a
    /// new uid.
    Absent(String),
    /// To a ReplicaSet or Job that the snapshot does not hold. The visibility is partial.
    Unresolved,
}

/// The [`Evidence`] of `snapshot`.
#[must_use]
pub fn evidence(snapshot: &Snapshot) -> Evidence {
    let all = workloads(snapshot);
    let relations = relations_of(snapshot, &all, &OwnerGraph::new(snapshot));
    let controllers = Controllers::new(snapshot);
    let mut pods = Vec::new();
    for pod in &snapshot.pods {
        let name = name_of(&pod.metadata);
        let controller = match controllers.chain(&pod.metadata) {
            Chain::Workload(kind, uid) => all
                .iter()
                .find(|w| w.kind() == kind && w.meta().uid.as_deref() == Some(uid))
                .map_or_else(
                    || Controller::Absent(uid.to_owned()),
                    |w| Controller::Workload(w.reference()),
                ),
            Chain::Other => Controller::NoWorkload,
            Chain::Unread => Controller::Unresolved,
        };
        let labels = pod.metadata.labels.as_ref();
        let declared = pod
            .spec
            .as_ref()
            .map_or_else(Vec::new, |spec| {
                let mut references = spec_references(spec, "spec", None);
                references.extend(ephemeral_claims(name, spec));
                references
            })
            .into_iter()
            .map(|(object, kind, path)| (object, kind, ObjectReference::field("Pod", name, path)));
        let selected = snapshot
            .services
            .iter()
            .filter(|service| {
                service
                    .spec
                    .as_ref()
                    .and_then(|spec| spec.selector.as_ref())
                    .is_some_and(|selector| selects(selector, labels))
            })
            .map(|service| {
                let service = name_of(&service.metadata);
                (
                    LocalObjectRef::of::<KubeService>(service),
                    RelationKind::Selector,
                    ObjectReference::field("Service", service, "spec.selector".to_owned()),
                )
            });
        pods.extend(
            declared
                .chain(selected)
                .map(|(object, kind, origin)| PodUse {
                    pod: name.to_owned(),
                    controller: controller.clone(),
                    object,
                    kind,
                    origin,
                }),
        );
    }
    Evidence { relations, pods }
}

/// The claims Kubernetes makes for the generic ephemeral volumes of pod `pod`, named
/// `<pod>-<volume>` [k8s-ephemeral].
///
/// [k8s-ephemeral]: https://kubernetes.io/docs/concepts/storage/ephemeral-volumes/#persistentvolumeclaim-naming
fn ephemeral_claims(
    pod: &str,
    spec: &PodSpec,
) -> impl Iterator<Item = (LocalObjectRef, RelationKind, String)> {
    spec.volumes
        .iter()
        .flatten()
        .filter(|volume| volume.ephemeral.is_some())
        .map(move |volume| {
            (
                LocalObjectRef::of::<PersistentVolumeClaim>(&format!("{pod}-{}", volume.name)),
                RelationKind::Volume,
                format!("spec.volumes[name={}].ephemeral", volume.name),
            )
        })
}

impl Evidence {
    /// Every relation, sorted, without duplicates.
    #[must_use]
    pub fn relations(&self) -> &[Relation] {
        &self.relations
    }

    /// Every use by a live pod, by pod.
    #[must_use]
    pub fn pods(&self) -> &[PodUse] {
        &self.pods
    }

    /// The relations to `object`.
    pub fn relations_to<'a>(
        &'a self,
        object: &'a LocalObjectRef,
    ) -> impl Iterator<Item = &'a Relation> {
        self.relations.iter().filter(move |r| &r.object == object)
    }

    /// The uses of `object` by live pods.
    pub fn pods_using<'a>(
        &'a self,
        object: &'a LocalObjectRef,
    ) -> impl Iterator<Item = &'a PodUse> {
        self.pods.iter().filter(move |u| &u.object == object)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_pod_use_names_the_field_it_is_read_from() {
        let mut snapshot = Snapshot {
            namespace: "shop".to_owned(),
            ..Snapshot::default()
        };
        for object in [
            json!({"apiVersion": "v1", "kind": "Service", "metadata": {"name": "web"},
                "spec": {"selector": {"app": "web"}}}),
            json!({"apiVersion": "v1", "kind": "Pod",
                "metadata": {"name": "debug", "labels": {"app": "web"}},
                "spec": {
                    "containers": [{"name": "app", "image": "app:1",
                        "envFrom": [{"secretRef": {"name": "credentials"}}]}],
                    "volumes": [{"name": "config", "projected": {"sources": [
                        {"configMap": {"name": "flags"}}]}}]}}),
        ] {
            assert!(snapshot.insert(object).unwrap());
        }
        let found = evidence(&snapshot);
        let uses: Vec<(&str, &str, Option<&str>)> = found
            .pods()
            .iter()
            .map(|u| {
                assert_eq!(u.controller, Controller::NoWorkload);
                (
                    u.object.name.as_str(),
                    u.origin.kind.as_str(),
                    u.origin.field_path.as_deref(),
                )
            })
            .collect();
        assert_eq!(
            uses,
            [
                (
                    "credentials",
                    "Pod",
                    Some("spec.containers[name=app].envFrom[0].secretRef")
                ),
                (
                    "flags",
                    "Pod",
                    Some("spec.volumes[name=config].projected.sources[0].configMap")
                ),
                ("web", "Service", Some("spec.selector")),
            ]
        );
    }
}
