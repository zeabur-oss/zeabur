//! The planner for the project's Namespace: creating it, adopting it, letting it go, and its
//! details.
//!
//! - **Creating** writes a new Namespace with the project label, the Pod Security labels and, when
//!   given, the display name. When the cluster labels its platform namespaces
//!   ([`zeabur_model::kernel::isolation::PLATFORM_LABEL`]), it also writes the project's
//!   `NetworkPolicy` ([`zeabur_model::kernel::isolation`]); without the label, Zeabur cannot tell
//!   which namespaces the ingress controller and the operators run in. The Pod Security labels
//!   enforce and audit `baseline` [k8s-psa-labels], whatever the cluster's default, so a new
//!   project's pods are held to the same level on every cluster: an image that runs as root starts,
//!   and a pod that reaches the host does not. They warn at `restricted`, so the plan's dry run
//!   returns kube-apiserver's warning for a workload that breaks it, and a service can be made to
//!   meet it (the `pod_security` module). kube-apiserver refuses the Namespace (`409
//!   AlreadyExists`) if the name was taken since the plan, which refuses a name that exists when it
//!   plans. It also writes the `default` `ServiceAccount` with `automountServiceAccountToken:
//!   false`, so a pod that names no ServiceAccount gets no token. A workload that calls the
//!   Kubernetes API names a ServiceAccount of its own.
//! - **Adopting** adds one label, `zeabur.com/project: "true"`; **letting go** removes it. When the
//!   controller is known, Zeabur can also add or remove its RoleBinding in the project.
//! - **Details** are three annotations (display name, description, icon), set, replaced or removed
//!   one by one.
//! - **Warning at `restricted`** adds the warn label a new project has to a project without one,
//!   such as a namespace made before Zeabur wrote it or adopted from elsewhere.
//! - **Build limits** are two annotations (build memory, build CPU) that Zeabur Builder reads,
//!   handled the same way; a value is a Kubernetes quantity above zero.
//!
//! Like every change to an existing object, each is one JSON Patch pinned to the Namespace's
//! `resourceVersion` (a Namespace has no `metadata.generation`), with every value it replaces or
//! removes tested first; JSON Patch `add` of one map key leaves the other keys as they are
//! [rfc6902-add]. A label or annotation another tool owns (Argo CD, Flux, Helm) is refused, as
//! for any field ([`crate::PlannedObject::answered`]): the tool would restore it.
//!
//! The namespaces Kubernetes keeps for itself (`kube-` prefix,
//! [`zeabur_model::kernel::names::is_system_namespace`]) are never adopted, nor the ones only
//! cluster administrators may use ([`admin_only_namespace`]): API tokens and S3 destinations.
//!
//! [rfc6902-add]: https://www.rfc-editor.org/rfc/rfc6902#section-4.1
//! [k8s-psa-labels]: https://kubernetes.io/docs/concepts/security/pod-security-admission/#pod-security-admission-labels-for-namespaces

use std::collections::BTreeMap;

use json_patch::PatchOperation;
use k8s_openapi::api::core::v1::{Namespace, ServiceAccount};
use k8s_openapi::api::networking::v1::NetworkPolicy;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use serde_json::{Value, json};
use zeabur_model::kernel::builder::{BINDING, BuilderRole, RoleBinding};
use zeabur_model::kernel::dns::is_dns_label;
use zeabur_model::kernel::isolation::{PROJECT_POLICY, project_policy};
use zeabur_model::kernel::names::{
    ANNOTATION_BUILD_CPU, ANNOTATION_BUILD_MEMORY, ANNOTATION_SKIPPED_SUGGESTIONS, Conventions,
    admin_only_namespace, is_system_namespace,
};
use zeabur_model::kernel::quantity;
use zeabur_model::{
    DESCRIPTION_MAX, DISPLAY_NAME_MAX, GapGroup, GapRule, PodSecurityLevel, ProjectIcon,
    SkippedSuggestions, is_build_quantity,
};

use crate::change::{Target, Warning};
use crate::checks::ResourceRef;
use crate::json::{ReadError, add, meta_of, pointer, remove, replace, test, value_of};
use crate::plan::{
    ErrorKind, PlanError, Planner, Working, error, to_json, workload_json, workload_target,
};

fn admin_namespace(name: &str, holds: &str) -> PlanError {
    error(
        ErrorKind::SystemNamespace,
        "system_namespace",
        format!(
            "{name} holds {holds}, which only cluster administrators may use; it cannot be a \
             project."
        ),
    )
}

/// The ServiceAccount every namespace gets; a project's has no token.
pub const DEFAULT_ACCOUNT: &str = "default";

/// The value of the project label.
const ADOPTED: &str = "true";

/// A new project's Namespace: the project label, the Pod Security labels (enforce and audit at
/// `level`, warn at `restricted`), and the display name when given.
#[must_use]
#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
pub fn project_namespace(
    conventions: &Conventions,
    name: &str,
    display_name: Option<&str>,
    level: PodSecurityLevel,
) -> Value {
    value_of(&new_namespace(conventions, name, display_name, level))
}

fn new_namespace(
    conventions: &Conventions,
    name: &str,
    display_name: Option<&str>,
    level: PodSecurityLevel,
) -> Namespace {
    let level = level.as_str();
    let labels = BTreeMap::from([
        (conventions.project_label.to_string(), ADOPTED.to_owned()),
        (PodSecurityLevel::ENFORCE.to_owned(), level.to_owned()),
        (PodSecurityLevel::AUDIT.to_owned(), level.to_owned()),
        (
            PodSecurityLevel::WARN.to_owned(),
            PodSecurityLevel::Restricted.as_str().to_owned(),
        ),
    ]);
    Namespace {
        metadata: ObjectMeta {
            name: Some(name.to_owned()),
            labels: Some(labels),
            annotations: display_name.map(|display_name| {
                BTreeMap::from([(
                    conventions.display_name_annotation.to_string(),
                    display_name.to_owned(),
                )])
            }),
            ..ObjectMeta::default()
        },
        ..Namespace::default()
    }
}

#[expect(
    clippy::multiple_inherent_impl,
    reason = "the planner's change kinds are split across modules by area"
)]
impl Planner<'_> {
    /// The working copy of the Namespace, and its name.
    fn namespace_object(&mut self) -> Result<(usize, String), PlanError> {
        let object = self.input.reads.namespace.ok_or_else(|| {
            error(
                ErrorKind::NotFound,
                "unknown_namespace",
                "The namespace could not be read.",
            )
        })?;
        let name = meta_of(object)?.name.unwrap_or_default();
        let index = self.working(Target::namespace(&name), object.clone());
        Ok((index, name))
    }

    fn adopted(&self, index: usize) -> Result<bool, ReadError> {
        let conventions = self.conventions;
        Ok(meta_of(self.current(index))?
            .labels
            .is_some_and(|l| l.contains_key(&*conventions.project_label)))
    }

    pub(crate) fn create_project(&mut self, display_name: Option<&str>) -> Result<(), PlanError> {
        let conventions = self.conventions;
        let name = self.input.snapshot.namespace.clone();
        if !is_dns_label(&name) {
            return Err(error(
                ErrorKind::Invalid,
                "invalid_project_name",
                format!(
                    "{name:?} cannot name a project: use at most 63 lowercase letters, digits \
                     and hyphens, starting and ending with a letter or digit."
                ),
            ));
        }
        if is_system_namespace(&name) {
            return Err(error(
                ErrorKind::SystemNamespace,
                "system_namespace",
                format!(
                    "Names starting with kube- are kept for Kubernetes; {name} cannot be a project."
                ),
            ));
        }
        if let Some(holds) = admin_only_namespace(&name) {
            return Err(admin_namespace(&name, holds));
        }
        if self.input.reads.namespace.is_some() {
            return Err(error(
                ErrorKind::Conflict,
                "namespace_exists",
                format!("A namespace named {name} already exists; adopt it instead."),
            ));
        }
        let display_name = checked_display_name(display_name)?;
        let namespace = to_json(&new_namespace(
            conventions,
            &name,
            display_name,
            PodSecurityLevel::Baseline,
        ))?;
        self.objects.push(Working {
            target: Target::namespace(&name),
            original: None,
            current: namespace,
            operations: Vec::new(),
            deleted: false,
        });
        self.objects.push(Working {
            target: Target::of::<ServiceAccount>(DEFAULT_ACCOUNT),
            original: None,
            current: to_json(&ServiceAccount {
                metadata: ObjectMeta {
                    name: Some(DEFAULT_ACCOUNT.to_owned()),
                    namespace: Some(name.clone()),
                    ..ObjectMeta::default()
                },
                automount_service_account_token: Some(false),
                ..ServiceAccount::default()
            })?,
            operations: Vec::new(),
            deleted: false,
        });
        match self.input.cluster.platform_namespaces {
            Some(true) => self.objects.push(Working {
                target: Target::of::<NetworkPolicy>(PROJECT_POLICY),
                original: None,
                current: serde_json::to_value(project_policy(&name)).unwrap_or_default(),
                operations: Vec::new(),
                deleted: false,
            }),
            Some(false) => {}
            None => self.warnings.push(Warning::NetworkPolicyUnknown),
        }
        self.allow_builds(&name)
    }

    fn allow_builds(&mut self, project: &str) -> Result<(), PlanError> {
        let cluster = self.input.cluster;
        match cluster.builder_role {
            BuilderRole::Absent => {}
            BuilderRole::Unknown => self.warnings.push(Warning::BuilderRoleUnknown),
            BuilderRole::Known(controller) => {
                let bindings = cluster.role_bindings;
                if bindings.iter().any(|b| controller.allowed_by(b)) {
                    return Ok(());
                }
                if bindings
                    .iter()
                    .any(|b| b.metadata.name.as_deref() == Some(BINDING))
                {
                    return Err(error(
                        ErrorKind::Conflict,
                        "builder_binding_taken",
                        format!(
                            "The RoleBinding {BINDING} in {project} already grants different permissions."
                        ),
                    ));
                }
                if cluster.can_allow_builds {
                    self.created(
                        Target::of::<RoleBinding>(BINDING),
                        &controller.binding(project),
                    )?;
                } else {
                    self.warnings.push(Warning::BuildsPermissionDenied);
                }
            }
        }
        Ok(())
    }

    pub(crate) fn adopt(&mut self) -> Result<(), PlanError> {
        let conventions = self.conventions;
        let (index, name) = self.namespace_object()?;
        if is_system_namespace(&name) {
            return Err(error(
                ErrorKind::SystemNamespace,
                "system_namespace",
                format!(
                    "{name} is a namespace Kubernetes keeps for its own components; it cannot \
                     become a project."
                ),
            ));
        }
        if let Some(holds) = admin_only_namespace(&name) {
            return Err(admin_namespace(&name, holds));
        }
        if self.adopted(index)? {
            return Err(error(
                ErrorKind::Conflict,
                "already_adopted",
                format!("{name} is already a project."),
            ));
        }
        let operations = set_key(
            self.current(index),
            "labels",
            &conventions.project_label,
            ADOPTED,
        );
        self.patch(index, operations)?;
        self.allow_builds(&name)?;
        self.write_last(index);
        Ok(())
    }

    /// Writes the object `index` after the others. The project label goes last, so that a change
    /// that stops halfway can be planned again.
    fn write_last(&mut self, index: usize) {
        if index < self.objects.len() {
            let object = self.objects.remove(index);
            self.objects.push(object);
        }
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    pub(crate) fn unadopt(&mut self) -> Result<(), PlanError> {
        let conventions = self.conventions;
        let (index, name) = self.namespace_object()?;
        let path = pointer(&["metadata", "labels", &conventions.project_label]);
        let Some(value) = self.current(index).pointer(&path).cloned() else {
            return Err(error(
                ErrorKind::Conflict,
                "not_adopted",
                format!("{name} is not a project."),
            ));
        };
        self.patch(index, vec![test(&path, value), remove(&path)])?;
        self.stop_builds()?;
        self.write_last(index);
        Ok(())
    }

    fn stop_builds(&mut self) -> Result<(), PlanError> {
        let cluster = self.input.cluster;
        let controller = match cluster.builder_role {
            BuilderRole::Absent => return Ok(()),
            BuilderRole::Unknown => {
                self.warnings.push(Warning::BuilderRoleUnknown);
                return Ok(());
            }
            BuilderRole::Known(controller) => controller,
        };
        let Some(binding) = cluster
            .role_bindings
            .iter()
            .find(|b| b.metadata.name.as_deref() == Some(BINDING) && controller.allowed_by(b))
        else {
            return Ok(());
        };
        if binding.metadata.uid.is_none() {
            self.warnings.push(Warning::BuilderRoleUnknown);
            return Ok(());
        }
        let object = to_json(binding)?;
        self.objects.push(Working {
            target: Target::of::<RoleBinding>(BINDING),
            original: Some(object.clone()),
            current: object,
            operations: Vec::new(),
            deleted: true,
        });
        Ok(())
    }

    /// A service's title lives on the workload itself, outside its pod template.
    pub(crate) fn service_display_name(
        &mut self,
        workload: &zeabur_model::WorkloadRef,
        display_name: Option<&str>,
    ) -> Result<(), PlanError> {
        let found = self.editable_workload(workload)?;
        let index = self.working(workload_target(found), workload_json(found)?);
        self.display_name(index, &workload.name, display_name)
    }

    /// The title of what an operator runs lives on its owner root.
    pub(crate) fn root_display_name(
        &mut self,
        resource: &ResourceRef,
        name: &str,
        display_name: Option<&str>,
    ) -> Result<(), PlanError> {
        let index = self.root(resource, name)?;
        Self::refuse_managed(&meta_of(self.current(index))?, &resource.resource, name)?;
        self.display_name(index, name, display_name)
    }

    fn display_name(
        &mut self,
        index: usize,
        name: &str,
        display_name: Option<&str>,
    ) -> Result<(), PlanError> {
        let display_name = checked_display_name(display_name)?;
        self.set_annotations(
            index,
            name,
            [(
                self.conventions.display_name_annotation.as_ref(),
                display_name,
            )],
            "already has this display name.",
        )
    }

    pub(crate) fn details(
        &mut self,
        display_name: Option<&str>,
        description: Option<&str>,
        icon: Option<ProjectIcon>,
    ) -> Result<(), PlanError> {
        let conventions = self.conventions;
        let (index, name) = self.namespace_object()?;
        if !self.adopted(index)? {
            return Err(error(
                ErrorKind::Conflict,
                "not_adopted",
                format!("{name} is not a project; adopt it first."),
            ));
        }
        let display_name = wanted(display_name);
        let description = wanted(description);
        validate(
            display_name,
            DISPLAY_NAME_MAX,
            false,
            "display_name",
            "display name",
        )?;
        validate(
            description,
            DESCRIPTION_MAX,
            true,
            "description",
            "description",
        )?;
        self.set_annotations(
            index,
            &name,
            [
                (conventions.display_name_annotation.as_ref(), display_name),
                (conventions.description_annotation.as_ref(), description),
                (
                    conventions.icon_annotation.as_ref(),
                    icon.map(ProjectIcon::as_str),
                ),
            ],
            "already has these details.",
        )
    }

    /// Adds the label that warns at `restricted` (see [`project_namespace`]) to a project that
    /// has no warn label.
    #[expect(
        clippy::disallowed_methods,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    pub(crate) fn warn_restricted(&mut self) -> Result<(), PlanError> {
        let (index, name) = self.namespace_object()?;
        if !self.adopted(index)? {
            return Err(error(
                ErrorKind::Conflict,
                "not_adopted",
                format!("{name} is not a project; adopt it first."),
            ));
        }
        let current = self.current(index);
        let path = pointer(&["metadata", "labels", PodSecurityLevel::WARN]);
        if current.pointer(&path).is_some() {
            return Err(error(
                ErrorKind::Conflict,
                "already_warns",
                format!("{name} already has a Pod Security warn label."),
            ));
        }
        let operations = set_key(
            current,
            "labels",
            PodSecurityLevel::WARN,
            PodSecurityLevel::Restricted.as_str(),
        );
        self.patch(index, operations)
    }

    pub(crate) fn skip_suggestion(
        &mut self,
        rule: GapRule,
        about: &[String],
        skipped: bool,
    ) -> Result<(), PlanError> {
        let (index, name) = self.namespace_object()?;
        if !self.adopted(index)? {
            return Err(error(
                ErrorKind::Conflict,
                "not_adopted",
                format!("{name} is not a project; adopt it first."),
            ));
        }
        if rule.group() == GapGroup::Broken {
            return Err(error(
                ErrorKind::BadRequest,
                "suggestion_broken",
                format!("{rule} finds what does not work now, so it cannot be skipped."),
            ));
        }
        if let Some(object) = about.iter().find(|object| !is_object(object)) {
            return Err(error(
                ErrorKind::BadRequest,
                "suggestion_object",
                format!("{object:?} is not a kind and a name, such as Deployment/api."),
            ));
        }
        let annotations = meta_of(self.current(index))?.annotations;
        let mut kept = SkippedSuggestions::from_annotations(annotations.as_ref());
        for object in about {
            kept.set(rule, object, skipped);
        }
        self.set_annotations(
            index,
            &name,
            [(ANNOTATION_SKIPPED_SUGGESTIONS, kept.annotation().as_deref())],
            "already has these skipped suggestions.",
        )
    }

    pub(crate) fn build_limits(
        &mut self,
        memory: Option<&str>,
        cpu: Option<&str>,
    ) -> Result<(), PlanError> {
        let (index, name) = self.namespace_object()?;
        if !self.adopted(index)? {
            return Err(error(
                ErrorKind::Conflict,
                "not_adopted",
                format!("{name} is not a project; adopt it first."),
            ));
        }
        let memory = wanted(memory);
        let cpu = wanted(cpu);
        for (value, code, what) in [
            (memory, "build_memory", "build memory"),
            (cpu, "build_cpu", "build CPU"),
        ] {
            if value.is_some_and(|v| !is_build_quantity(v)) {
                return Err(error(
                    ErrorKind::BadRequest,
                    &format!("{code}_invalid"),
                    format!(
                        "The {what} is not an amount above zero; write it like 2Gi, 512Mi, 2 or 500m."
                    ),
                ));
            }
        }
        let capacity = self.input.cluster.node_capacity;
        if memory.is_some() || cpu.is_some() {
            match capacity {
                Some(capacity) => {
                    let over = |value: Option<&str>, limit: u64, bound: fn(&str) -> Option<u64>| {
                        value.and_then(bound).is_some_and(|n| n > limit)
                    };
                    if over(memory, capacity.memory_bytes, quantity::bytes) {
                        return Err(error(
                            ErrorKind::Invalid,
                            "build_memory_too_large",
                            format!(
                                "The build memory is more than the largest node has to give ({}).",
                                bytes_text(capacity.memory_bytes)
                            ),
                        ));
                    }
                    if over(cpu, capacity.cpu_millicores, quantity::millicores) {
                        return Err(error(
                            ErrorKind::Invalid,
                            "build_cpu_too_large",
                            format!(
                                "The build CPU is more than the largest node has to give ({}).",
                                cpu_text(capacity.cpu_millicores)
                            ),
                        ));
                    }
                }
                None => self.warnings.push(Warning::NodeCapacityUnknown),
            }
        }
        self.set_annotations(
            index,
            &name,
            [
                (ANNOTATION_BUILD_MEMORY, memory),
                (ANNOTATION_BUILD_CPU, cpu),
            ],
            "already has these build limits.",
        )
    }

    /// Sets each annotation to its value, or removes it when there is none; those already so
    /// are left alone, and nothing to change is `unchanged`.
    #[expect(
        clippy::disallowed_methods,
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    fn set_annotations<const N: usize>(
        &mut self,
        index: usize,
        name: &str,
        wanted: [(&str, Option<&str>); N],
        unchanged: &str,
    ) -> Result<(), PlanError> {
        let mut changed = false;
        for (key, value) in wanted {
            let current = self.current(index);
            let path = pointer(&["metadata", "annotations", key]);
            let before = current.pointer(&path).cloned();
            if before.as_ref().and_then(Value::as_str) == value {
                continue;
            }
            let operations = match (before, value) {
                (None, None) => continue,
                (Some(before), None) => vec![test(&path, before), remove(&path)],
                (Some(before), Some(value)) => {
                    vec![test(&path, before), replace(&path, json!(value))]
                }
                (None, Some(value)) => set_key(current, "annotations", key, value),
            };
            self.patch(index, operations)?;
            changed = true;
        }
        if changed {
            Ok(())
        } else {
            Err(error(
                ErrorKind::BadRequest,
                "unchanged",
                format!("{name} {unchanged}"),
            ))
        }
    }
}

/// Whether `text` is `Kind/name`, without a comma, which separates the skipped suggestions.
fn is_object(text: &str) -> bool {
    !text.contains(',')
        && text
            .split_once('/')
            .is_some_and(|(kind, name)| !(kind.is_empty() || name.is_empty() || name.contains('/')))
}

fn bytes_text(bytes: u64) -> String {
    const MI: u64 = 1 << 20;
    format!("{}Mi", bytes / MI)
}

fn cpu_text(millicores: u64) -> String {
    format!("{millicores}m")
}

/// A detail as asked: trimmed, and absent when blank.
fn wanted(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|v| !v.is_empty())
}

/// The display name `value` gives a project or a service, without the spaces around it; `None`
/// when that leaves nothing.
///
/// # Errors
///
/// `display_name_too_long` or `display_name_not_text`.
pub fn checked_display_name(value: Option<&str>) -> Result<Option<&str>, PlanError> {
    let name = wanted(value);
    validate(
        name,
        DISPLAY_NAME_MAX,
        false,
        "display_name",
        "display name",
    )?;
    Ok(name)
}

/// Refuses a detail longer than `max` characters, or with control characters (a description
/// may have line breaks).
fn validate(
    value: Option<&str>,
    max: usize,
    lines: bool,
    code: &str,
    what: &str,
) -> Result<(), PlanError> {
    let Some(value) = value else {
        return Ok(());
    };
    if value.chars().count() > max {
        return Err(error(
            ErrorKind::BadRequest,
            &format!("{code}_too_long"),
            format!("The {what} is longer than {max} characters."),
        ));
    }
    if value
        .chars()
        .any(|c| c.is_control() && !(lines && c == '\n'))
    {
        return Err(error(
            ErrorKind::BadRequest,
            &format!("{code}_not_text"),
            format!("The {what} has characters that are not text."),
        ));
    }
    Ok(())
}

/// The operations adding `key: value` to the metadata map `map` (`labels`, `annotations`), which
/// may not exist yet.
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
pub(crate) fn set_key(object: &Value, map: &str, key: &str, value: &str) -> Vec<PatchOperation> {
    let path = pointer(&["metadata", map]);
    if let Some(existing) = object.pointer(&path) {
        return vec![
            test(&path, existing.clone()),
            add(&pointer(&["metadata", map, key]), json!(value)),
        ];
    }
    // Without generation the patch already tests resourceVersion.
    let mut operations = Vec::new();
    if object.pointer("/metadata/generation").is_some()
        && let Some(version) = object.pointer("/metadata/resourceVersion")
    {
        operations.push(test("/metadata/resourceVersion", version.clone()));
    }
    operations.push(add(&path, json!({ key: value })));
    operations
}
