//! A workload's releases: the pod templates it has run, newest first, and which one runs now.
//!
//! - A **Deployment** keeps one ReplicaSet per template; the ReplicaSet's
//!   `deployment.kubernetes.io/revision` annotation numbers it, and the Deployment's own annotation
//!   names the current one [k8s-deployment-rollback].
//! - A **StatefulSet** or **DaemonSet** keeps one ControllerRevision per template, numbered by its
//!   `revision` field; its `data` is the patch that restores the template. A StatefulSet names the
//!   current one in `status.updateRevision`; for a DaemonSet it is the highest number
//!   [k8s-controllerrevision]. Their pods carry the revision in the `controller-revision-hash`
//!   label.
//!
//! Each release is named by what it changed from the release before it, when the cluster still
//! holds that one. A Deployment that returns to an earlier template reuses its ReplicaSet: the
//! ReplicaSet gets the new number and keeps the old ones in
//! `deployment.kubernetes.io/revision-history`.
//!
//! How many old releases remain is the workload's `revisionHistoryLimit` (10 by default).
//!
//! [k8s-deployment-rollback]: https://kubernetes.io/docs/concepts/workloads/controllers/deployment/#rolling-back-a-deployment
//! [k8s-controllerrevision]: https://kubernetes.io/docs/reference/kubernetes-api/workload-resources/controller-revision-v1/

use std::collections::BTreeMap;

use k8s_openapi::api::apps::v1::{ControllerRevision, ReplicaSet};
use k8s_openapi::api::core::v1::{Container, Pod, PodTemplateSpec};
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use k8s_openapi::jiff::Timestamp;
use serde::{Deserialize, Serialize};
#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
use serde_json::Value;
use zeabur_graph::Workload;
use zeabur_model::{Message, WorkloadKind, WorkloadRef};

use crate::json::{ReadError, list_at, meta_of, read_at};
use crate::release_changes::{self, Difference};

/// A namespace's `ReplicaSets` and `ControllerRevisions`, read once.
#[derive(Debug, Default)]
pub struct History {
    replica_sets: Vec<ReplicaSet>,
    revisions: Vec<ControllerRevision>,
}

impl History {
    /// What was read.
    #[must_use]
    pub const fn new(replica_sets: Vec<ReplicaSet>, revisions: Vec<ControllerRevision>) -> Self {
        Self {
            replica_sets,
            revisions,
        }
    }

    /// The releases of `workload`, newest first.
    ///
    /// # Errors
    ///
    /// When a template does not read.
    pub fn of(&self, workload: Workload<'_>, pods: &[Pod]) -> Result<Vec<Release>, ReadError> {
        let object = match workload {
            Workload::Deployment(o) => serde_json::to_value(o),
            Workload::StatefulSet(o) => serde_json::to_value(o),
            Workload::DaemonSet(o) => serde_json::to_value(o),
            Workload::CronJob(o) => serde_json::to_value(o),
            Workload::Job(o) => serde_json::to_value(o),
        }
        .unwrap_or_default();
        releases(
            &workload.reference(),
            &object,
            &self.replica_sets,
            &self.revisions,
            pods,
        )
    }
}

#[expect(
    clippy::disallowed_types,
    reason = "the pod template as the workload would hold it again"
)]
type PodTemplateJson = Value;

/// The annotation numbering a Deployment's ReplicaSets.
pub const REVISION: &str = "deployment.kubernetes.io/revision";
/// The annotation `kubectl` and people use to say why a release was made.
pub const CHANGE_CAUSE: &str = "kubernetes.io/change-cause";
/// The numbers a reused ReplicaSet had before, separated by commas.
const REVISION_HISTORY: &str = "deployment.kubernetes.io/revision-history";
/// The label a Deployment adds to each ReplicaSet's template.
const POD_TEMPLATE_HASH: &str = "pod-template-hash";
/// The label a StatefulSet or DaemonSet puts on each pod.
const REVISION_HASH: &str = "controller-revision-hash";

/// How many of a release's pods there are and how many are ready.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[cfg_attr(feature = "openapi", schema(as = WorkloadReleasePods))]
pub struct ReleasePods {
    /// Ready.
    pub ready: i32,
    /// All.
    pub total: i32,
}

/// One pod template a workload has run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "openapi", schema(as = WorkloadRelease))]
pub struct Release {
    /// Its number; higher is newer.
    pub revision: i64,
    /// The ReplicaSet or ControllerRevision that holds it.
    pub name: String,
    /// The images of its containers, in order.
    pub images: Vec<String>,
    /// It ran the placeholder image of a service that was not built yet, so there is nothing to go
    /// back to.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub placeholder: bool,
    /// When its template was first used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_at: Option<Timestamp>,
    /// Why it was made, from `kubernetes.io/change-cause`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change_cause: Option<String>,
    /// What it changed from the release before it, the most telling first:
    /// `release.changed.<first|image|variables|…>`. Absent when the cluster no longer holds that
    /// release, so the change is not known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed: Option<Vec<Message>>,
    /// The settings it has differently from the release that runs now.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub differences: Vec<Difference>,
    /// The numbers it had before it was used again. `createdAt` is not the time it was last put in
    /// use then.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub earlier_revisions: Vec<i64>,
    /// It is the template the workload runs now.
    pub current: bool,
    /// Its pods.
    pub pods: ReleasePods,
    /// The pod template, as the workload would hold it again after a rollback.
    #[cfg_attr(feature = "openapi", schema(value_type = Object))]
    pub template: PodTemplateJson,
    /// `template` as YAML, written as the object's YAML view writes it.
    #[serde(default)]
    #[cfg_attr(feature = "openapi", schema(required = true))]
    pub template_yaml: String,
}

impl Release {
    /// Only the current release can roll back. Skip placeholders in the newest-first history.
    #[must_use]
    pub fn rollback_target<'a>(&self, releases: &'a [Self]) -> Option<&'a Self> {
        if !self.current {
            return None;
        }
        releases
            .iter()
            .find(|r| r.revision < self.revision && !r.current && !r.placeholder)
    }
}

fn is_controlled_by(meta: &ObjectMeta, workload: &WorkloadRef, uid: Option<&str>) -> bool {
    zeabur_graph::controller_of(meta).is_some_and(|o| {
        WorkloadKind::of_owner(o) == Some(workload.kind)
            && o.name == workload.name
            && Some(o.uid.as_str()) == uid
    })
}

#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
fn images(template: &Value) -> Result<Vec<String>, ReadError> {
    Ok(list_at::<Container>(template, "/spec/containers")?
        .into_iter()
        .filter_map(|c| c.image)
        .collect())
}

/// The images of the containers and init containers that `before` and `after` both have and that
/// differ, old and new. A container is known by its name: its place in the list can change
/// without its image.
///
/// # Errors
///
/// When a template's containers do not read.
pub fn images_replaced(
    before: &Release,
    after: &Release,
) -> Result<Vec<(String, String)>, ReadError> {
    let mut replaced = Vec::new();
    for list in ["/spec/containers", "/spec/initContainers"] {
        let old = list_at::<Container>(&before.template, list)?;
        let new = list_at::<Container>(&after.template, list)?;
        replaced.extend(
            new.into_iter()
                .filter_map(|new| {
                    let old = old.iter().find(|old| old.name == new.name)?;
                    Some((old.image.clone()?, new.image?))
                })
                .filter(|(old, new)| old != new),
        );
    }
    Ok(replaced)
}

fn annotation(meta: &ObjectMeta, name: &str) -> Option<String> {
    meta.annotations.as_ref()?.get(name).cloned()
}

fn created(meta: &ObjectMeta) -> Option<Timestamp> {
    meta.creation_timestamp.as_ref().map(|t| t.0)
}

/// The releases of `workload`, newest first.
///
/// `object` is the workload as JSON; `replica_sets`, `revisions` and `pods` are those of its
/// namespace (only the ones it controls are used). Jobs and CronJobs have no releases.
///
/// # Errors
///
/// When the workload or a template's containers do not read.
#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
pub fn releases(
    workload: &WorkloadRef,
    object: &Value,
    replica_sets: &[ReplicaSet],
    revisions: &[ControllerRevision],
    pods: &[Pod],
) -> Result<Vec<Release>, ReadError> {
    let mut out = match workload.kind {
        WorkloadKind::Deployment => deployment_releases(workload, object, replica_sets)?,
        WorkloadKind::StatefulSet | WorkloadKind::DaemonSet => {
            revision_releases(workload, object, revisions, pods)?
        }
        WorkloadKind::Job | WorkloadKind::CronJob => Vec::new(),
    };
    out.sort_by_key(|r| std::cmp::Reverse(r.revision));
    describe(&mut out)?;
    Ok(out)
}

/// Says what each release changed, and how it differs from the current one.
fn describe(releases: &mut [Release]) -> Result<(), ReadError> {
    let templates = releases
        .iter()
        .map(|r| read_at::<PodTemplateSpec>(&r.template, "").map(Option::unwrap_or_default))
        .collect::<Result<Vec<_>, _>>()?;
    let current = releases
        .iter()
        .zip(&templates)
        .find_map(|(release, template)| release.current.then_some(template));
    let by_number: BTreeMap<i64, &PodTemplateSpec> = releases
        .iter()
        .zip(&templates)
        .flat_map(|(release, template)| {
            std::iter::once(release.revision)
                .chain(release.earlier_revisions.iter().copied())
                .map(move |number| (number, template))
        })
        .collect();
    for (release, template) in releases.iter_mut().zip(&templates) {
        release.placeholder = template
            .spec
            .iter()
            .flat_map(|spec| {
                spec.containers
                    .iter()
                    .chain(spec.init_containers.iter().flatten())
            })
            .filter_map(|container| container.image.as_deref())
            .any(zeabur_graph::builds::is_placeholder);
        release.changed = if release.revision == 1 {
            Some(release_changes::first())
        } else {
            by_number
                .get(&(release.revision - 1))
                .map(|before| release_changes::sentences(before, template))
        };
        if let Some(current) = current {
            release.differences = release_changes::differences(template, current);
        }
    }
    Ok(())
}

#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
fn deployment_releases(
    workload: &WorkloadRef,
    object: &Value,
    replica_sets: &[ReplicaSet],
) -> Result<Vec<Release>, ReadError> {
    let meta = meta_of(object)?;
    let current = annotation(&meta, REVISION).and_then(|r| r.parse::<i64>().ok());
    replica_sets
        .iter()
        .filter(|rs| is_controlled_by(&rs.metadata, workload, meta.uid.as_deref()))
        .filter_map(|rs| {
            let revision = annotation(&rs.metadata, REVISION)?.parse::<i64>().ok()?;
            let mut template = serde_json::to_value(rs.spec.as_ref()?.template.as_ref()?).ok()?;
            if let Some(labels) = template
                .pointer_mut("/metadata/labels")
                .and_then(Value::as_object_mut)
            {
                labels.remove(POD_TEMPLATE_HASH);
            }
            let images = match images(&template) {
                Ok(images) => images,
                Err(e) => return Some(Err(e)),
            };
            let status = rs.status.as_ref();
            Some(Ok(Release {
                revision,
                name: rs.metadata.name.clone().unwrap_or_default(),
                placeholder: false,
                images,
                created_at: created(&rs.metadata),
                change_cause: annotation(&rs.metadata, CHANGE_CAUSE),
                changed: None,
                differences: Vec::new(),
                earlier_revisions: annotation(&rs.metadata, REVISION_HISTORY)
                    .iter()
                    .flat_map(|list| list.split(','))
                    .filter_map(|n| n.trim().parse().ok())
                    .collect(),
                current: current == Some(revision),
                pods: ReleasePods {
                    ready: status.and_then(|s| s.ready_replicas).unwrap_or(0),
                    total: status.map_or(0, |s| s.replicas),
                },
                template_yaml: zeabur_graph::manifest::to_yaml(&template).unwrap_or_default(),
                template,
            }))
        })
        .collect()
}

#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
fn revision_releases(
    workload: &WorkloadRef,
    object: &Value,
    revisions: &[ControllerRevision],
    pods: &[Pod],
) -> Result<Vec<Release>, ReadError> {
    let uid = meta_of(object)?.uid;
    let owned: Vec<&ControllerRevision> = revisions
        .iter()
        .filter(|r| is_controlled_by(&r.metadata, workload, uid.as_deref()))
        .collect();
    let newest = owned.iter().map(|r| r.revision).max();
    let update = read_at::<String>(object, "/status/updateRevision")?;
    let update = update.as_deref();
    owned
        .into_iter()
        .filter_map(|r| {
            let name = r.metadata.name.clone().unwrap_or_default();
            let mut template = r.data.as_ref()?.0.pointer("/spec/template")?.clone();
            if let Some(map) = template.as_object_mut() {
                map.remove("$patch");
            }
            let mine: Vec<&Pod> = pods
                .iter()
                .filter(|p| is_controlled_by(&p.metadata, workload, uid.as_deref()))
                .filter(|p| {
                    p.metadata
                        .labels
                        .as_ref()
                        .and_then(|l| l.get(REVISION_HASH))
                        .is_some_and(|hash| {
                            *hash == name
                                || name
                                    .strip_suffix(hash.as_str())
                                    .is_some_and(|rest| rest.ends_with('-'))
                        })
                })
                .collect();
            let ready = mine
                .iter()
                .filter(|p| {
                    p.status
                        .as_ref()
                        .and_then(|s| s.conditions.as_ref())
                        .is_some_and(|c| c.iter().any(|c| c.type_ == "Ready" && c.status == "True"))
                })
                .count();
            let current = update.map_or_else(|| newest == Some(r.revision), |u| u == name);
            let images = match images(&template) {
                Ok(images) => images,
                Err(e) => return Some(Err(e)),
            };
            Some(Ok(Release {
                revision: r.revision,
                placeholder: false,
                images,
                created_at: created(&r.metadata),
                change_cause: annotation(&r.metadata, CHANGE_CAUSE),
                changed: None,
                differences: Vec::new(),
                earlier_revisions: Vec::new(),
                current,
                pods: ReleasePods {
                    ready: i32::try_from(ready).unwrap_or(i32::MAX),
                    total: i32::try_from(mine.len()).unwrap_or(i32::MAX),
                },
                name,
                template_yaml: zeabur_graph::manifest::to_yaml(&template).unwrap_or_default(),
                template,
            }))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use serde_json::{from_value, json};

    use super::*;

    #[test]
    fn a_release_is_compared_with_the_one_that_had_the_number_before_it() {
        let rs = |n: i64, had: &str, image: &str| -> ReplicaSet {
            from_value(json!({
                "metadata": {"name": format!("web-{n}"), "ownerReferences": owner("Deployment", "web"),
                             "annotations": {REVISION: n.to_string(), REVISION_HISTORY: had}},
                "spec": {"selector": {}, "template": {"spec": {"containers": [
                    {"name": "app", "image": image}]}}}
            }))
            .unwrap()
        };
        // Release 5 returned to the template of release 3, so 4 followed 5's ReplicaSet.
        let sets = [rs(5, "3", "web:1"), rs(4, "", "web:2"), rs(2, "", "web:0")];
        let web = WorkloadRef {
            kind: WorkloadKind::Deployment,
            name: "web".to_owned(),
        };
        let object =
            json!({"metadata": {"name": "web", "uid": "u", "annotations": {REVISION: "5"}}});
        let list = releases(&web, &object, &sets, &[], &[]).unwrap();
        let changed = |r: &Release| r.changed.as_ref().map(|m| m[0].key.clone());
        assert_eq!(changed(&list[0]).as_deref(), Some("release.changed.image"));
        assert_eq!(changed(&list[1]).as_deref(), Some("release.changed.image"));
        assert_eq!(changed(&list[2]), None, "release 1 is gone");
        assert_eq!(list[1].differences[0].this.as_deref(), Some("web:2"));
        assert_eq!(list[1].differences[0].current.as_deref(), Some("web:1"));
        assert_eq!(list[0].differences, []);
    }

    fn owner(kind: &str, name: &str) -> Value {
        json!([{"apiVersion": "apps/v1", "kind": kind, "name": name, "uid": "u", "controller": true}])
    }

    #[test]
    fn a_replica_set_of_a_deployment_of_another_group_is_no_release() {
        let set = |api_version: &str| {
            let mut owners = owner("Deployment", "web");
            owners[0]["apiVersion"] = json!(api_version);
            from_value(json!({"metadata": {"name": "web-1", "ownerReferences": owners}})).unwrap()
        };
        let web = WorkloadRef {
            kind: WorkloadKind::Deployment,
            name: "web".to_owned(),
        };
        let meta: ReplicaSet = set("apps/v1");
        assert!(is_controlled_by(&meta.metadata, &web, Some("u")));
        let meta: ReplicaSet = set("example.com/v1");
        assert!(!is_controlled_by(&meta.metadata, &web, Some("u")));
    }

    #[test]
    fn rollback_skips_a_release_with_a_placeholder_in_another_container() {
        let web = WorkloadRef {
            kind: WorkloadKind::Deployment,
            name: "web".to_owned(),
        };
        let rs = |revision: i64, sidecar: &str| -> ReplicaSet {
            from_value(json!({
                "metadata": {"name": format!("web-{revision}"), "ownerReferences": owner("Deployment", "web"),
                    "annotations": {REVISION: revision.to_string()}},
                "spec": {"selector": {}, "template": {"spec": {"containers": [
                    {"name": "app", "image": format!("web:{revision}")},
                    {"name": "proxy", "image": sidecar}]}}}
            })).unwrap()
        };
        let deployment =
            json!({"metadata": {"name": "web", "uid": "u", "annotations": {REVISION: "3"}}});
        let sets = [rs(1, "proxy:1"), rs(2, "proxy:pending"), rs(3, "proxy:3")];
        let history = releases(&web, &deployment, &sets, &[], &[]).unwrap();
        assert_eq!(history[0].rollback_target(&history).unwrap().revision, 1);
    }

    #[test]
    fn a_deployment_numbers_its_replica_sets_and_names_the_current_one() {
        let deployment =
            json!({"metadata": {"name": "web", "uid": "u", "annotations": {REVISION: "3"}}});
        let rs = |n: i64, image: &str, ready: i32| -> ReplicaSet {
            from_value(json!({
                "metadata": {"name": format!("web-{n}"), "ownerReferences": owner("Deployment", "web"),
                             "annotations": {REVISION: n.to_string(), CHANGE_CAUSE: format!("image {image}")}},
                "spec": {"selector": {}, "template": {"metadata": {"labels": {"app": "web", POD_TEMPLATE_HASH: "abc"}},
                         "spec": {"containers": [{"name": "app", "image": image}]}}},
                "status": {"replicas": ready, "readyReplicas": ready}
            }))
            .unwrap()
        };
        let other: ReplicaSet = from_value(json!({
            "metadata": {"name": "api-1", "ownerReferences": owner("Deployment", "api"), "annotations": {REVISION: "9"}},
            "spec": {"selector": {}, "template": {}}
        }))
        .unwrap();
        let list = releases(
            &WorkloadRef {
                kind: WorkloadKind::Deployment,
                name: "web".to_owned(),
            },
            &deployment,
            &[rs(2, "web:2", 0), rs(3, "web:3", 2), other],
            &[],
            &[],
        )
        .unwrap();
        assert_eq!(list.iter().map(|r| r.revision).collect::<Vec<_>>(), [3, 2]);
        assert!(list[0].current && !list[1].current);
        assert_eq!(list[0].images, ["web:3"]);
        assert_eq!(list[0].pods, ReleasePods { ready: 2, total: 2 });
        assert_eq!(list[1].change_cause.as_deref(), Some("image web:2"));
        assert_eq!(
            list[1].template["metadata"]["labels"],
            json!({"app": "web"}),
            "no pod-template-hash"
        );
    }

    #[test]
    fn a_recreated_deployment_cannot_roll_back_to_its_predecessors_replica_set() {
        let web = WorkloadRef {
            kind: WorkloadKind::Deployment,
            name: "web".to_owned(),
        };
        let sets = [from_value(json!({
            "metadata": {"name": "web-old", "annotations": {REVISION: "1"}, "ownerReferences": [
                {"apiVersion": "apps/v1", "kind": "Deployment", "name": "web", "uid": "old", "controller": true},
                {"apiVersion": "apps/v1", "kind": "Deployment", "name": "web", "uid": "new"}
            ]},
            "spec": {"selector": {}, "template": {}}
        })).unwrap()];
        for meta in [json!({"name": "web", "uid": "new"}), json!({"name": "web"})] {
            let object = json!({"metadata": meta});
            assert_eq!(
                releases(&web, &object, &sets, &[], &[]).unwrap(),
                Vec::new()
            );
        }
    }

    #[test]
    fn a_stateful_set_reads_controller_revisions_and_counts_their_pods() {
        let set =
            json!({"metadata": {"name": "db", "uid": "u"}, "status": {"updateRevision": "db-bbb"}});
        let revision = |name: &str, n: i64, image: &str| -> ControllerRevision {
            from_value(json!({
                "metadata": {"name": name, "ownerReferences": owner("StatefulSet", "db")},
                "revision": n,
                "data": {"spec": {"template": {"$patch": "replace", "metadata": {"labels": {"app": "db"}},
                         "spec": {"containers": [{"name": "db", "image": image}]}}}}
            }))
            .unwrap()
        };
        let pod = |name: &str, hash: &str, ready: &str| -> Pod {
            from_value(json!({
                "metadata": {"name": name, "ownerReferences": owner("StatefulSet", "db"),
                             "labels": {REVISION_HASH: hash}},
                "status": {"conditions": [{"type": "Ready", "status": ready}]}
            }))
            .unwrap()
        };
        let of_another = json!([{"apiVersion": "apps/v1", "kind": "StatefulSet", "name": "db",
            "uid": "old", "controller": true}]);
        let mut old = revision("db-old", 3, "pg:14");
        old.metadata.owner_references = from_value(of_another.clone()).unwrap();
        let mut stale = pod("db-2", "db-bbb", "False");
        stale.metadata.owner_references = from_value(of_another).unwrap();
        let list = releases(
            &WorkloadRef {
                kind: WorkloadKind::StatefulSet,
                name: "db".to_owned(),
            },
            &set,
            &[],
            &[
                revision("db-aaa", 1, "pg:15"),
                revision("db-bbb", 2, "pg:16"),
                old,
            ],
            &[
                pod("db-0", "db-bbb", "True"),
                pod("db-1", "db-aaa", "False"),
                stale,
            ],
        )
        .unwrap();
        assert_eq!(list[0].name, "db-bbb");
        assert!(list[0].current);
        assert_eq!(list[0].pods, ReleasePods { ready: 1, total: 1 });
        assert_eq!(list[1].pods, ReleasePods { ready: 0, total: 1 });
        assert!(list[1].template.get("$patch").is_none());
    }
}
