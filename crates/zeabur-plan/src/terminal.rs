//! What a terminal needs written first: a debug container in a pod whose image has no shell, and
//! a pod with `kubectl` and `helm` that act as the person.
//!
//! # Debug containers
//!
//! A container built without a shell (a distroless image [distroless]) cannot run one, so a
//! terminal goes into an *ephemeral container* added to the same pod [k8s-ephemeral]: a shell
//! image, sharing the target container's process namespace (`targetContainerName`), started with
//! standard input and a TTY so its own shell waits instead of exiting, as `kubectl debug -it`
//! adds one [kubectl-debug]. The terminal then runs a new shell in it through `pods/exec`, which
//! kube-apiserver and the kubelet allow for ephemeral containers as for any other, so a second
//! terminal does not need a second container. Kubernetes never removes an ephemeral container: it
//! stays in the pod's spec until the pod is replaced, which the plan says.
//!
//! It mounts the target's volumes where the target does, read-only where the target's are, so the
//! file manager reads and writes them through it at the same paths. A mount of part of a volume
//! (`subPath`, `subPathExpr`) is left out: the whole volume is not the target's to show.
//!
//! The container is Zeabur's when its name starts with [`DEBUG_PREFIX`] (an ephemeral container
//! has no labels). One that still runs, or is still starting, for the same target and with all of
//! those mounts is used again, and the plan then writes nothing.
//!
//! It runs as the target container's user where the pod or the container names one, so the
//! target's files (`/proc/1/root`) and processes are reachable without `CAP_SYS_PTRACE`
//! [proc-root]; with all capabilities dropped, no privilege escalation and the runtime's default
//! seccomp profile, it meets the `restricted` Pod Security Standard whenever the pod does
//! [k8s-pss].
//!
//! The write is a JSON Patch of the `ephemeralcontainers` subresource whose first operation tests
//! the pod's `uid`: the pod's `resourceVersion` moves with every status update and its spec cannot
//! change otherwise, so only a pod replaced since the plan makes it stale.
//!
//! # Cluster tools
//!
//! A pod with an image that has `kubectl` and `helm`, for a project or, opened by an
//! administrator, for the whole cluster ([`ToolsScope`]). All tools pods go in one namespace that
//! only Zeabur's own service account and cluster administrators can use (see `zeabur_api::tools`).
//! It has no service account token
//! (`automountServiceAccountToken: false`), runs as user 65532 with a read-only root file system,
//! no capabilities and the runtime's default seccomp profile, stops at its
//! `activeDeadlineSeconds`, and is labelled as Zeabur's tools pod for one person
//! ([`TOOLS_LABEL`], whose value is its scope, and [`TOOLS_PERSON_LABEL`]). Its home directory's
//! `.kube` is a memory-backed `emptyDir`; the credential is written there through the terminal's
//! exec stream when the terminal opens, never into the spec, an environment variable, a ConfigMap
//! or a Secret (see `zeabur_api::tools`). kube-apiserver's CA comes from the `kube-root-ca.crt`
//! ConfigMap that kube-controller-manager publishes in every namespace [k8s-root-ca].
//!
//! # References
//!
//! - [k8s-ephemeral] The Kubernetes Authors, "Ephemeral Containers," Kubernetes Documentation. <https://kubernetes.io/docs/concepts/workloads/pods/ephemeral-containers/>
//! - [kubectl-debug] The Kubernetes Authors, "Debugging with an ephemeral debug container," Kubernetes Documentation. <https://kubernetes.io/docs/tasks/debug/debug-application/debug-running-pod/#ephemeral-container>
//! - [distroless] Google, "Distroless container images." <https://github.com/GoogleContainerTools/distroless>
//! - [proc-root] M. Kerrisk, "`proc_pid_root(5)`," Linux man-pages. <https://man7.org/linux/man-pages/man5/proc_pid_root.5.html>
//! - [k8s-pss] The Kubernetes Authors, "Pod Security Standards," Kubernetes Documentation. <https://kubernetes.io/docs/concepts/security/pod-security-standards/>
//! - [k8s-root-ca] The Kubernetes Authors, "Root CA certificate ConfigMap," in "Managing Service Accounts," Kubernetes Documentation. <https://kubernetes.io/docs/reference/access-authn-authz/service-accounts-admin/#root-ca-certificate-configmap>
//!
//! [k8s-ephemeral]: https://kubernetes.io/docs/concepts/workloads/pods/ephemeral-containers/
//! [kubectl-debug]: https://kubernetes.io/docs/tasks/debug/debug-application/debug-running-pod/#ephemeral-container
//! [distroless]: https://github.com/GoogleContainerTools/distroless
//! [proc-root]: https://man7.org/linux/man-pages/man5/proc_pid_root.5.html
//! [k8s-pss]: https://kubernetes.io/docs/concepts/security/pod-security-standards/
//! [k8s-root-ca]: https://kubernetes.io/docs/reference/access-authn-authz/service-accounts-admin/#root-ca-certificate-configmap

use std::collections::BTreeMap;

use k8s_openapi::api::core::v1::{
    Capabilities, ConfigMapProjection, Container, ContainerStatus, EmptyDirVolumeSource, EnvVar,
    EphemeralContainer, KeyToPath, Pod, PodSecurityContext, PodSpec, ProjectedVolumeSource,
    ResourceRequirements, SeccompProfile, SecurityContext, Volume, VolumeMount, VolumeProjection,
};
use k8s_openapi::apimachinery::pkg::api::resource::Quantity;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use k8s_openapi::jiff::Timestamp;
use serde_json::{Value, json};
use zeabur_model::kernel::digest::{hex, sha256};
pub use zeabur_model::kernel::names::{
    Conventions, DEBUG_PREFIX, TOOLS_LABEL, TOOLS_PERSON_ANNOTATION, TOOLS_PERSON_LABEL,
    TOOLS_PREFIX, TOOLS_PROJECT_ANNOTATION,
};

use crate::change::{Plan, PlannedObject, Target, Warning, Write};
use crate::json::value_of;
use crate::plan::{ErrorKind, PlanError, error, shown, yaml};
use crate::rules::diff;

/// The tools pod's one container.
pub const TOOLS_CONTAINER: &str = "tools";
/// The tools container's home directory.
pub const TOOLS_HOME: &str = "/home/user";
/// Where the tools container finds kube-apiserver's CA.
pub const TOOLS_CA: &str = "/var/run/zeabur/kube-api/ca.crt";
/// The user the tools container runs as.
pub const TOOLS_USER: i64 = 65532;
/// The namespace `kubectl` starts in, in a cluster tools pod.
pub const CLUSTER_TOOLS_START: &str = "default";
/// The user a debug container runs as when the pod must not run as root and names no user.
const NOBODY: i64 = 65534;

/// A label value for a user name, which may hold characters a label cannot: the first 16
/// hexadecimal digits of its SHA-256.
#[must_use]
pub fn person_key(username: &str) -> String {
    hex(sha256(username.as_bytes()).get(..8).unwrap_or_default())
}

/// The state of a container, from the pod's status.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContainerState {
    /// Running.
    Running,
    /// Not started yet, with the kubelet's reason and message (`ErrImagePull`, …).
    Waiting {
        /// `state.waiting.reason`.
        reason: Option<String>,
        /// `state.waiting.message`.
        message: Option<String>,
    },
    /// Ended.
    Terminated {
        /// `state.terminated.reason`.
        reason: Option<String>,
        /// `state.terminated.exitCode`.
        exit_code: Option<i64>,
    },
    /// No status yet: the kubelet has not seen it.
    Unknown,
}

/// A debug container of Zeabur's in a pod.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DebugContainer {
    /// Its name.
    pub name: String,
    /// The container whose processes it shares.
    pub target: Option<String>,
    /// Its image.
    pub image: String,
    /// Where it mounts volumes.
    pub mounts: Vec<String>,
    /// Its state.
    pub state: ContainerState,
}

impl DebugContainer {
    /// Whether a terminal can use it now or once it starts.
    #[must_use]
    pub const fn usable(&self) -> bool {
        match self.state {
            ContainerState::Running | ContainerState::Waiting { .. } | ContainerState::Unknown => {
                true
            }
            ContainerState::Terminated { .. } => false,
        }
    }
}

fn container_state(status: Option<&ContainerStatus>) -> ContainerState {
    let Some(state) = status.and_then(|s| s.state.as_ref()) else {
        return ContainerState::Unknown;
    };
    if state.running.is_some() {
        ContainerState::Running
    } else if let Some(terminated) = &state.terminated {
        ContainerState::Terminated {
            reason: terminated.reason.clone(),
            exit_code: Some(i64::from(terminated.exit_code)),
        }
    } else if let Some(waiting) = &state.waiting {
        ContainerState::Waiting {
            reason: waiting.reason.clone(),
            message: waiting.message.clone(),
        }
    } else {
        ContainerState::Unknown
    }
}

/// Zeabur's debug containers in `pod`, in the order they were added.
#[must_use]
pub fn debug_containers(pod: &Pod) -> Vec<DebugContainer> {
    debug_containers_with(pod, &Conventions::ZEABUR)
}

/// [`debug_containers`], named by the debug prefix of `conventions`.
#[must_use]
pub fn debug_containers_with(pod: &Pod, conventions: &Conventions) -> Vec<DebugContainer> {
    let statuses = || {
        pod.status
            .iter()
            .flat_map(|s| s.ephemeral_container_statuses.iter().flatten())
    };
    pod.spec
        .iter()
        .flat_map(|s| s.ephemeral_containers.iter().flatten())
        .filter(|c| c.name.starts_with(conventions.debug_prefix.as_ref()))
        .map(|c| DebugContainer {
            name: c.name.clone(),
            target: c.target_container_name.clone(),
            image: c.image.clone().unwrap_or_default(),
            mounts: c
                .volume_mounts
                .iter()
                .flatten()
                .map(|m| m.mount_path.clone())
                .collect(),
            state: container_state(statuses().find(|s| s.name == c.name)),
        })
        .collect()
}

/// The container `asked` for in `pod`, or its default: the one its
/// `kubectl.kubernetes.io/default-container` annotation names, or its first.
///
/// # Errors
///
/// When the pod has no such container, or none.
pub fn target_container(pod: &Pod, asked: Option<&str>) -> Result<String, PlanError> {
    let pod_name = pod.metadata.name.as_deref().unwrap_or_default();
    let containers: Vec<&str> = pod
        .spec
        .iter()
        .flat_map(|s| &s.containers)
        .map(|c| c.name.as_str())
        .collect();
    if let Some(asked) = asked {
        return if containers.contains(&asked) {
            Ok(asked.to_owned())
        } else {
            Err(error(
                ErrorKind::NotFound,
                "no_such_container",
                format!("Pod {pod_name} has no container {asked}."),
            ))
        };
    }
    pod.metadata
        .annotations
        .as_ref()
        .and_then(|a| a.get("kubectl.kubernetes.io/default-container"))
        .map(String::as_str)
        .filter(|d| containers.contains(d))
        .or_else(|| containers.first().copied())
        .map(str::to_owned)
        .ok_or_else(|| {
            error(
                ErrorKind::NotFound,
                "no_such_container",
                format!("Pod {pod_name} has no containers."),
            )
        })
}

/// The first of the pod's containers named `target`.
fn target_of<'a>(pod: &'a Pod, target: &str) -> Option<&'a Container> {
    pod.spec
        .iter()
        .flat_map(|s| &s.containers)
        .find(|c| c.name == target)
}

/// The volume mounts of a debug container for `target` in `pod` (see the module documentation).
fn debug_mounts(pod: &Pod, target: &str) -> Vec<VolumeMount> {
    target_of(pod, target)
        .into_iter()
        .flat_map(|c| c.volume_mounts.iter().flatten())
        .filter(|m| m.sub_path.is_none() && m.sub_path_expr.is_none())
        .map(|m| VolumeMount {
            name: m.name.clone(),
            mount_path: m.mount_path.clone(),
            read_only: (m.read_only == Some(true)).then_some(true),
            ..VolumeMount::default()
        })
        .collect()
}

/// A debug container of Zeabur's in `pod` that runs or is starting for `target` with `mounts`.
fn reusable(
    pod: &Pod,
    target: &str,
    mounts: &[VolumeMount],
    image: &str,
    conventions: &Conventions,
) -> Option<DebugContainer> {
    let mounted = |c: &DebugContainer| mounts.iter().all(|m| c.mounts.contains(&m.mount_path));
    debug_containers_with(pod, conventions)
        .into_iter()
        .find(|c| {
            c.usable()
                && (c.state == ContainerState::Running || c.image == image)
                && c.target.as_deref() == Some(target)
                && mounted(c)
        })
}

/// The ephemeral container `name` for `target` in `pod`.
fn debug_spec(
    pod: &Pod,
    name: &str,
    image: &str,
    target: &str,
    mounts: Vec<VolumeMount>,
) -> EphemeralContainer {
    EphemeralContainer {
        name: name.to_owned(),
        image: Some(image.to_owned()),
        image_pull_policy: Some("IfNotPresent".to_owned()),
        command: Some(vec!["sh".to_owned()]),
        stdin: Some(true),
        tty: Some(true),
        target_container_name: Some(target.to_owned()),
        termination_message_policy: Some("File".to_owned()),
        security_context: Some(debug_security_context(pod, target)),
        volume_mounts: (!mounts.is_empty()).then_some(mounts),
        ..EphemeralContainer::default()
    }
}

/// The security context of a debug container for `target` in `pod` (see the module
/// documentation).
fn debug_security_context(pod: &Pod, target: &str) -> SecurityContext {
    let container = target_of(pod, target).and_then(|c| c.security_context.as_ref());
    let shared = pod.spec.as_ref().and_then(|s| s.security_context.as_ref());
    let non_root = container
        .and_then(|c| c.run_as_non_root)
        .or_else(|| shared.and_then(|c| c.run_as_non_root))
        == Some(true);
    let user = container
        .and_then(|c| c.run_as_user)
        .or_else(|| shared.and_then(|c| c.run_as_user))
        .or_else(|| non_root.then_some(NOBODY));
    SecurityContext {
        allow_privilege_escalation: Some(false),
        capabilities: Some(drop_all()),
        seccomp_profile: Some(runtime_default()),
        run_as_user: user,
        run_as_non_root: user.filter(|u| *u != 0).map(|_| true),
        run_as_group: container
            .and_then(|c| c.run_as_group)
            .or_else(|| shared.and_then(|c| c.run_as_group)),
        ..SecurityContext::default()
    }
}

/// The plan that adds a debug container with `image` for `asked` (or the default container).
///
/// When one of Zeabur's still serves that container, the plan writes nothing and says so
/// ([`Warning::DebugContainerReused`]). `made_at` names the new container, so the plan and its
/// apply name it alike.
///
/// # Errors
///
/// When the pod has no such container, or has stopped.
pub fn debug_container(
    pod: &Pod,
    asked: Option<&str>,
    image: &str,
    made_at: &str,
) -> Result<Plan, PlanError> {
    debug_container_with(pod, asked, image, made_at, &Conventions::ZEABUR)
}

/// [`debug_container`], named by the debug prefix of `conventions`.
///
/// # Errors
///
/// When the pod has no such container, or has stopped.
pub fn debug_container_with(
    pod: &Pod,
    asked: Option<&str>,
    image: &str,
    made_at: &str,
    conventions: &Conventions,
) -> Result<Plan, PlanError> {
    let pod_name = pod.metadata.name.clone().unwrap_or_default();
    let target = target_container(pod, asked)?;
    if matches!(
        pod.status.as_ref().and_then(|s| s.phase.as_deref()),
        Some("Succeeded" | "Failed")
    ) {
        return Err(error(
            ErrorKind::Conflict,
            "pod_stopped",
            format!("Pod {pod_name} has stopped, so no container can start in it."),
        ));
    }
    let mounts = debug_mounts(pod, &target);
    if let Some(reused) = reusable(pod, &target, &mounts, image, conventions) {
        return Ok(Plan {
            objects: Vec::new(),
            impact: Vec::new(),
            warnings: vec![Warning::DebugContainerReused {
                pod: pod_name,
                container: reused.name,
                target,
            }],
        });
    }
    let uid = pod.metadata.uid.as_deref().unwrap_or_default();
    let digest = sha256(format!("{uid}\n{target}\n{made_at}").as_bytes());
    let prefix = &conventions.debug_prefix;
    let name = format!("{prefix}{}", hex(digest.get(..3).unwrap_or_default()));
    let container = debug_spec(pod, &name, image, &target, mounts);
    let existing = pod
        .spec
        .as_ref()
        .and_then(|s| s.ephemeral_containers.as_ref());
    let mut operations = vec![json!({"op": "test", "path": "/metadata/uid", "value": uid})];
    match existing {
        Some(list) => {
            operations.push(
                json!({"op": "test", "path": "/spec/ephemeralContainers", "value": value_of(list)}),
            );
            operations.push(
                json!({"op": "add", "path": "/spec/ephemeralContainers/-", "value": value_of(&container)}),
            );
        }
        None => {
            operations.push(
                json!({"op": "add", "path": "/spec/ephemeralContainers", "value": [value_of(&container)]}),
            );
        }
    }
    let mut changed = pod.clone();
    changed
        .spec
        .get_or_insert_default()
        .ephemeral_containers
        .get_or_insert_default()
        .push(container);
    let before_value = value_of(pod);
    let after = value_of(&changed);
    let before = shown(&before_value);
    let shown_after = shown(&after);
    Ok(Plan {
        objects: vec![PlannedObject {
            target: Target::of::<Pod>(&pod_name),
            before_yaml: yaml(Some(&before)),
            after_yaml: yaml(Some(&shown_after)),
            changes: diff(Some(&before_value), &after),
            before: Some(before),
            after: Some(shown_after),
            owners: Vec::new(),
            resource_version: pod.metadata.resource_version.clone(),
            uid: pod.metadata.uid.clone(),
            write: Write::EphemeralContainers { operations },
            change: None,
            warnings: Vec::new(),
            waits: false,
            raw_before: None,
            fills: Vec::new(),
            after_from_dry_run: false,
            conflicts: Vec::new(),
        }],
        impact: Vec::new(),
        warnings: vec![Warning::DebugContainerStays {
            pod: pod_name,
            container: name,
            target,
            image: image.to_owned(),
        }],
    })
}

/// The requests and limits of the tools container, as quantities by resource.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolsResources {
    /// `resources.requests`.
    pub requests: BTreeMap<String, String>,
    /// `resources.limits`.
    pub limits: BTreeMap<String, String>,
}

impl Default for ToolsResources {
    /// Enough for `kubectl` and `helm` on a large cluster's discovery, little when idle.
    fn default() -> Self {
        let quantities = |pairs: [(&str, &str); 2]| {
            pairs
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect()
        };
        Self {
            requests: quantities([("cpu", "10m"), ("memory", "64Mi")]),
            limits: quantities([("cpu", "1"), ("memory", "512Mi")]),
        }
    }
}

/// What a tools pod is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolsScope<'a> {
    /// The project it is opened from.
    Project(&'a str),
    /// The whole cluster, for an administrator.
    Cluster,
}

impl<'a> ToolsScope<'a> {
    /// The value of the tools label ([`TOOLS_LABEL`]) on its pods.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Project(_) => "true",
            Self::Cluster => "cluster",
        }
    }

    /// The namespace `kubectl` starts in.
    #[must_use]
    pub const fn start(self) -> &'a str {
        match self {
            Self::Project(project) => project,
            Self::Cluster => CLUSTER_TOOLS_START,
        }
    }
}

/// What a tools pod is made from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolsPod<'a> {
    /// The namespace it goes in.
    pub namespace: &'a str,
    /// What it is for.
    pub scope: ToolsScope<'a>,
    /// The person's user name.
    pub person: &'a str,
    /// When that credential expires; `None` when Zeabur does not know.
    pub credential_expires_at: Option<Timestamp>,
    /// The image, with `kubectl` and `helm`.
    pub image: &'a str,
    /// `activeDeadlineSeconds`.
    pub deadline_seconds: i64,
    /// How long after its last terminal closes the pod is deleted.
    pub grace_seconds: i64,
    /// Its container's requests and limits.
    pub resources: &'a ToolsResources,
}

/// Whether `pod` is a tools pod for `scope` of the person whose [`person_key`] is `key`.
#[must_use]
pub fn is_tools_pod_of(pod: &Pod, key: &str, scope: ToolsScope<'_>) -> bool {
    is_tools_pod_of_with(pod, key, scope, &Conventions::ZEABUR)
}

/// [`is_tools_pod_of`] by the tools labels of `conventions`.
#[must_use]
pub fn is_tools_pod_of_with(
    pod: &Pod,
    key: &str,
    scope: ToolsScope<'_>,
    conventions: &Conventions,
) -> bool {
    let label = |name: &str| {
        pod.metadata
            .labels
            .as_ref()
            .and_then(|l| l.get(name))
            .map(String::as_str)
    };
    let project = pod
        .metadata
        .annotations
        .as_ref()
        .and_then(|a| a.get(&*conventions.tools_project_annotation))
        .map(String::as_str);
    let same_project = match scope {
        ToolsScope::Project(wanted) => project == Some(wanted),
        ToolsScope::Cluster => true,
    };
    label(&conventions.tools_label) == Some(scope.label())
        && label(&conventions.tools_person_label) == Some(key)
        && same_project
}

/// The tools pod `request` describes, as it is created.
#[must_use]
#[expect(
    clippy::disallowed_types,
    reason = "write bodies and JSON Patch operations are raw JSON"
)]
pub fn tools_pod_body(request: &ToolsPod<'_>) -> Value {
    tools_pod_body_with(request, &Conventions::ZEABUR)
}

/// [`tools_pod_body`] under the names and labels of `conventions`.
#[must_use]
#[expect(
    clippy::too_many_lines,
    reason = "one object literal, read top to bottom"
)]
#[expect(
    clippy::disallowed_types,
    reason = "write bodies and JSON Patch operations are raw JSON"
)]
pub fn tools_pod_body_with(request: &ToolsPod<'_>, conventions: &Conventions) -> Value {
    let key = person_key(request.person);
    let generate_name = tools_pod_prefix(request, conventions);
    let home = TOOLS_HOME;
    let mut annotations = BTreeMap::from([(
        conventions.tools_person_annotation.to_string(),
        request.person.to_owned(),
    )]);
    let mut labels = BTreeMap::from([
        (
            "app.kubernetes.io/name".to_owned(),
            conventions.tools_prefix.trim_end_matches('-').to_owned(),
        ),
        (
            "app.kubernetes.io/managed-by".to_owned(),
            conventions.field_manager.to_string(),
        ),
        (
            conventions.tools_label.to_string(),
            request.scope.label().to_owned(),
        ),
        (conventions.tools_person_label.to_string(), key),
    ]);
    if let ToolsScope::Project(project) = request.scope {
        annotations.insert(
            conventions.tools_project_annotation.to_string(),
            project.to_owned(),
        );
        labels.insert(conventions.project_label.to_string(), project.to_owned());
    }
    let quantities = |map: &BTreeMap<String, String>| {
        map.iter()
            .map(|(k, v)| (k.clone(), Quantity(v.clone())))
            .collect()
    };
    let env = |name: &str, value: String| EnvVar {
        name: name.to_owned(),
        value: Some(value),
        value_from: None,
    };
    let mount = |name: &str, path: String, read_only: bool| VolumeMount {
        name: name.to_owned(),
        mount_path: path,
        read_only: read_only.then_some(true),
        ..VolumeMount::default()
    };
    let scratch = |name: &str, medium: Option<&str>, size: &str| Volume {
        name: name.to_owned(),
        empty_dir: Some(EmptyDirVolumeSource {
            medium: medium.map(str::to_owned),
            size_limit: Some(Quantity(size.to_owned())),
        }),
        ..Volume::default()
    };
    value_of(&Pod {
        metadata: ObjectMeta {
            generate_name: Some(generate_name),
            namespace: Some(request.namespace.to_owned()),
            labels: Some(labels),
            annotations: Some(annotations),
            ..ObjectMeta::default()
        },
        spec: Some(PodSpec {
            automount_service_account_token: Some(false),
            enable_service_links: Some(false),
            restart_policy: Some("Never".to_owned()),
            active_deadline_seconds: Some(request.deadline_seconds),
            termination_grace_period_seconds: Some(5),
            security_context: Some(PodSecurityContext {
                run_as_user: Some(TOOLS_USER),
                run_as_group: Some(TOOLS_USER),
                run_as_non_root: Some(true),
                fs_group: Some(TOOLS_USER),
                seccomp_profile: Some(runtime_default()),
                ..PodSecurityContext::default()
            }),
            containers: vec![Container {
                name: TOOLS_CONTAINER.to_owned(),
                image: Some(request.image.to_owned()),
                image_pull_policy: Some("IfNotPresent".to_owned()),
                command: Some(vec![
                    "sleep".to_owned(),
                    request.deadline_seconds.to_string(),
                ]),
                working_dir: Some(home.to_owned()),
                env: Some(vec![
                    env("HOME", home.to_owned()),
                    env("KUBECONFIG", format!("{home}/.kube/config")),
                    env("KUBECACHEDIR", format!("{home}/.cache/kube")),
                    env(
                        "PATH",
                        format!(
                            "{home}/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"
                        ),
                    ),
                ]),
                resources: Some(ResourceRequirements {
                    requests: Some(quantities(&request.resources.requests)),
                    limits: Some(quantities(&request.resources.limits)),
                    ..ResourceRequirements::default()
                }),
                security_context: Some(SecurityContext {
                    allow_privilege_escalation: Some(false),
                    read_only_root_filesystem: Some(true),
                    run_as_non_root: Some(true),
                    capabilities: Some(drop_all()),
                    ..SecurityContext::default()
                }),
                volume_mounts: Some(vec![
                    mount("home", home.to_owned(), false),
                    mount("credential", format!("{home}/.kube"), false),
                    mount("tmp", "/tmp".to_owned(), false),
                    mount("kube-api", "/var/run/zeabur/kube-api".to_owned(), true),
                ]),
                ..Container::default()
            }],
            volumes: Some(vec![
                scratch("home", None, "256Mi"),
                scratch("credential", Some("Memory"), "1Mi"),
                scratch("tmp", None, "256Mi"),
                Volume {
                    name: "kube-api".to_owned(),
                    projected: Some(ProjectedVolumeSource {
                        default_mode: Some(0o444),
                        sources: Some(vec![VolumeProjection {
                            config_map: Some(ConfigMapProjection {
                                name: "kube-root-ca.crt".to_owned(),
                                items: Some(vec![KeyToPath {
                                    key: "ca.crt".to_owned(),
                                    path: "ca.crt".to_owned(),
                                    mode: None,
                                }]),
                                optional: None,
                            }),
                            ..VolumeProjection::default()
                        }]),
                    }),
                    ..Volume::default()
                },
            ]),
            ..PodSpec::default()
        }),
        ..Pod::default()
    })
}

fn runtime_default() -> SeccompProfile {
    SeccompProfile {
        type_: "RuntimeDefault".to_owned(),
        localhost_profile: None,
    }
}

fn drop_all() -> Capabilities {
    Capabilities {
        add: None,
        drop: Some(vec!["ALL".to_owned()]),
    }
}

/// The `generateName` of the tools pod `request` describes.
fn tools_pod_prefix(request: &ToolsPod<'_>, conventions: &Conventions) -> String {
    format!(
        "{}{}-",
        conventions.tools_prefix,
        person_key(request.person)
    )
}

/// The plan that creates the tools pod `request` describes.
#[must_use]
pub fn tools_pod(request: &ToolsPod<'_>) -> Plan {
    tools_pod_with(request, &Conventions::ZEABUR)
}

/// [`tools_pod`] under the names and labels of `conventions`.
#[must_use]
pub fn tools_pod_with(request: &ToolsPod<'_>, conventions: &Conventions) -> Plan {
    let body = tools_pod_body_with(request, conventions);
    // kube-apiserver adds the suffix that makes the name, so the plan names the prefix.
    let name = tools_pod_prefix(request, conventions);
    let after = shown(&body);
    Plan {
        objects: vec![PlannedObject {
            target: Target::of::<Pod>(&name),
            before: None,
            before_yaml: None,
            after_yaml: yaml(Some(&after)),
            after: Some(after),
            changes: diff(None, &body),
            owners: Vec::new(),
            resource_version: None,
            uid: None,
            write: Write::create(body),
            change: None,
            warnings: Vec::new(),
            waits: false,
            raw_before: None,
            fills: Vec::new(),
            after_from_dry_run: false,
            conflicts: Vec::new(),
        }],
        impact: Vec::new(),
        warnings: vec![Warning::ToolsPod {
            namespace: request.namespace.to_owned(),
            image: request.image.to_owned(),
            person: request.person.to_owned(),
            credential_expires_at: request.credential_expires_at,
            deadline_seconds: request.deadline_seconds,
            grace_seconds: request.grace_seconds,
        }],
    }
}

/// The plan when the person's tools pod `pod` in `namespace` is still there: nothing to write.
#[must_use]
pub fn tools_pod_reused(namespace: &str, pod: &str) -> Plan {
    Plan {
        objects: Vec::new(),
        impact: Vec::new(),
        warnings: vec![Warning::ToolsPodReused {
            namespace: namespace.to_owned(),
            pod: pod.to_owned(),
        }],
    }
}

#[cfg(test)]
mod tests {
    use zeabur_model::kernel::names::LABEL_PROJECT;

    use super::*;

    fn pod() -> Pod {
        serde_json::from_value(json!({
            "apiVersion": "v1", "kind": "Pod",
            "metadata": {"name": "ksm-1", "namespace": "monitoring", "uid": "u-1",
                         "resourceVersion": "7"},
            "spec": {
                "securityContext": {"runAsNonRoot": true},
                "containers": [
                    {"name": "kube-state-metrics", "image": "ksm:2.15",
                     "securityContext": {"runAsUser": 65534, "readOnlyRootFilesystem": true},
                     "volumeMounts": [
                        {"name": "data", "mountPath": "/data"},
                        {"name": "config", "mountPath": "/etc/ksm", "readOnly": true},
                        {"name": "data", "mountPath": "/var/log/ksm", "subPath": "logs"}
                     ]},
                    {"name": "sidecar", "image": "side:1"}
                ]
            },
            "status": {"phase": "Running"}
        }))
        .unwrap()
    }

    /// The JSON Patch operations of `plan`'s one write.
    fn operations(plan: &Plan) -> &[Value] {
        let Write::EphemeralContainers { operations } = &plan.objects[0].write else {
            panic!("{:?}", plan.objects[0].write)
        };
        operations
    }

    /// An operation of a JSON Patch, without its value.
    #[derive(serde::Deserialize)]
    struct Step {
        op: String,
        path: String,
    }

    /// The debug container `plan` adds: the last one of the pod it leaves.
    fn added(plan: &Plan) -> EphemeralContainer {
        let after: Pod = serde_json::from_value(plan.objects[0].after.clone().unwrap()).unwrap();
        after
            .spec
            .unwrap()
            .ephemeral_containers
            .unwrap()
            .pop()
            .unwrap()
    }

    fn statuses(list: Value) -> Option<Vec<ContainerStatus>> {
        serde_json::from_value(list).unwrap()
    }

    fn mount(name: &str, path: &str, read_only: Option<bool>) -> VolumeMount {
        VolumeMount {
            name: name.to_owned(),
            mount_path: path.to_owned(),
            read_only,
            ..VolumeMount::default()
        }
    }

    #[test]
    fn a_debug_container_shares_the_targets_processes_and_runs_as_its_user() {
        let plan = debug_container(&pod(), None, "busybox:1.37.0", "2026-10-21T00:00:00Z").unwrap();
        assert_eq!(
            operations(&plan).first(),
            Some(&json!({"op": "test", "path": "/metadata/uid", "value": "u-1"}))
        );
        let added = added(&plan);
        assert!(added.name.starts_with(DEBUG_PREFIX));
        assert_eq!(
            added.target_container_name.as_deref(),
            Some("kube-state-metrics")
        );
        assert_eq!(added.stdin, Some(true));
        assert_eq!(added.tty, Some(true));
        assert_eq!(added.image.as_deref(), Some("busybox:1.37.0"));
        let context = added.security_context.unwrap();
        assert_eq!(context.run_as_user, Some(65534));
        assert_eq!(context.run_as_non_root, Some(true));
        assert_eq!(context.allow_privilege_escalation, Some(false));
        assert_eq!(
            context.capabilities.unwrap().drop,
            Some(vec!["ALL".to_owned()])
        );
        assert!(matches!(
            plan.warnings.as_slice(),
            [Warning::DebugContainerStays { target, .. }] if target == "kube-state-metrics"
        ));
    }

    #[test]
    fn a_debug_container_mounts_the_targets_whole_volumes_where_it_does() {
        let plan = debug_container(&pod(), None, "b", "t").unwrap();
        assert_eq!(
            added(&plan).volume_mounts,
            Some(vec![
                mount("data", "/data", None),
                mount("config", "/etc/ksm", Some(true)),
            ])
        );
        let plan = debug_container(&pod(), Some("sidecar"), "b", "t").unwrap();
        assert_eq!(added(&plan).volume_mounts, None);
    }

    #[test]
    fn a_pod_that_must_not_run_as_root_and_names_no_user_gets_nobody() {
        let mut pod = pod();
        pod.spec.as_mut().unwrap().containers[1].name = "only".to_owned();
        let plan = debug_container(&pod, Some("only"), "busybox:1.37.0", "t").unwrap();
        assert_eq!(
            added(&plan).security_context.unwrap().run_as_user,
            Some(NOBODY)
        );
    }

    #[test]
    fn the_plan_and_its_apply_name_the_container_alike_and_another_plan_does_not() {
        let name = |made_at| added(&debug_container(&pod(), None, "b", made_at).unwrap()).name;
        assert_eq!(name("t1"), name("t1"));
        assert_ne!(name("t1"), name("t2"));
    }

    #[test]
    fn a_starting_debug_container_must_match_the_requested_image() {
        let mut pod = pod();
        let first = debug_container(&pod, None, "old", "first").unwrap();
        let container = added(&first);
        let name = container.name.clone();
        pod.spec.as_mut().unwrap().ephemeral_containers = Some(vec![container]);
        for state in [
            json!({}),
            json!({"waiting": {"reason": "ImagePullBackOff"}}),
        ] {
            pod.status.as_mut().unwrap().ephemeral_container_statuses = statuses(json!([{
                "name": name, "image": "old", "imageID": "", "ready": false,
                "restartCount": 0, "state": state
            }]));
            let retry = debug_container(&pod, None, "new", "retry").unwrap();
            assert_eq!(added(&retry).image.as_deref(), Some("new"));
        }
        pod.status.as_mut().unwrap().ephemeral_container_statuses = statuses(json!([{
            "name": name, "image": "old", "imageID": "", "ready": true,
            "restartCount": 0, "state": {"running": {}}
        }]));
        let running = debug_container(&pod, None, "new", "retry").unwrap();
        assert!(matches!(running.warnings.as_slice(),
            [Warning::DebugContainerReused { container, .. }] if *container == name));
    }

    #[test]
    fn a_running_or_starting_debug_container_for_the_target_is_used_again() {
        let mut pod = pod();
        let mounts = json!([{"name": "data", "mountPath": "/data"},
                            {"name": "config", "mountPath": "/etc/ksm"}]);
        pod.spec.as_mut().unwrap().ephemeral_containers = serde_json::from_value(json!([
            {"name": "zeabur-debug-aaaaaa", "image": "b", "targetContainerName": "sidecar"},
            {"name": "zeabur-debug-cccccc", "image": "b", "targetContainerName": "kube-state-metrics"},
            {"name": "zeabur-debug-bbbbbb", "image": "b", "targetContainerName": "kube-state-metrics",
             "volumeMounts": mounts},
            {"name": "debugger-x", "image": "b", "targetContainerName": "kube-state-metrics"}
        ]))
        .unwrap();
        pod.status.as_mut().unwrap().ephemeral_container_statuses = statuses(json!([
            {"name": "zeabur-debug-bbbbbb", "image": "b", "imageID": "", "ready": false,
             "restartCount": 0, "state": {"waiting": {"reason": "ContainerCreating"}}}
        ]));
        let plan = debug_container(&pod, None, "b", "t").unwrap();
        assert_eq!(plan.objects, []);
        assert!(matches!(
            plan.warnings.as_slice(),
            [Warning::DebugContainerReused { container, .. }] if container == "zeabur-debug-bbbbbb"
        ));

        pod.status.as_mut().unwrap().ephemeral_container_statuses = statuses(json!([
            {"name": "zeabur-debug-bbbbbb", "image": "b", "imageID": "", "ready": false,
             "restartCount": 0,
             "state": {"terminated": {"reason": "Completed", "exitCode": 0}}}
        ]));
        let plan = debug_container(&pod, None, "b", "t").unwrap();
        let steps: Vec<Step> =
            serde_json::from_value(Value::Array(operations(&plan).to_vec())).unwrap();
        let steps: Vec<_> = steps
            .iter()
            .map(|s| (s.op.as_str(), s.path.as_str()))
            .collect();
        assert_eq!(
            steps,
            [
                ("test", "/metadata/uid"),
                ("test", "/spec/ephemeralContainers"),
                ("add", "/spec/ephemeralContainers/-"),
            ]
        );
    }

    #[test]
    fn a_stopped_pod_or_an_unknown_container_is_refused() {
        let mut stopped = pod();
        stopped.status.as_mut().unwrap().phase = Some("Succeeded".to_owned());
        assert_eq!(
            debug_container(&stopped, None, "b", "t").unwrap_err().code,
            "pod_stopped"
        );
        assert_eq!(
            debug_container(&pod(), Some("nope"), "b", "t")
                .unwrap_err()
                .code,
            "no_such_container"
        );
    }

    fn tools(person: &str) -> ToolsPod<'static> {
        ToolsPod {
            namespace: "zeabur-terminals",
            scope: ToolsScope::Project("shop"),
            person: Box::leak(person.to_owned().into_boxed_str()),
            credential_expires_at: Some("2026-10-21T00:10:00Z".parse().unwrap()),
            image: "alpine/k8s:1.36.5",
            deadline_seconds: 1800,
            grace_seconds: 60,
            resources: Box::leak(Box::new(ToolsResources::default())),
        }
    }

    #[test]
    fn a_tools_pod_has_no_service_account_token_and_no_privileges() {
        let body = tools_pod_body(&tools("alice@example.com"));
        let spec = &body["spec"];
        assert_eq!(spec["automountServiceAccountToken"], false);
        assert_eq!(spec["activeDeadlineSeconds"], 1800);
        assert_eq!(spec["securityContext"]["runAsNonRoot"], true);
        assert_eq!(
            spec["securityContext"]["seccompProfile"]["type"],
            "RuntimeDefault"
        );
        let container = &spec["containers"][0];
        assert_eq!(container["securityContext"]["readOnlyRootFilesystem"], true);
        assert_eq!(
            container["securityContext"]["allowPrivilegeEscalation"],
            false
        );
        assert_eq!(
            container["securityContext"]["capabilities"]["drop"],
            json!(["ALL"])
        );
        let credential = spec["volumes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["name"] == "credential")
            .unwrap();
        assert_eq!(credential["emptyDir"]["medium"], "Memory");
        assert!(
            container["volumeMounts"]
                .as_array()
                .unwrap()
                .iter()
                .any(|m| m["name"] == "credential" && m["mountPath"] == "/home/user/.kube")
        );
        let shop = ToolsScope::Project("shop");
        let body: Pod = serde_json::from_value(body).unwrap();
        assert!(is_tools_pod_of(
            &body,
            &person_key("alice@example.com"),
            shop
        ));
        assert!(!is_tools_pod_of(
            &body,
            &person_key("bob@example.com"),
            shop
        ));
        assert!(!is_tools_pod_of(
            &body,
            &person_key("alice@example.com"),
            ToolsScope::Cluster
        ));
        assert!(!is_tools_pod_of(
            &body,
            &person_key("alice@example.com"),
            ToolsScope::Project("blog")
        ));
    }

    #[test]
    fn a_tools_plan_says_who_it_acts_as() {
        let plan = tools_pod(&tools("alice"));
        assert!(matches!(&plan.objects[0].write, Write::Create { .. }));
        assert!(matches!(
            plan.warnings.as_slice(),
            [Warning::ToolsPod { person, namespace, deadline_seconds: 1800, .. }]
                if person == "alice" && namespace == "zeabur-terminals"
        ));
    }

    #[test]
    fn a_project_tools_pod_can_be_listed_by_the_project_label() {
        let body = tools_pod_body(&tools("alice"));
        assert_eq!(body["metadata"]["labels"][LABEL_PROJECT], "shop");
    }

    #[test]
    fn a_cluster_tools_pod_names_no_project_and_is_not_a_projects() {
        let request = ToolsPod {
            scope: ToolsScope::Cluster,
            ..tools("alice")
        };
        let body = tools_pod_body(&request);
        assert_eq!(body["metadata"]["labels"][TOOLS_LABEL], "cluster");
        assert!(body["metadata"]["labels"].get(LABEL_PROJECT).is_none());
        assert!(
            body["metadata"]["annotations"]
                .get(TOOLS_PROJECT_ANNOTATION)
                .is_none()
        );
        let key = person_key("alice");
        let body: Pod = serde_json::from_value(body).unwrap();
        assert!(is_tools_pod_of(&body, &key, ToolsScope::Cluster));
        assert!(!is_tools_pod_of(&body, &key, ToolsScope::Project("shop")));
        assert_eq!(ToolsScope::Cluster.start(), "default");
        assert_eq!(ToolsScope::Project("shop").start(), "shop");
    }

    #[test]
    fn other_conventions_name_and_label_their_own_pods_and_containers() {
        let conventions = Conventions {
            field_manager: "example".into(),
            debug_prefix: "example-debug-".into(),
            tools_prefix: "example-tools-".into(),
            tools_label: "example.com/tools".into(),
            tools_person_label: "example.com/tools-person".into(),
            tools_person_annotation: "example.com/person".into(),
            tools_project_annotation: "example.com/project".into(),
            ..Conventions::default()
        };
        let body = tools_pod_body_with(&tools("alice"), &conventions);
        let meta = &body["metadata"];
        assert!(
            meta["generateName"]
                .as_str()
                .unwrap()
                .starts_with("example-tools-")
        );
        assert_eq!(meta["labels"]["app.kubernetes.io/name"], "example-tools");
        assert_eq!(meta["labels"]["app.kubernetes.io/managed-by"], "example");
        assert_eq!(meta["labels"]["example.com/tools"], "true");
        assert_eq!(meta["annotations"]["example.com/person"], "alice");
        assert!(meta["labels"].get(TOOLS_LABEL).is_none());
        let key = person_key("alice");
        let shop = ToolsScope::Project("shop");
        let body: Pod = serde_json::from_value(body).unwrap();
        assert!(is_tools_pod_of_with(&body, &key, shop, &conventions));
        assert!(!is_tools_pod_of(&body, &key, shop));

        let plan = debug_container_with(&pod(), None, "b", "t", &conventions).unwrap();
        assert!(added(&plan).name.starts_with("example-debug-"));
    }
}
