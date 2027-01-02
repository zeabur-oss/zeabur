//! Field ownership from `managedFields` [k8s-ssa-fields], and the tools that reapply what they
//! own.
//!
//! An update takes each field it changes from the managers that owned it [k8s-ssa-update]. The
//! plan compares the `managedFields` of the object as read with those of the dry run's answer
//! ([`taken`]), so the server says which manager loses which field: list entries by their keys,
//! defaults and fields that webhooks set included.
//!
//! In `fieldsV1`, `f:<name>` is a field, `k:<json>` the entry of a keyed list, `v:<json>` the
//! entry of a set, `i:<n>` an entry by position, and `.` the node itself.
//!
//! [k8s-ssa-fields]: https://kubernetes.io/docs/reference/using-api/server-side-apply/#field-management
//! [k8s-ssa-update]: https://kubernetes.io/docs/reference/using-api/server-side-apply/#apply-and-update

use std::collections::BTreeMap;

use k8s_openapi::apimachinery::pkg::apis::meta::v1::ManagedFieldsEntry;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use zeabur_graph::fields::{Fields, FieldsError, shown};
use zeabur_model::adapters::provenance::Tool;
use zeabur_model::kernel::names::{CATALOG_FIELD_MANAGER, FIELD_MANAGER, SETTINGS_FIELD_MANAGER};

use crate::change::FieldOwners;

/// A tool that writes a field again from its own source, so a change by hand comes back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, ToSchema)]
pub enum Reapplier {
    /// Helm.
    Helm,
    /// Argo CD.
    #[serde(rename = "Argo CD")]
    ArgoCd,
    /// Flux.
    Flux,
    /// `kubectl apply`, run again by hand or by a script.
    #[serde(rename = "kubectl")]
    Kubectl,
}

/// The tool behind a manager that writes what it owns again.
///
/// - Helm 3 writes as `helm` [helm-manager]; Flux's helm-controller and kustomize-controller as
///   `helm-controller` and `kustomize-controller` [flux-ssa]; Argo CD as `argocd-controller`
///   (server-side apply) or `argocd-application-controller` [argocd-ssa].
/// - `kubectl apply` writes as `kubectl-client-side-apply`, or as `kubectl` with `--server-side`
///   [kubectl-ssa].
///
/// [helm-manager]: https://github.com/helm/helm/blob/main/pkg/kube/client.go
/// [flux-ssa]: https://fluxcd.io/flux/components/kustomize/kustomizations/#server-side-apply
/// [argocd-ssa]: https://argo-cd.readthedocs.io/en/stable/user-guide/sync-options/#server-side-apply
/// [kubectl-ssa]: https://kubernetes.io/docs/reference/using-api/server-side-apply/#managers
#[must_use]
pub fn reapplier(manager: &str) -> Option<Reapplier> {
    match manager {
        "helm" => Some(Reapplier::Helm),
        "kustomize-controller" | "helm-controller" => Some(Reapplier::Flux),
        "kubectl" | "kubectl-client-side-apply" => Some(Reapplier::Kubectl),
        _ if manager.starts_with("argocd") => Some(Reapplier::ArgoCd),
        _ => None,
    }
}

/// The deployment tool behind a manager that reapplies what it owns on its next sync or upgrade.
///
/// Zeabur never takes one of its fields over. `kubectl apply` is no such tool: it runs again only
/// when someone runs it.
#[must_use]
pub fn reapplying_tool(manager: &str) -> Option<Tool> {
    match reapplier(manager)? {
        Reapplier::Helm => Some(Tool::Helm),
        Reapplier::ArgoCd => Some(Tool::ArgoCd),
        Reapplier::Flux => Some(Tool::Flux),
        Reapplier::Kubectl => None,
    }
}

/// The fields of `owned` that `kept` does not have, dotted from `at`. A list entry or another node
/// that is gone with its `.` counts once, not field by field.
fn lost(owned: &Fields, kept: Option<&Fields>, at: &str, out: &mut Vec<String>) {
    for (token, child) in owned.children() {
        let next = kept.and_then(|k| k.child(token));
        if token == "." {
            if next.is_none() {
                out.push(at.to_owned());
            }
            continue;
        }
        let here = shown(at, token);
        match next {
            None if child.is_leaf() || child.child(".").is_some() => out.push(here),
            // A field the answer owns whole, as when its schema became atomic.
            Some(now) if child.is_leaf() || now.is_leaf() => {}
            _ => lost(child, next, &here, out),
        }
    }
}

/// The manager kube-apiserver merges the oldest update entries into, one entry per `apiVersion`,
/// once an object has more than ten [k8s-cap-managers].
///
/// [k8s-cap-managers]: https://github.com/kubernetes/kubernetes/blob/master/staging/src/k8s.io/apimachinery/pkg/util/managedfields/internal/capmanagers.go
const ANCIENT_CHANGES: &str = "ancient-changes";

/// One `managedFields` entry as kube-apiserver tells entries apart [k8s-manager-id]: manager,
/// operation, subresource and `apiVersion`.
///
/// [k8s-manager-id]: https://github.com/kubernetes/kubernetes/blob/master/staging/src/k8s.io/apimachinery/pkg/util/managedfields/internal/managedfields.go
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Entry<'a> {
    manager: &'a str,
    operation: &'a str,
    subresource: &'a str,
    version: &'a str,
}

/// The fields of `entries`, by entry.
fn by_entry(entries: &[ManagedFieldsEntry]) -> Result<BTreeMap<Entry<'_>, Fields>, FieldsError> {
    let mut out: BTreeMap<Entry<'_>, Fields> = BTreeMap::new();
    for entry in entries {
        if let Some(manager) = entry.manager.as_deref() {
            let id = Entry {
                manager,
                operation: entry.operation.as_deref().unwrap_or_default(),
                subresource: entry.subresource.as_deref().unwrap_or_default(),
                version: entry.api_version.as_deref().unwrap_or_default(),
            };
            out.entry(id).or_default().merge(Fields::of(entry)?);
        }
    }
    Ok(out)
}

/// The `apiVersion`s of the entries of `read` that are gone from `answer`: the versions to ask
/// discovery about before [`taken`].
///
/// # Errors
///
/// When the fields of an entry do not read.
pub fn gone_versions(
    read: &[ManagedFieldsEntry],
    answer: &[ManagedFieldsEntry],
) -> Result<Vec<String>, FieldsError> {
    let kept = by_entry(answer)?;
    let mut versions: Vec<String> = by_entry(read)?
        .into_keys()
        .filter(|id| !kept.contains_key(id))
        .map(|id| id.version.to_owned())
        .collect();
    versions.sort();
    versions.dedup();
    Ok(versions)
}

/// The fields a write takes from their managers, one entry per field.
///
/// A field is taken when an entry owns it in `read`, the `managedFields` of the object as read,
/// and no longer owns it in `answer`, those of the write's answer. Managers are sorted. Zeabur's
/// own entries do not count: a write that removes what Zeabur set takes nothing from anyone.
///
/// An update compares the objects in the `apiVersion` of each other entry and keeps that version
/// [smd-update], so the two tries of one entry are always in the same version. An entry that is
/// gone from the answer:
///
/// - Lost each field the write took, and then the server dropped it as empty.
/// - Or the server merged it into `ancient-changes` of its version [k8s-cap-managers]. What that
///   entry holds was not taken: a write takes a field from every entry before the merge.
/// - Or its version is in `unserved`, the versions discovery no longer serves the object at, and
///   the server dropped it [smd-update]. It counts as dropped, not taken.
///
/// [smd-update]: https://github.com/kubernetes-sigs/structured-merge-diff/blob/master/merge/update.go
/// [k8s-cap-managers]: https://github.com/kubernetes/kubernetes/blob/master/staging/src/k8s.io/apimachinery/pkg/util/managedfields/internal/capmanagers.go
///
/// # Errors
///
/// When the fields of an entry do not read.
pub fn taken(
    read: &[ManagedFieldsEntry],
    answer: &[ManagedFieldsEntry],
    unserved: &[String],
) -> Result<Vec<FieldOwners>, FieldsError> {
    let kept = by_entry(answer)?;
    let mut fields: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (id, owned) in by_entry(read)? {
        if matches!(
            id.manager,
            FIELD_MANAGER | CATALOG_FIELD_MANAGER | SETTINGS_FIELD_MANAGER
        ) {
            continue;
        }
        let now = match kept.get(&id) {
            Some(now) => Some(now),
            None if unserved.iter().any(|v| v == id.version) => continue,
            None => kept
                .iter()
                .find(|(k, _)| k.manager == ANCIENT_CHANGES && k.version == id.version)
                .map(|(_, fields)| fields),
        };
        let mut gone = Vec::new();
        lost(&owned, now, "", &mut gone);
        for path in gone {
            let managers = fields.entry(path).or_default();
            if !managers.iter().any(|m| m == id.manager) {
                managers.push(id.manager.to_owned());
            }
        }
    }
    Ok(fields
        .into_iter()
        .map(|(path, managers)| {
            let mut reappliers: Vec<_> = managers.iter().filter_map(|m| reapplier(m)).collect();
            reappliers.sort();
            reappliers.dedup();
            FieldOwners {
                path,
                managers,
                reappliers,
            }
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use k8s_openapi::apimachinery::pkg::apis::meta::v1::FieldsV1;
    use serde_json::json;

    use super::*;

    const V1: &str = "apps/v1";

    fn entry(manager: &str, fields: serde_json::Value) -> ManagedFieldsEntry {
        ManagedFieldsEntry {
            manager: Some(manager.to_owned()),
            operation: Some("Update".to_owned()),
            fields_type: Some("FieldsV1".to_owned()),
            fields_v1: Some(FieldsV1(fields)),
            api_version: Some(V1.to_owned()),
            ..ManagedFieldsEntry::default()
        }
    }

    #[test]
    fn tools_that_reapply_are_known_by_their_manager() {
        assert_eq!(reapplying_tool("argocd-controller"), Some(Tool::ArgoCd));
        assert_eq!(reapplying_tool("kubectl-client-side-apply"), None);
        assert_eq!(
            reapplier("kubectl-client-side-apply"),
            Some(Reapplier::Kubectl)
        );
        assert_eq!(reapplier("kubectl-edit"), None);
    }

    /// Given an entry whose list key does not parse, the fields it loses cannot be told, so
    /// the write is an error rather than one that takes nothing.
    #[test]
    fn an_entry_whose_key_does_not_parse_is_an_error_not_nothing_taken() {
        let read = [entry("helm", json!({"f:spec": {"k:{\"name\":": {}}}))];
        let answer = [entry("zeabur", json!({"f:spec": {}}))];
        let error = taken(&read, &answer, &[]).unwrap_err();
        assert_eq!(error.token, r#"k:{"name":"#);
    }

    /// Given a port Helm owns by its number and its defaulted protocol, when the answer moves
    /// its `name` to Zeabur, then Helm loses that field and keeps the rest.
    #[test]
    fn a_field_the_answer_moves_is_taken_from_its_manager() {
        let port = r#"k:{"containerPort":80,"protocol":"TCP"}"#;
        let read = [entry(
            "helm",
            json!({"f:spec": {"f:ports": {".": {}, (port): {".": {}, "f:name": {}, "f:protocol": {}}}}}),
        )];
        let answer = [
            entry(
                "helm",
                json!({"f:spec": {"f:ports": {".": {}, (port): {".": {}, "f:protocol": {}}}}}),
            ),
            entry(
                "zeabur",
                json!({"f:spec": {"f:ports": {(port): {"f:name": {}}}}}),
            ),
        ];
        let taken = taken(&read, &answer, &[]).unwrap();
        assert_eq!(
            taken,
            [FieldOwners {
                path: "spec.ports[containerPort=80,protocol=TCP].name".to_owned(),
                managers: vec!["helm".to_owned()],
                reappliers: vec![Reapplier::Helm],
            }]
        );
    }

    /// Given a manager whose every field the write takes, when the server drops its entry, then
    /// each of its fields is taken, and a list entry counts once.
    #[test]
    fn a_manager_the_answer_drops_loses_each_field() {
        let read = [
            entry(
                "kubectl-client-side-apply",
                json!({"f:spec": {"f:replicas": {}}}),
            ),
            entry(
                "kubectl-edit",
                json!({"f:metadata": {"f:labels": {"f:tier": {}}}, "f:spec": {
                "f:env": {r#"k:{"name":"A"}"#: {".": {}, "f:name": {}, "f:value": {}}}}}),
            ),
        ];
        let taken = taken(&read, &[], &[]).unwrap();
        let paths: Vec<_> = taken.iter().map(|t| t.path.as_str()).collect();
        assert_eq!(
            paths,
            ["metadata.labels.tier", "spec.env[name=A]", "spec.replicas"]
        );
        assert_eq!(taken[2].reappliers, [Reapplier::Kubectl]);
        assert_eq!(taken[0].reappliers, Vec::<Reapplier>::new());
    }

    /// Given Helm's oldest update entry, when the write makes an eleventh update manager and the
    /// server merges Helm's entry into `ancient-changes`, then Helm loses only the field the write
    /// took.
    #[test]
    fn a_manager_merged_into_ancient_changes_keeps_its_fields() {
        let read = [entry(
            "helm",
            json!({"f:spec": {"f:replicas": {}, "f:paused": {}}}),
        )];
        let answer = [
            entry(ANCIENT_CHANGES, json!({"f:spec": {"f:paused": {}}})),
            entry("zeabur", json!({"f:spec": {"f:replicas": {}}})),
        ];
        let paths: Vec<_> = taken(&read, &answer, &[])
            .unwrap()
            .into_iter()
            .map(|t| t.path)
            .collect();
        assert_eq!(paths, ["spec.replicas"]);
    }

    /// Given Flux's Apply entry and its older Update entry, when the server merges the Update
    /// entry into `ancient-changes`, then Flux loses nothing.
    #[test]
    fn an_update_entry_merged_beside_an_apply_entry_keeps_its_fields() {
        let apply = ManagedFieldsEntry {
            operation: Some("Apply".to_owned()),
            ..entry(
                "kustomize-controller",
                json!({"f:spec": {"f:replicas": {}}}),
            )
        };
        let read = [
            apply.clone(),
            entry("kustomize-controller", json!({"f:spec": {"f:paused": {}}})),
        ];
        let answer = [
            apply,
            entry(ANCIENT_CHANGES, json!({"f:spec": {"f:paused": {}}})),
            entry(
                "zeabur",
                json!({"f:metadata": {"f:labels": {"f:tier": {}}}}),
            ),
        ];
        assert_eq!(taken(&read, &answer, &[]).unwrap(), []);
    }

    /// Given Argo CD's entry in a version discovery no longer serves, when the server drops it on
    /// a write in another version, then Argo CD loses nothing.
    #[test]
    fn an_entry_of_a_version_no_longer_served_is_dropped_not_taken() {
        let old = [ManagedFieldsEntry {
            api_version: Some("apps/v1beta1".to_owned()),
            ..entry("argocd-controller", json!({"f:spec": {"f:replicas": {}}}))
        }];
        let answer = [entry("zeabur", json!({"f:spec": {"f:paused": {}}}))];
        assert_eq!(gone_versions(&old, &answer).unwrap(), ["apps/v1beta1"]);
        assert_eq!(
            taken(&old, &answer, &["apps/v1beta1".to_owned()]).unwrap(),
            []
        );
    }

    /// Given Argo CD's only entry in `v1beta1`, still served, owning only `spec.replicas`, when a
    /// write in `v1` takes `spec.replicas` and the server drops the empty entry, then Argo CD
    /// loses it.
    #[test]
    fn an_entry_of_a_served_version_the_write_empties_is_taken() {
        let old = [ManagedFieldsEntry {
            api_version: Some("apps/v1beta1".to_owned()),
            ..entry("argocd-controller", json!({"f:spec": {"f:replicas": {}}}))
        }];
        let answer = [entry("zeabur", json!({"f:spec": {"f:replicas": {}}}))];
        let taken = taken(&old, &answer, &[]).unwrap();
        assert_eq!(taken.len(), 1);
        assert_eq!(taken[0].path, "spec.replicas");
        assert_eq!(taken[0].reappliers, [Reapplier::ArgoCd]);
    }

    /// Given a field Helm owns by its parts, when its schema becomes atomic and the answer owns
    /// it whole, then Helm loses nothing.
    #[test]
    fn a_field_owned_whole_keeps_its_parts() {
        let read = [entry(
            "helm",
            json!({"f:spec": {"f:selector": {"f:app": {}}}}),
        )];
        let answer = [entry("helm", json!({"f:spec": {"f:selector": {}}}))];
        assert_eq!(taken(&read, &answer, &[]).unwrap(), []);
    }

    /// Given a variable an earlier write of Zeabur's set beside one of kubectl's, when a rollback
    /// removes both, then only kubectl loses one.
    #[test]
    fn zeabur_takes_nothing_from_itself() {
        let owns = |manager: &str, name: &str| {
            entry(manager, json!({"f:spec": {"f:env": {(name): {".": {}}}}}))
        };
        let read = [
            owns("zeabur", r#"k:{"name":"A"}"#),
            owns("zeabur-catalog", r#"k:{"name":"B"}"#),
            owns("kubectl-edit", r#"k:{"name":"C"}"#),
        ];
        let taken = taken(&read, &[], &[]).unwrap();
        let paths: Vec<_> = taken.iter().map(|t| t.path.as_str()).collect();
        assert_eq!(paths, ["spec.env[name=C]"]);
    }

    #[test]
    fn a_write_that_takes_nothing_has_no_owners() {
        let read = [entry("helm", json!({"f:data": {"f:A": {}}}))];
        let answer = [
            entry("helm", json!({"f:data": {"f:A": {}}})),
            entry("zeabur", json!({"f:data": {"f:B": {}}})),
        ];
        assert_eq!(taken(&read, &answer, &[]).unwrap(), []);
    }
}
