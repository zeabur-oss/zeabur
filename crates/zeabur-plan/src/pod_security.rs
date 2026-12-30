//! The planner for Pod Security [k8s-pss]: the settings that make a workload's pods meet a level.
//!
//! `restricted` sets, on the pod template, `runAsNonRoot: true` and a `RuntimeDefault` seccomp
//! profile unless it names a confined one. On every container it sets
//! `allowPrivilegeEscalation: false` and `capabilities.drop: [ALL]`. It removes a container's
//! `runAsNonRoot: false` and `Unconfined` seccomp profile, which would override the pod's, and
//! every added capability but `NET_BIND_SERVICE` ([`Warning::RemovesCapabilities`]).
//!
//! `baseline` removes `runAsNonRoot: true` and the dropped `ALL`, which stop an image that runs
//! as root from starting or from using the capabilities a root process expects. It keeps the
//! seccomp profile and `allowPrivilegeEscalation: false`, which do not. It does not add a removed
//! capability again.
//!
//! The planner then judges the template with the level's rules ([`zeabur_graph::pod_security`]).
//! If a setting that only an edit changes still breaks the level (`runAsUser: 0`, a `hostPath`
//! volume), the plan is refused and names it.
//!
//! A project's Namespace enforces `baseline`, so either profile is admitted; an administrator may
//! label it `restricted` to refuse every pod that breaks that level.
//!
//! [k8s-pss]: https://kubernetes.io/docs/concepts/security/pod-security-standards/

use json_patch::PatchOperation;
use k8s_openapi::api::core::v1::PodSpec;
use serde_json::{Map, Value, json};
use zeabur_graph::pod_security::{RESTRICTED_CAPABILITY, Violation, violations};
use zeabur_model::{Message, PodSecurityLevel, WorkloadKind, WorkloadRef};

use crate::change::{ContainerCapabilities, Warning};
use crate::json::{add, apply_patch, pointer, read_at, remove, replace, test};
use crate::plan::{ErrorKind, PlanError, Planner, error, refusal, workload_json, workload_target};

/// A `securityContext` to write: where, and its value before and after.
#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
struct Edit {
    pointer: String,
    removed: Option<ContainerCapabilities>,
    name_test: Option<(String, String)>,
    before: Option<Value>,
    after: Option<Value>,
}

#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
fn object(value: Option<&Value>) -> Map<String, Value> {
    value
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default()
}

#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
fn non_empty(map: Map<String, Value>) -> Option<Value> {
    (!map.is_empty()).then_some(Value::Object(map))
}

#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
fn seccomp(map: &Map<String, Value>) -> Option<&str> {
    map.get("seccompProfile")
        .and_then(|p| p.get("type"))
        .and_then(Value::as_str)
}

#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
fn pod_context(before: Option<&Value>, profile: PodSecurityLevel) -> Option<Value> {
    let mut map = object(before);
    if profile == PodSecurityLevel::Restricted {
        map.insert("runAsNonRoot".to_owned(), json!(true));
        if !matches!(seccomp(&map), Some("RuntimeDefault" | "Localhost")) {
            map.insert(
                "seccompProfile".to_owned(),
                json!({"type": "RuntimeDefault"}),
            );
        }
    } else if map.get("runAsNonRoot") == Some(&json!(true)) {
        map.remove("runAsNonRoot");
    }
    non_empty(map)
}

#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
fn container_context(
    before: Option<&Value>,
    profile: PodSecurityLevel,
) -> (Option<Value>, Vec<String>) {
    let mut map = object(before);
    let mut capabilities = object(map.get("capabilities"));
    let removed = if profile == PodSecurityLevel::Restricted {
        remove_added(&mut capabilities)
    } else {
        Vec::new()
    };
    let mut drop: Vec<Value> = capabilities
        .get("drop")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let all = json!("ALL");
    if profile == PodSecurityLevel::Restricted {
        map.insert("allowPrivilegeEscalation".to_owned(), json!(false));
        if !drop.contains(&all) {
            drop = vec![all];
        }
        if map.get("runAsNonRoot") == Some(&json!(false)) {
            map.remove("runAsNonRoot");
        }
        if seccomp(&map) == Some("Unconfined") {
            map.remove("seccompProfile");
        }
    } else {
        drop.retain(|d| d != &all);
        if map.get("runAsNonRoot") == Some(&json!(true)) {
            map.remove("runAsNonRoot");
        }
    }
    if drop.is_empty() {
        capabilities.remove("drop");
    } else {
        capabilities.insert("drop".to_owned(), Value::Array(drop));
    }
    match non_empty(capabilities) {
        Some(c) => map.insert("capabilities".to_owned(), c),
        None => map.remove("capabilities"),
    };
    (non_empty(map), removed)
}

/// Removes the added capabilities that `restricted` refuses, and returns them.
#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
fn remove_added(capabilities: &mut Map<String, Value>) -> Vec<String> {
    let Some(Value::Array(added)) = capabilities.get_mut("add") else {
        return Vec::new();
    };
    let removed = added
        .extract_if(.., |name| name != RESTRICTED_CAPABILITY)
        .filter_map(|name| name.as_str().map(str::to_owned))
        .collect();
    if added.is_empty() {
        capabilities.remove("add");
    }
    removed
}

/// The `securityContext` edits of the pod and each of its containers, `spec` being the pod
/// spec at `spec_pointer`.
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
fn edits(spec: &Value, spec_pointer: &str, profile: PodSecurityLevel) -> Vec<Edit> {
    let before = spec.get("securityContext").cloned();
    let mut edits = vec![Edit {
        pointer: format!("{spec_pointer}/securityContext"),
        name_test: None,
        removed: None,
        after: pod_context(before.as_ref(), profile),
        before,
    }];
    for list in ["initContainers", "containers"] {
        let containers = spec
            .get(list)
            .and_then(Value::as_array)
            .into_iter()
            .flatten();
        for (position, container) in containers.enumerate() {
            let name = container
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let at = format!("{spec_pointer}/{list}/{position}");
            let before = container.get("securityContext").cloned();
            let (after, removed) = container_context(before.as_ref(), profile);
            edits.push(Edit {
                pointer: format!("{at}/securityContext"),
                name_test: Some((format!("{at}/name"), name.to_owned())),
                removed: (!removed.is_empty()).then(|| ContainerCapabilities {
                    container: name.to_owned(),
                    capabilities: removed,
                }),
                after,
                before,
            });
        }
    }
    edits
}

/// The settings that still break `profile` once `operations` have changed `workload`.
#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
fn left(
    workload: &Value,
    spec_pointer: &str,
    operations: &[PatchOperation],
    profile: PodSecurityLevel,
) -> Result<Vec<Violation>, PlanError> {
    let changed = apply_patch(workload, operations)
        .map_err(|e| error(ErrorKind::Invalid, "unreadable_object", e.to_string()))?;
    let spec: PodSpec = read_at(&changed, spec_pointer)?.unwrap_or_default();
    let mut found = violations(&spec);
    found.retain(|v| v.level <= profile);
    Ok(found)
}

fn breaks_level(
    reference: &WorkloadRef,
    profile: PodSecurityLevel,
    left: &[Violation],
    one_container: bool,
) -> PlanError {
    let named = |v: &Violation| {
        let container = v.setting.container.as_ref().filter(|_| !one_container);
        let of = container.map_or_else(String::new, |name| format!(" ({name})"));
        format!("{}{of}", v.setting)
    };
    let settings = left.iter().map(named).collect::<Vec<_>>().join(", ");
    let name = if profile == PodSecurityLevel::Restricted {
        "Strict"
    } else {
        "Compatible"
    };
    let (key, reaches) = if left.iter().any(Violation::reaches_host) {
        (
            "reachesHost",
            " With that it can access the server it runs on.",
        )
    } else {
        ("breaksLevel", "")
    };
    refusal(
        ErrorKind::BadRequest,
        "breaks_level",
        format!(
            "{} {} has {settings} in its YAML, which {name} doesn't allow.{reaches} Change that in its YAML first.",
            reference.kind.as_str(),
            reference.name,
        ),
        Message::new(&format!("problem.summary.podSecurity.{key}"))
            .with("name", &reference.name)
            .with("profile", profile.as_str())
            .with("settings", settings),
        Message::new("problem.podSecurity.fix.editYaml"),
    )
}

fn spec_tokens(kind: WorkloadKind) -> Vec<&'static str> {
    let mut tokens = kind.pod_template_path().to_vec();
    tokens.push("spec");
    tokens
}

#[expect(
    clippy::multiple_inherent_impl,
    reason = "the planner's change kinds are split across modules by area"
)]
impl Planner<'_> {
    #[expect(
        clippy::disallowed_methods,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    pub(crate) fn security_profile(
        &mut self,
        reference: &WorkloadRef,
        profile: PodSecurityLevel,
    ) -> Result<(), PlanError> {
        if profile == PodSecurityLevel::Privileged {
            return Err(error(
                ErrorKind::BadRequest,
                "unknown_profile",
                "A service's pods meet restricted or baseline; edit its YAML for anything else.",
            ));
        }
        let found = self.editable_workload(reference)?;
        let kind = found.kind();
        let index = self.working(workload_target(found), workload_json(found)?);
        let spec_pointer = pointer(&spec_tokens(kind));
        let spec = self
            .current(index)
            .pointer(&spec_pointer)
            .cloned()
            .unwrap_or_else(|| json!({}));
        let mut edits = edits(&spec, &spec_pointer, profile);
        // The first edit is the pod's.
        let one_container = edits.len() == 2;
        edits.retain(|e| e.before != e.after);
        let mut operations = Vec::new();
        for edit in &edits {
            if let Some((path, name)) = &edit.name_test {
                operations.push(test(path, json!(name)));
            }
            operations.extend(match (&edit.before, &edit.after) {
                (Some(before), Some(value)) => vec![
                    test(&edit.pointer, before.clone()),
                    replace(&edit.pointer, value.clone()),
                ],
                (None, Some(value)) => vec![add(&edit.pointer, value.clone())],
                (Some(before), None) => {
                    vec![test(&edit.pointer, before.clone()), remove(&edit.pointer)]
                }
                (None, None) => Vec::new(),
            });
        }
        let left = left(self.current(index), &spec_pointer, &operations, profile)?;
        if !left.is_empty() {
            return Err(breaks_level(reference, profile, &left, one_container));
        }
        if edits.is_empty() {
            return Err(error(
                ErrorKind::BadRequest,
                "unchanged",
                format!(
                    "{} {} already has the {} settings.",
                    reference.kind.as_str(),
                    reference.name,
                    profile.as_str()
                ),
            ));
        }
        let containers: Vec<_> = edits.into_iter().filter_map(|e| e.removed).collect();
        if !containers.is_empty() {
            self.warnings.push(Warning::RemovesCapabilities {
                workload: reference.clone(),
                containers,
            });
        }
        self.impact.insert(reference.clone());
        self.patch(index, operations)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use zeabur_model::PodSecurityLevel::{Baseline, Restricted};

    use super::{container_context, pod_context};

    #[test]
    fn restricted_settings_go_in_and_baseline_takes_out_only_what_stops_root() {
        let pod = pod_context(Some(&json!({"fsGroup": 1000})), Restricted).unwrap();
        assert_eq!(
            pod,
            json!({"fsGroup": 1000, "runAsNonRoot": true, "seccompProfile": {"type": "RuntimeDefault"}})
        );
        assert_eq!(
            pod_context(Some(&pod), Baseline).unwrap(),
            json!({"fsGroup": 1000, "seccompProfile": {"type": "RuntimeDefault"}})
        );
        let container = container_context(
            Some(&json!({"runAsNonRoot": false, "capabilities": {"add": ["NET_BIND_SERVICE"], "drop": ["NET_RAW"]}})),
            Restricted,
        )
        .0
        .unwrap();
        assert_eq!(
            container,
            json!({"allowPrivilegeEscalation": false,
                   "capabilities": {"add": ["NET_BIND_SERVICE"], "drop": ["ALL"]}})
        );
        assert_eq!(
            container_context(Some(&container), Baseline).0.unwrap(),
            json!({"allowPrivilegeEscalation": false, "capabilities": {"add": ["NET_BIND_SERVICE"]}})
        );
        assert_eq!(container_context(None, Baseline).0, None);
        let localhost = json!({"seccompProfile": {"type": "Localhost", "localhostProfile": "p"}});
        assert_eq!(
            pod_context(Some(&localhost), Restricted).unwrap()["seccompProfile"]["type"],
            "Localhost"
        );
    }
}
