//! New objects, from a ready-made object or from a person's own YAML.
//!
//! - **Kinds.** Any namespaced kind the cluster serves, built in or custom, as discovery names it
//!   ([`crate::ClusterInputs::kinds`]). Without discovery every create is refused: the planner does
//!   not guess a kind's plural or scope. A cluster-scoped kind is refused: a project holds only
//!   what is in its namespace.
//! - **Namespace.** The object goes in the project's namespace. A `metadata.namespace` that names
//!   another is refused, not rewritten.
//! - **Never an update.** The write is a `POST` of the whole object, which kube-apiserver refuses
//!   with `409 AlreadyExists` when the name is taken [k8s-create]; the API also refuses a name that
//!   exists when it plans.
//! - **Order.** ConfigMaps, Secrets, claims and service accounts first, then Services, then
//!   workloads, then the rest, so what a workload reads exists when its pods start. There is no
//!   transaction across objects: an apply stops at the first refusal, and what it wrote stays.
//!
//! [k8s-create]: https://kubernetes.io/docs/reference/using-api/api-concepts/#api-verbs

use serde_json::{Map, Value, json};
use zeabur_graph::manifest::read_options;
use zeabur_model::kernel::dns::is_rfc1035_label;
use zeabur_model::kernel::names::{DATABASE_NAME_MAX, LABEL_DATABASE};
use zeabur_model::kernel::object::api_group;

use crate::change::{Change, FILLED_AT_APPLY, Fill, Target};
use crate::json::meta_of;
use crate::plan::{ErrorKind, PlanError, Planner, Working, error};

/// A kind the cluster serves, from discovery.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServedKind {
    /// The API group; empty for the core group.
    pub group: String,
    /// The kind (`Deployment`).
    pub kind: String,
    /// The plural in its path (`deployments`).
    pub plural: String,
    /// It lives in a namespace.
    pub namespaced: bool,
}

/// The object a `create` makes, read from its YAML where it has one; `None` for another change.
///
/// # Errors
///
/// When the YAML does not read, or holds no object or more than one.
#[must_use]
#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
pub fn created_object(change: &Change) -> Option<Result<Value, PlanError>> {
    let Change::Create { object, yaml, .. } = change else {
        return None;
    };
    Some(
        yaml.as_deref()
            .map_or_else(|| Ok(object.clone()), read_yaml),
    )
}

#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
fn read_yaml(yaml: &str) -> Result<Value, PlanError> {
    let objects: Vec<Value> = serde_saphyr::from_multiple_with_options(yaml, read_options())
        .map_err(|e| {
            let mut refused = error(
                ErrorKind::BadRequest,
                "invalid_yaml",
                "The YAML does not read: check the indentation and the quotes on this line.",
            );
            refused.line = e.location().map(|l| l.line());
            refused
        })?;
    let mut objects = objects.into_iter().filter(|o| !o.is_null());
    match (objects.next(), objects.next()) {
        (Some(object), None) => Ok(object),
        (None, _) => Err(error(
            ErrorKind::BadRequest,
            "no_object",
            "The YAML holds no object.",
        )),
        (Some(_), Some(_)) => Err(error(
            ErrorKind::BadRequest,
            "several_objects",
            "One create makes one object; send each YAML document as a create of its own.",
        )),
    }
}

/// `(plural, namespaced)` of `kind` in the API group of `api_version`.
///
/// As discovery names it. The version is the object's own: the plural is the same in every
/// version of a group.
#[must_use]
pub fn resolve(kinds: &[ServedKind], api_version: &str, kind: &str) -> Option<(String, bool)> {
    let group = api_group(api_version);
    kinds
        .iter()
        .find(|k| k.group == group && k.kind == kind)
        .map(|k| (k.plural.clone(), k.namespaced))
}

/// Where a kind comes in the order of creation.
fn rank(api_version: &str, kind: &str) -> u8 {
    let group = api_group(api_version);
    match (group, kind) {
        ("", "ConfigMap" | "Secret" | "PersistentVolumeClaim" | "ServiceAccount") => 0,
        ("", "Service") => 1,
        ("apps", "Deployment" | "StatefulSet" | "DaemonSet" | "ReplicaSet")
        | ("batch", "Job" | "CronJob")
        | ("", "Pod" | "ReplicationController") => 2,
        _ => 3,
    }
}

/// The indices of objects, each `(apiVersion, kind)`, in the order they are created.
///
/// The same rank as a plan's: ConfigMaps and the like first, then Services, workloads and the
/// rest, each rank in the order written. A client shows the order before it plans.
#[must_use]
pub fn create_order(objects: &[(&str, &str)]) -> Vec<usize> {
    let mut keyed: Vec<(u8, usize)> = objects
        .iter()
        .enumerate()
        .map(|(index, (api_version, kind))| (rank(api_version, kind), index))
        .collect();
    keyed.sort_unstable();
    keyed.into_iter().map(|(_, index)| index).collect()
}

/// The indices of `changes` in the order they are planned: every other change as asked, then
/// the creations in dependency order, each rank in the order written.
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
pub(crate) fn order(changes: &[Change]) -> Vec<usize> {
    let mut keyed: Vec<(u8, usize)> = changes
        .iter()
        .enumerate()
        .map(|(index, change)| {
            let rank = match created_object(change) {
                None => 0,
                Some(Ok(object)) => {
                    let text = |path: &str| {
                        object
                            .pointer(path)
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned()
                    };
                    1 + rank(&text("/apiVersion"), &text("/kind"))
                }
                Some(Err(_)) => 1,
            };
            (rank, index)
        })
        .collect();
    keyed.sort_unstable();
    keyed.into_iter().map(|(_, index)| index).collect()
}

/// Whether `name` can be the last segment of an object's path, as kube-apiserver's
/// `IsValidPathSegmentName` asks; each kind's own rules are kube-apiserver's to check.
fn path_segment(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && name.len() <= 253
        && !name.contains(['/', '%'])
}

/// The metadata a person may set on a new object; the rest is the server's.
const KEPT_METADATA: [&str; 4] = ["labels", "annotations", "finalizers", "ownerReferences"];

#[expect(
    clippy::multiple_inherent_impl,
    reason = "the planner's change kinds are split across modules by area"
)]
impl Planner<'_> {
    /// A new object in the project's namespace, created with a `POST` to its collection.
    pub(crate) fn create(&mut self, change: &Change, index: usize) -> Result<(), PlanError> {
        let Some(object) = created_object(change) else {
            return Ok(());
        };
        self.create_object(&object?, index)?;
        let Change::Create {
            generate,
            copy_from,
            ..
        } = change
        else {
            return Ok(());
        };
        if let Some(copy) = copy_from {
            self.fill_created(&copy.keys, Fill::SecretValues(copy.clone()))?;
        }
        if generate.is_empty() {
            return Ok(());
        }
        let values = generate.clone();
        self.fill_created(generate.keys(), Fill::Random { values })
    }

    /// Puts a stand-in under each of `keys` in the Secret just created, and leaves the values to
    /// the apply, as `fill` says.
    #[expect(
        clippy::disallowed_methods,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    fn fill_created<'k>(
        &mut self,
        keys: impl IntoIterator<Item = &'k String>,
        fill: Fill,
    ) -> Result<(), PlanError> {
        let at = self.objects.len().saturating_sub(1);
        let Some(working) = self.objects.get_mut(at) else {
            return Ok(());
        };
        if working.target.api_version != "v1" || working.target.kind != "Secret" {
            return Err(error(
                ErrorKind::BadRequest,
                "generate_not_secret",
                "Only a Secret holds values the apply fills in.",
            ));
        }
        let Some(fields) = working.current.as_object_mut() else {
            return Ok(());
        };
        let string_data = fields.entry("stringData").or_insert_with(|| json!({}));
        if let Some(data) = string_data.as_object_mut() {
            data.extend(
                keys.into_iter()
                    .map(|key| (key.clone(), json!(FILLED_AT_APPLY))),
            );
        }
        self.fills.entry(at).or_default().push(fill);
        Ok(())
    }

    /// The same for an object the planner made itself.
    #[expect(
        clippy::disallowed_methods,
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    pub(crate) fn create_object(&mut self, object: &Value, index: usize) -> Result<(), PlanError> {
        let target = self.created_target(object)?;
        let namespace = self.input.snapshot.namespace.clone();
        let mut metadata = Map::new();
        metadata.insert("name".to_owned(), json!(target.name));
        metadata.insert("namespace".to_owned(), json!(namespace));
        metadata.extend(KEPT_METADATA.iter().filter_map(|key| {
            let value = object.pointer(&format!("/metadata/{key}"))?;
            Some(((*key).to_owned(), value.clone()))
        }));
        let mut body =
            json!({"apiVersion": target.api_version, "kind": target.kind, "metadata": metadata});
        if let (Some(fields), Some(out)) = (object.as_object(), body.as_object_mut()) {
            out.extend(
                fields
                    .iter()
                    .filter(|(key, _)| {
                        !matches!(key.as_str(), "apiVersion" | "kind" | "metadata" | "status")
                    })
                    .map(|(key, value)| (key.clone(), value.clone())),
            );
        }
        self.made_by.push((target.clone(), index));
        self.objects.push(Working {
            target,
            original: None,
            current: body,
            operations: Vec::new(),
            deleted: false,
        });
        Ok(())
    }

    /// The object a create makes, once it is known to be one the project may hold.
    #[expect(
        clippy::disallowed_methods,
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    fn created_target(&self, object: &Value) -> Result<Target, PlanError> {
        if !object.is_object() {
            return Err(error(
                ErrorKind::BadRequest,
                "not_an_object",
                "The YAML is not an object: it needs apiVersion, kind and metadata.",
            ));
        }
        let text = |path: &str| object.pointer(path).and_then(Value::as_str);
        let required = |path: &str, field: &str| {
            text(path).filter(|v| !v.is_empty()).ok_or_else(|| {
                let mut missing = error(
                    ErrorKind::BadRequest,
                    "missing_field",
                    format!("Every object needs {field}."),
                );
                missing.field = Some(field.to_owned());
                missing
            })
        };
        let api_version = required("/apiVersion", "apiVersion")?;
        let kind = required("/kind", "kind")?;
        let name = required("/metadata/name", "metadata.name")?;
        if self.input.cluster.kinds.is_empty() {
            return Err(error(
                ErrorKind::Unavailable,
                "kinds_unread",
                "Zeabur could not read which kinds the cluster serves, so it cannot create objects.",
            ));
        }
        let Some((plural, namespaced)) = resolve(self.input.cluster.kinds, api_version, kind)
        else {
            let mut refused = error(
                ErrorKind::Invalid,
                "not_creatable",
                format!("The cluster does not serve {kind} ({api_version})."),
            );
            refused.field = Some("kind".to_owned());
            return Err(refused);
        };
        if !namespaced {
            let mut refused = error(
                ErrorKind::Invalid,
                "cluster_scoped",
                format!(
                    "{kind} belongs to the whole cluster; Zeabur creates objects in a project."
                ),
            );
            refused.field = Some("kind".to_owned());
            return Err(refused);
        }
        if !path_segment(name) {
            let mut refused = error(
                ErrorKind::BadRequest,
                "invalid_name",
                format!("{name:?} is not a valid {kind} name."),
            );
            refused.field = Some("metadata.name".to_owned());
            return Err(refused);
        }
        check_database_label(object)?;
        let namespace = &self.input.snapshot.namespace;
        if let Some(other) = text("/metadata/namespace").filter(|n| n != namespace) {
            let mut refused = error(
                ErrorKind::Invalid,
                "other_namespace",
                format!("{kind} {name} names namespace {other}, not the project's ({namespace})."),
            );
            refused.field = Some("metadata.namespace".to_owned());
            return Err(refused);
        }
        let target = Target {
            api_version: api_version.to_owned(),
            kind: kind.to_owned(),
            plural,
            name: name.to_owned(),
        };
        let key = target.object_key(namespace);
        if self
            .objects
            .iter()
            .any(|o| o.target.object_key(namespace) == key)
        {
            let mut refused = error(
                ErrorKind::BadRequest,
                "duplicate_object",
                format!("{kind} {name} is in the request twice."),
            );
            refused.field = Some("metadata.name".to_owned());
            return Err(refused);
        }
        Ok(target)
    }
}

/// Refuses an object whose `zeabur.com/database` label is not a database name: the operators
/// derive longer names from it.
#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
fn check_database_label(object: &Value) -> Result<(), PlanError> {
    let label = meta_of(object)?
        .labels
        .and_then(|l| l.get("zeabur.com/database").cloned());
    let Some(database) = label
        .as_deref()
        .filter(|d| !is_rfc1035_label(d, DATABASE_NAME_MAX))
    else {
        return Ok(());
    };
    let mut refused = error(
        ErrorKind::BadRequest,
        "invalid_database_name",
        format!(
            "{database:?} is not a database name: use up to {DATABASE_NAME_MAX} lower-case \
             letters, digits and hyphens, starting with a letter."
        ),
    );
    refused.field = Some(format!("metadata.labels[{LABEL_DATABASE}]"));
    Err(refused)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    #[test]
    fn objects_are_ordered_by_what_they_need() {
        let objects = [
            ("apps/v1", "Deployment"),
            ("v1", "Service"),
            ("", ""),
            ("v1", "Secret"),
            ("apps/v1", "ReplicaSet"),
        ];
        assert_eq!(create_order(&objects), vec![3, 1, 0, 4, 2]);
    }

    #[test]
    fn creations_follow_what_they_need() {
        let create = |api_version: &str, kind: &str| Change::Create {
            object: json!({"apiVersion": api_version, "kind": kind, "metadata": {"name": "a"}}),
            yaml: None,
            generate: BTreeMap::new(),
            copy_from: None,
        };
        let changes = [
            create("gateway.networking.k8s.io/v1", "HTTPRoute"),
            create("apps/v1", "Deployment"),
            create("v1", "Service"),
            create("v1", "Secret"),
            create("v1", "ConfigMap"),
            Change::ClusterTools,
        ];
        assert_eq!(order(&changes), vec![5, 3, 4, 2, 1, 0]);
    }

    #[test]
    fn a_yaml_error_names_its_line() {
        let error = read_yaml("apiVersion: v1\nkind: ConfigMap\nmetadata:\n  name: a\n   x: y\n")
            .unwrap_err();
        assert_eq!(error.code, "invalid_yaml");
        assert!(matches!(error.line, Some(4 | 5)), "{error:?}");
        assert!(!error.detail.contains("x: y"));
    }

    #[test]
    fn one_document_per_create() {
        assert_eq!(
            read_yaml("a: 1\n---\nb: 2\n").unwrap_err().code,
            "several_objects"
        );
        assert_eq!(read_yaml("---\n").unwrap_err().code, "no_object");
        assert_eq!(read_yaml("a: 1\n---\n").unwrap(), json!({"a": 1}));
    }

    #[derive(serde::Deserialize)]
    struct Read {
        yaml: String,
        value: Value,
    }

    #[derive(serde::Deserialize)]
    struct Written {
        object: Value,
        panel: String,
        api: String,
    }

    #[derive(serde::Deserialize)]
    struct Shared {
        read: Vec<Read>,
        unreadable: Vec<String>,
        written: Written,
    }

    fn read_as_created(yaml: &str) -> Result<Value, PlanError> {
        created_object(&Change::Create {
            object: Value::Null,
            yaml: Some(yaml.to_owned()),
            generate: BTreeMap::new(),
            copy_from: None,
        })
        .unwrap()
    }

    /// The web interface's `yaml.test.ts` reads and writes the same cases.
    #[test]
    fn yaml_means_the_same_as_in_the_web_interface() {
        let Shared {
            read,
            unreadable,
            written,
        } = serde_json::from_str(include_str!("../../../fixtures/yaml.json")).unwrap();
        for Read { yaml, value } in read {
            assert_eq!(read_as_created(&yaml).unwrap(), value, "{yaml:?}");
        }
        for yaml in unreadable {
            assert!(read_as_created(&yaml).is_err(), "{yaml:?}");
        }
        assert_eq!(read_as_created(&written.panel).unwrap(), written.object);
        assert_eq!(read_as_created(&written.api).unwrap(), written.object);
        let api = zeabur_graph::manifest::to_yaml(&written.object).unwrap();
        assert_eq!(api, written.api);
    }
}
