//! A root shell on a node, as `kubectl debug node/<node> -it --profile=sysadmin` followed by
//! `nsenter` gives one [kubectl-debug-node].
//!
//! A pod is pinned to the node (`nodeName`, so the scheduler, a cordon and taints do not keep it
//! off) and tolerates every taint; it is privileged and shares the host's process, network and IPC
//! namespaces, as the `sysadmin` profile makes it [kubectl-profiles]. The terminal runs
//! [`command`] in it through `pods/exec`, which enters the mount, UTS, IPC, network and process
//! namespaces of the host's PID 1 [nsenter] and starts a login shell there, with the environment
//! variable [`MARKER`] naming the pod.
//!
//! # It ends with the session
//!
//! Zeabur deletes the pod when the terminal closes. In case Zeabur or the browser is gone first,
//! the container's own command ([`WATCH`]) ends it too: it waits [`FIRST_SESSION_SECONDS`] for a
//! process whose environment holds this pod's [`MARKER`] (`hostPID` shows it every process of the
//! host, a shell's children included), then exits once there is none. The value is the pod's name
//! between slashes, which no pod name holds, so another pod's shell or any other process cannot
//! keep it running. `restartPolicy` is `Never`: the pod completes, and nothing can enter it again.
//! `activeDeadlineSeconds` ([`DEADLINE_SECONDS`]) stops it in any case.
//!
//! # Only cluster administrators
//!
//! Such a pod is refused by the `baseline` and `restricted` Pod Security Standards [k8s-pss], so
//! it goes in a namespace of its own, [`NAMESPACE`], whose `enforce` level is `privileged`
//! [k8s-psa-labels]. Whoever may create pods there, or run commands in them, is root on every
//! node, so the namespace is never a project and no member role is bound in it. Zeabur reads no
//! other bindings: a subject that may run commands in pods of every namespace [k8s-rbac] can enter
//! it too. The pod's labels name the node and, as a [`person_key`], who opened it
//! ([`is_opened_by`]); the full user name is an annotation.
//!
//! Opening one also records an `events.k8s.io/v1` Event about the node [k8s-event], so
//! `kubectl describe node` shows who opened a shell on it and when.
//!
//! # References
//!
//! - [kubectl-debug-node] The Kubernetes Authors, "Debugging a Kubernetes Node with kubectl debug,"
//!   Kubernetes Documentation. <https://kubernetes.io/docs/tasks/debug/debug-cluster/kubectl-node-debug/>
//! - [kubectl-profiles] The Kubernetes Authors, "Debugging profiles," in "Debug Running Pods,"
//!   Kubernetes Documentation. <https://kubernetes.io/docs/tasks/debug/debug-application/debug-running-pod/#debugging-profiles>
//! - [nsenter] "`nsenter(1)`," Linux man-pages. <https://man7.org/linux/man-pages/man1/nsenter.1.html>
//! - [k8s-pss] The Kubernetes Authors, "Pod Security Standards," Kubernetes Documentation. <https://kubernetes.io/docs/concepts/security/pod-security-standards/>
//! - [k8s-psa-labels] The Kubernetes Authors, "Enforce Pod Security Standards with Namespace
//!   Labels," Kubernetes Documentation. <https://kubernetes.io/docs/tasks/configure-pod-container/enforce-standards-namespace-labels/>
//! - [k8s-rbac] The Kubernetes Authors, "Using RBAC Authorization," Kubernetes Documentation. <https://kubernetes.io/docs/reference/access-authn-authz/rbac/>
//! - [k8s-event] The Kubernetes Authors, "Event (events.k8s.io/v1)," Kubernetes API Reference. <https://kubernetes.io/docs/reference/kubernetes-api/cluster-resources/event-v1/>
//!
//! [kubectl-debug-node]: https://kubernetes.io/docs/tasks/debug/debug-cluster/kubectl-node-debug/
//! [kubectl-profiles]: https://kubernetes.io/docs/tasks/debug/debug-application/debug-running-pod/#debugging-profiles
//! [nsenter]: https://man7.org/linux/man-pages/man1/nsenter.1.html
//! [k8s-pss]: https://kubernetes.io/docs/concepts/security/pod-security-standards/
//! [k8s-psa-labels]: https://kubernetes.io/docs/tasks/configure-pod-container/enforce-standards-namespace-labels/
//! [k8s-rbac]: https://kubernetes.io/docs/reference/access-authn-authz/rbac/
//! [k8s-event]: https://kubernetes.io/docs/reference/kubernetes-api/cluster-resources/event-v1/

use std::collections::BTreeMap;

use k8s_openapi::api::core::v1::{
    Container, Namespace, ObjectReference, Pod, PodSpec, ResourceRequirements, SecurityContext,
    Toleration,
};
use k8s_openapi::api::events::v1::Event;
use k8s_openapi::apimachinery::pkg::api::resource::Quantity;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::{MicroTime, ObjectMeta};
use k8s_openapi::jiff::{SignedDuration, Timestamp};
use serde_json::{Value, json};
use zeabur_model::kernel::digest::{hex, sha256};
use zeabur_model::kernel::names::FIELD_MANAGER;

#[cfg(test)]
use crate::json::value_of;
pub use crate::terminal::person_key;

/// The namespace node shells go in; never a project.
pub const NAMESPACE: &str = zeabur_model::kernel::names::NODE_SHELL_NAMESPACE;
/// The start of a node shell pod's name, followed by the node's.
pub const PREFIX: &str = "zeabur-node-shell-";
/// The label every node shell pod carries, `"true"`.
pub const LABEL: &str = "zeabur.com/node-shell";
/// The label naming the node, or a hash of its name when it is too long for a label.
pub const NODE_LABEL: &str = "zeabur.com/node-shell-node";
/// The label naming who opened it, as a [`person_key`].
pub const PERSON_LABEL: &str = "zeabur.com/node-shell-person";
/// The annotation with the user name of who opened it.
pub const PERSON_ANNOTATION: &str = "zeabur.com/node-shell-person";
/// The annotation a terminal sets when it enters, so a second one is refused.
pub const SESSION_ANNOTATION: &str = "zeabur.com/node-shell-session";
/// The pod's one container.
pub const CONTAINER: &str = "shell";
/// How long a node shell pod runs at most.
pub const DEADLINE_SECONDS: i64 = 1800;
/// How long a node shell pod waits for its first session.
pub const FIRST_SESSION_SECONDS: u32 = 120;
/// How often the pod looks for its sessions, in seconds.
pub const WATCH_INTERVAL_SECONDS: u32 = 2;
/// The environment variable that marks a session's processes with the pod's name.
pub const MARKER: &str = "ZEABUR_NODE_SHELL";
/// The namespace the Event about the node goes in, as the kubelet's own node events do.
pub const EVENT_NAMESPACE: &str = "default";
/// The Event's `reason`.
pub const EVENT_REASON: &str = "NodeShellOpened";
/// The login shell a session runs on the host: `bash` where the host has it.
///
/// A failed `exec` ends a non-interactive `sh`, so the shell checks for `bash` first.
pub const SHELL: &str = "command -v bash >/dev/null 2>&1 && exec bash -l; exec sh -l";
/// The container's command, run as `sh -c WATCH node-shell <pod> <first> <proc> <interval>`.
///
/// It waits up to `$2` seconds for a process whose environment under `$3` holds the pod's
/// [`MARKER`], then exits once none is left, looking every `$4` seconds.
pub const WATCH: &str = r#"trap 'exit 0' TERM INT
in_use() { grep -qsF "ZEABUR_NODE_SHELL=/$1/" "$3"/[0-9]*/environ; }
waited=0
until in_use "$@"; do
  [ "$waited" -ge "$2" ] && exit 0
  sleep "$4"
  waited=$((waited + $4))
done
while in_use "$@"; do sleep "$4"; done
"#;

const ENFORCE: &str = "pod-security.kubernetes.io/enforce";
const PRIVILEGED: &str = "privileged";
const MAX_NAME: usize = 253;
const MAX_LABEL: usize = 63;

/// What a node shell pod is made from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeShell<'a> {
    /// The node.
    pub node: &'a str,
    /// The node's `metadata.uid`, for the Event.
    pub node_uid: Option<&'a str>,
    /// The person's user name.
    pub person: &'a str,
    /// The image; it needs `sh`, `grep`, `sleep` and `nsenter`.
    pub image: &'a str,
    /// When the plan was made; names the pod, so the plan and its apply name it alike.
    pub made_at: &'a str,
}

/// `value` when it can be a label value, else the first 16 hexadecimal digits of its SHA-256.
fn label_value(value: &str) -> String {
    let fits = value.len() <= MAX_LABEL
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        && value.starts_with(|c: char| c.is_ascii_alphanumeric())
        && value.ends_with(|c: char| c.is_ascii_alphanumeric());
    if fits {
        value.to_owned()
    } else {
        hex(sha256(value.as_bytes()).get(..8).unwrap_or_default())
    }
}

/// The pod's name: [`PREFIX`], the node's name, and six hexadecimal digits for this plan.
#[must_use]
pub fn pod_name(request: &NodeShell<'_>) -> String {
    let digest =
        sha256(format!("{}\n{}\n{}", request.node, request.person, request.made_at).as_bytes());
    let id = hex(digest.get(..3).unwrap_or_default());
    let room = MAX_NAME - PREFIX.len() - id.len() - 1;
    let node: String = request.node.chars().take(room).collect();
    let node = node.trim_end_matches(['-', '.']);
    format!("{PREFIX}{node}-{id}")
}

/// The value of [`MARKER`] for `pod`'s sessions.
#[must_use]
pub fn marker_value(pod: &str) -> String {
    format!("/{pod}/")
}

/// What a session runs in `pod`'s container: [`SHELL`] in the host's namespaces, marked as
/// `pod`'s.
#[must_use]
pub fn command(pod: &str) -> Vec<String> {
    let marker = format!("{MARKER}={}", marker_value(pod));
    [
        "nsenter", "-t", "1", "-m", "-u", "-i", "-n", "-p", "--", "env", &marker, "sh", "-c", SHELL,
    ]
    .map(str::to_owned)
    .to_vec()
}

fn watch_command(pod: &str, proc: &str, interval: u32) -> Vec<String> {
    vec![
        "sh".to_owned(),
        "-c".to_owned(),
        WATCH.to_owned(),
        "node-shell".to_owned(),
        pod.to_owned(),
        FIRST_SESSION_SECONDS.to_string(),
        proc.to_owned(),
        interval.to_string(),
    ]
}

/// The node shell pod `request` describes, as it is created.
#[must_use]
pub fn pod_body(request: &NodeShell<'_>) -> Pod {
    let pod = pod_name(request);
    Pod {
        metadata: ObjectMeta {
            name: Some(pod.clone()),
            namespace: Some(NAMESPACE.to_owned()),
            labels: Some(BTreeMap::from([
                (
                    "app.kubernetes.io/name".to_owned(),
                    PREFIX.trim_end_matches('-').to_owned(),
                ),
                (
                    "app.kubernetes.io/managed-by".to_owned(),
                    FIELD_MANAGER.to_owned(),
                ),
                (LABEL.to_owned(), "true".to_owned()),
                (NODE_LABEL.to_owned(), label_value(request.node)),
                (PERSON_LABEL.to_owned(), person_key(request.person)),
            ])),
            annotations: Some(BTreeMap::from([(
                PERSON_ANNOTATION.to_owned(),
                request.person.to_owned(),
            )])),
            ..ObjectMeta::default()
        },
        spec: Some(PodSpec {
            node_name: Some(request.node.to_owned()),
            host_pid: Some(true),
            host_network: Some(true),
            host_ipc: Some(true),
            dns_policy: Some("ClusterFirstWithHostNet".to_owned()),
            tolerations: Some(vec![Toleration {
                operator: Some("Exists".to_owned()),
                ..Toleration::default()
            }]),
            restart_policy: Some("Never".to_owned()),
            active_deadline_seconds: Some(DEADLINE_SECONDS),
            termination_grace_period_seconds: Some(5),
            automount_service_account_token: Some(false),
            enable_service_links: Some(false),
            containers: vec![Container {
                name: CONTAINER.to_owned(),
                image: Some(request.image.to_owned()),
                image_pull_policy: Some("IfNotPresent".to_owned()),
                command: Some(watch_command(&pod, "/proc", WATCH_INTERVAL_SECONDS)),
                security_context: Some(SecurityContext {
                    privileged: Some(true),
                    ..SecurityContext::default()
                }),
                resources: Some(ResourceRequirements {
                    requests: Some(BTreeMap::from([
                        ("cpu".to_owned(), Quantity("10m".to_owned())),
                        ("memory".to_owned(), Quantity("16Mi".to_owned())),
                    ])),
                    ..ResourceRequirements::default()
                }),
                ..Container::default()
            }],
            ..PodSpec::default()
        }),
        ..Pod::default()
    }
}

/// The namespace node shells go in, as it is created.
#[must_use]
pub fn namespace_body() -> Namespace {
    Namespace {
        metadata: ObjectMeta {
            name: Some(NAMESPACE.to_owned()),
            labels: Some(BTreeMap::from([
                (
                    "app.kubernetes.io/managed-by".to_owned(),
                    FIELD_MANAGER.to_owned(),
                ),
                (ENFORCE.to_owned(), PRIVILEGED.to_owned()),
            ])),
            ..ObjectMeta::default()
        },
        ..Namespace::default()
    }
}

/// The JSON Patch that lets privileged pods into `namespace`, and the namespace as it will be;
/// `None` when they are let in already.
#[must_use]
#[expect(
    clippy::disallowed_types,
    reason = "write bodies and JSON Patch operations are raw JSON"
)]
pub fn namespace_patch(namespace: &Namespace) -> Option<(Vec<Value>, Namespace)> {
    let labels = namespace.metadata.labels.as_ref();
    if labels.and_then(|l| l.get(ENFORCE)).map(String::as_str) == Some(PRIVILEGED) {
        return None;
    }
    let mut operations = Vec::new();
    if let Some(version) = &namespace.metadata.resource_version {
        operations
            .push(json!({"op": "test", "path": "/metadata/resourceVersion", "value": version}));
    }
    if labels.is_some() {
        operations.push(json!({"op": "add", "path": "/metadata/labels/pod-security.kubernetes.io~1enforce", "value": PRIVILEGED}));
    } else {
        let labels = json!({ENFORCE: PRIVILEGED});
        operations.push(json!({"op": "add", "path": "/metadata/labels", "value": labels}));
    }
    let mut after = namespace.clone();
    after
        .metadata
        .labels
        .get_or_insert_default()
        .insert(ENFORCE.to_owned(), PRIVILEGED.to_owned());
    Some((operations, after))
}

/// The Event that records `request`'s shell on its node, opened `at` (RFC 3339). An `at` that is
/// not a time leaves `eventTime` out, which kube-apiserver refuses.
#[must_use]
pub fn event_body(request: &NodeShell<'_>, at: &str) -> Event {
    let pod = pod_name(request);
    Event {
        metadata: ObjectMeta {
            name: Some(pod.clone()),
            namespace: Some(EVENT_NAMESPACE.to_owned()),
            labels: Some(BTreeMap::from([(LABEL.to_owned(), "true".to_owned())])),
            ..ObjectMeta::default()
        },
        event_time: at.parse().ok().map(MicroTime),
        reporting_controller: Some("zeabur.com/node-shell".to_owned()),
        reporting_instance: Some(FIELD_MANAGER.to_owned()),
        action: Some("OpenShell".to_owned()),
        reason: Some(EVENT_REASON.to_owned()),
        type_: Some("Normal".to_owned()),
        regarding: Some(ObjectReference {
            api_version: Some("v1".to_owned()),
            kind: Some("Node".to_owned()),
            name: Some(request.node.to_owned()),
            uid: request.node_uid.map(str::to_owned),
            ..ObjectReference::default()
        }),
        related: Some(ObjectReference {
            api_version: Some("v1".to_owned()),
            kind: Some("Pod".to_owned()),
            namespace: Some(NAMESPACE.to_owned()),
            name: Some(pod.clone()),
            ..ObjectReference::default()
        }),
        note: Some(format!(
            "{} opened a root shell on this node in pod {NAMESPACE}/{pod}.",
            request.person
        )),
        ..Event::default()
    }
}

/// Whether `pod` is a node shell pod of Zeabur's.
#[must_use]
pub fn is_node_shell(pod: &Pod) -> bool {
    pod.metadata
        .labels
        .as_ref()
        .and_then(|l| l.get(LABEL))
        .map(String::as_str)
        == Some("true")
}

/// The JSON Patch that marks `pod` as entered at `at`, or `None` when a terminal already did.
///
/// One terminal per shell: closing a terminal deletes the pod, which would end any other. The
/// patch tests the pod's `resourceVersion`, so of two terminals entering at once only one wins.
#[must_use]
#[expect(
    clippy::disallowed_types,
    reason = "write bodies and JSON Patch operations are raw JSON"
)]
pub fn claim(pod: &Pod, at: &str) -> Option<Vec<Value>> {
    let annotations = pod.metadata.annotations.as_ref();
    if annotations.is_some_and(|a| a.contains_key(SESSION_ANNOTATION)) {
        return None;
    }
    let mut operations = Vec::new();
    if let Some(version) = &pod.metadata.resource_version {
        operations
            .push(json!({"op": "test", "path": "/metadata/resourceVersion", "value": version}));
    }
    if annotations.is_none() {
        operations.push(json!({"op": "add", "path": "/metadata/annotations", "value": {}}));
    }
    operations.push(json!({
        "op": "add",
        "path": format!("/metadata/annotations/{}", SESSION_ANNOTATION.replace('/', "~1")),
        "value": at,
    }));
    Some(operations)
}

/// Whether `pod` is a node shell pod `username` opened.
#[must_use]
pub fn is_opened_by(pod: &Pod, username: &str) -> bool {
    is_node_shell(pod)
        && pod
            .metadata
            .labels
            .as_ref()
            .and_then(|l| l.get(PERSON_LABEL))
            .map(String::as_str)
            == Some(person_key(username).as_str())
}

/// How a node shell pod is doing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShellState {
    /// Not running yet; the kubelet's reason and message while its container waits.
    Starting {
        /// `state.waiting.reason` (`ContainerCreating`, `ErrImagePull`, …).
        reason: Option<String>,
        /// `state.waiting.message`.
        message: Option<String>,
    },
    /// A terminal can open in it.
    Running,
    /// It stopped, or is being deleted; `DeadlineExceeded` when its hour ran out.
    Ended {
        /// `status.reason`, or the container's `state.terminated.reason`.
        reason: Option<String>,
    },
}

/// A node shell pod, as the node's page lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellPod {
    /// Its name.
    pub name: String,
    /// The node it is pinned to.
    pub node: String,
    /// Who opened it.
    pub person: Option<String>,
    /// When it was created.
    pub created_at: Option<Timestamp>,
    /// When its deadline stops it: from its start, or its creation until then.
    pub stops_at: Option<Timestamp>,
    /// How it is doing.
    pub state: ShellState,
}

fn state_of(pod: &Pod) -> ShellState {
    let status = pod.status.as_ref();
    let container = status
        .iter()
        .flat_map(|s| s.container_statuses.iter().flatten())
        .find(|c| c.name == CONTAINER);
    let state = container.and_then(|c| c.state.as_ref());
    let phase = status.and_then(|s| s.phase.as_deref());
    if pod.metadata.deletion_timestamp.is_some() || matches!(phase, Some("Succeeded" | "Failed")) {
        let reason = status.and_then(|s| s.reason.clone()).or_else(|| {
            state
                .and_then(|s| s.terminated.as_ref())
                .and_then(|t| t.reason.clone())
        });
        return ShellState::Ended { reason };
    }
    if let Some(state) = state {
        if state.running.is_some() {
            return ShellState::Running;
        }
        if let Some(terminated) = &state.terminated {
            return ShellState::Ended {
                reason: terminated.reason.clone(),
            };
        }
        return ShellState::Starting {
            reason: state.waiting.as_ref().and_then(|w| w.reason.clone()),
            message: state.waiting.as_ref().and_then(|w| w.message.clone()),
        };
    }
    ShellState::Starting {
        reason: None,
        message: None,
    }
}

/// The node shell pods among `pods`, oldest first.
#[must_use]
pub fn shells(pods: &[Pod]) -> Vec<ShellPod> {
    let mut found: Vec<ShellPod> = pods
        .iter()
        .filter(|p| is_node_shell(p))
        .filter_map(|pod| {
            let created_at = pod.metadata.creation_timestamp.as_ref().map(|t| t.0);
            let spec = pod.spec.as_ref();
            let deadline = spec
                .and_then(|s| s.active_deadline_seconds)
                .unwrap_or(DEADLINE_SECONDS);
            let started_at = pod
                .status
                .as_ref()
                .and_then(|s| s.start_time.as_ref())
                .map(|t| t.0);
            let stops_at = started_at
                .or(created_at)
                .and_then(|at| at.checked_add(SignedDuration::from_secs(deadline)).ok());
            Some(ShellPod {
                name: pod.metadata.name.clone()?,
                node: spec?.node_name.clone()?,
                person: pod
                    .metadata
                    .annotations
                    .as_ref()
                    .and_then(|a| a.get(PERSON_ANNOTATION))
                    .cloned(),
                created_at,
                stops_at,
                state: state_of(pod),
            })
        })
        .collect();
    found.sort_by(|a, b| (a.created_at, &a.name).cmp(&(b.created_at, &b.name)));
    found
}

#[cfg(test)]
mod tests {
    use k8s_openapi::apimachinery::pkg::apis::meta::v1::Time;

    use super::*;

    fn request(node: &'static str) -> NodeShell<'static> {
        NodeShell {
            node,
            node_uid: Some("node-uid-1"),
            person: "zeabur:alice@example.com",
            image: "busybox:1.37.0",
            made_at: "2026-10-23T05:00:00Z",
        }
    }

    #[test]
    fn the_pod_is_pinned_to_the_node_privileged_in_the_hosts_namespaces_and_stops_in_an_hour() {
        let body = pod_body(&request("vps-1"));
        let spec = body.spec.unwrap();
        assert_eq!(spec.node_name.as_deref(), Some("vps-1"));
        assert_eq!(spec.host_pid, Some(true));
        assert_eq!(spec.host_network, Some(true));
        assert_eq!(spec.host_ipc, Some(true));
        assert_eq!(spec.active_deadline_seconds, Some(1800));
        assert_eq!(spec.restart_policy.as_deref(), Some("Never"));
        assert_eq!(
            spec.tolerations,
            Some(vec![Toleration {
                operator: Some("Exists".to_owned()),
                ..Toleration::default()
            }])
        );
        assert_eq!(spec.automount_service_account_token, Some(false));
        let container = &spec.containers[0];
        assert_eq!(container.name, CONTAINER);
        assert_eq!(
            container.security_context.as_ref().unwrap().privileged,
            Some(true)
        );
        assert_eq!(container.image.as_deref(), Some("busybox:1.37.0"));
        let name = pod_name(&request("vps-1"));
        assert_eq!(
            container.command.as_deref().unwrap(),
            [
                "sh",
                "-c",
                WATCH,
                "node-shell",
                name.as_str(),
                "120",
                "/proc",
                "2"
            ]
        );
        assert_eq!(body.metadata.namespace.as_deref(), Some(NAMESPACE));
    }

    #[test]
    fn the_pod_is_labelled_with_its_node_and_who_opened_it() {
        let body = pod_body(&request("vps-1"));
        let labels = body.metadata.labels.as_ref().unwrap();
        assert_eq!(labels[LABEL], "true");
        assert_eq!(labels[NODE_LABEL], "vps-1");
        assert_eq!(labels[PERSON_LABEL], person_key("zeabur:alice@example.com"));
        assert_eq!(
            body.metadata.annotations.as_ref().unwrap()[PERSON_ANNOTATION],
            "zeabur:alice@example.com"
        );
        let name = body.metadata.name.as_deref().unwrap();
        assert!(name.starts_with("zeabur-node-shell-vps-1-"), "{name}");
        assert_eq!(name.len(), "zeabur-node-shell-vps-1-".len() + 6);
    }

    #[test]
    fn a_long_node_name_keeps_the_pod_name_and_labels_within_their_limits() {
        let node: &'static str =
            Box::leak(format!("{}.example.com", "n".repeat(240)).into_boxed_str());
        let body = pod_body(&request(node));
        let name = body.metadata.name.as_deref().unwrap();
        assert!(name.len() <= 253, "{}", name.len());
        let label = body.metadata.labels.as_ref().unwrap()[NODE_LABEL].as_str();
        assert_eq!(label.len(), 16);
    }

    #[test]
    fn the_plan_and_its_apply_name_the_pod_alike_and_another_plan_does_not() {
        let mut later = request("vps-1");
        later.made_at = "2026-10-23T05:00:01Z";
        assert_eq!(pod_name(&request("vps-1")), pod_name(&request("vps-1")));
        assert_ne!(pod_name(&request("vps-1")), pod_name(&later));
    }

    #[test]
    fn the_namespace_lets_privileged_pods_in() {
        let body = namespace_body();
        assert_eq!(body.metadata.name.as_deref(), Some(NAMESPACE));
        assert_eq!(
            body.metadata.labels.as_ref().unwrap()[ENFORCE],
            "privileged"
        );
        assert!(namespace_patch(&body).is_none());

        let restricted: Namespace = serde_json::from_value(json!({"metadata": {
            "name": NAMESPACE, "resourceVersion": "4",
            "labels": {ENFORCE: "baseline", "keep": "me"}}}))
        .unwrap();
        let (operations, after) = namespace_patch(&restricted).unwrap();
        assert_eq!(
            operations[0],
            json!({"op": "test", "path": "/metadata/resourceVersion", "value": "4"})
        );
        assert_eq!(
            after.metadata.labels.as_ref().unwrap()[ENFORCE],
            "privileged"
        );
        assert_eq!(after.metadata.labels.as_ref().unwrap()["keep"], "me");

        let bare: Namespace =
            serde_json::from_value(json!({"metadata": {"name": NAMESPACE}})).unwrap();
        let (operations, after) = namespace_patch(&bare).unwrap();
        assert_eq!(operations[0]["path"], "/metadata/labels");
        assert_eq!(
            after.metadata.labels.as_ref().unwrap()[ENFORCE],
            "privileged"
        );
    }

    #[test]
    fn the_event_names_the_node_who_opened_the_shell_and_when() {
        let event = event_body(&request("vps-1"), "2026-10-23T05:00:07Z");
        let node = event.regarding.unwrap();
        assert_eq!(node.kind.as_deref(), Some("Node"));
        assert_eq!(node.name.as_deref(), Some("vps-1"));
        assert_eq!(node.uid.as_deref(), Some("node-uid-1"));
        assert_eq!(
            event.event_time.unwrap().0,
            "2026-10-23T05:00:07Z".parse::<Timestamp>().unwrap()
        );
        assert_eq!(event.reason.as_deref(), Some(EVENT_REASON));
        assert!(
            event
                .note
                .unwrap()
                .starts_with("zeabur:alice@example.com opened a root shell")
        );
        assert_eq!(
            event.related.unwrap().name,
            Some(pod_name(&request("vps-1")))
        );
    }

    #[test]
    fn a_session_runs_a_login_shell_on_the_host_marked_as_the_pods() {
        assert_eq!(
            command("zeabur-node-shell-vps-1-abc123"),
            [
                "nsenter",
                "-t",
                "1",
                "-m",
                "-u",
                "-i",
                "-n",
                "-p",
                "--",
                "env",
                "ZEABUR_NODE_SHELL=/zeabur-node-shell-vps-1-abc123/",
                "sh",
                "-c",
                SHELL,
            ]
        );
        assert!(WATCH.contains(&format!("{MARKER}=/$1/")));
    }

    #[test]
    fn a_host_without_bash_gets_sh() {
        let bin = std::env::temp_dir().join(format!("zeabur-node-shell-sh-{}", std::process::id()));
        let _fresh = std::fs::remove_dir_all(&bin);
        std::fs::create_dir_all(&bin).unwrap();
        std::os::unix::fs::symlink("/bin/sh", bin.join("sh")).unwrap();
        let mut shell = std::process::Command::new("/bin/sh")
            .args(["-c", SHELL])
            .env_clear()
            .env("PATH", &bin)
            .env("HOME", &bin)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        std::io::Write::write_all(shell.stdin.as_mut().unwrap(), b"echo started-sh\n").unwrap();
        let output = shell.wait_with_output().unwrap();
        let _gone = std::fs::remove_dir_all(&bin);
        assert!(output.status.success());
        assert!(String::from_utf8_lossy(&output.stdout).contains("started-sh"));
    }

    /// A process table of `environ` files, as `/proc` shows it.
    struct FakeProc(std::path::PathBuf);

    impl FakeProc {
        fn new(name: &str) -> Self {
            let root = std::env::temp_dir()
                .join(format!("zeabur-node-shell-{name}-{}", std::process::id()));
            let _fresh = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(&root).unwrap();
            Self(root)
        }

        fn process(&self, pid: u32, environment: &[&str]) {
            let dir = self.0.join(pid.to_string());
            std::fs::create_dir_all(&dir).unwrap();
            let mut bytes = Vec::new();
            for variable in environment {
                bytes.extend_from_slice(variable.as_bytes());
                bytes.push(0);
            }
            std::fs::write(dir.join("environ"), bytes).unwrap();
        }

        fn end(&self, pid: u32) {
            std::fs::remove_dir_all(self.0.join(pid.to_string())).unwrap();
        }

        fn watch(&self, pod: &str, first_session: u32) -> std::process::Child {
            let mut command = watch_command(pod, self.0.to_str().unwrap(), 1);
            command[5] = first_session.to_string();
            std::process::Command::new(&command[0])
                .args(&command[1..])
                .spawn()
                .unwrap()
        }
    }

    impl Drop for FakeProc {
        fn drop(&mut self) {
            let _gone = std::fs::remove_dir_all(&self.0);
        }
    }

    fn exited_within(child: &mut std::process::Child, seconds: u64) -> bool {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(seconds);
        while std::time::Instant::now() < deadline {
            if let Some(status) = child.try_wait().unwrap() {
                assert!(status.success());
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        let _stopped = child.kill();
        let _reaped = child.wait();
        false
    }

    #[test]
    fn the_pod_ends_when_no_session_came_or_the_last_one_left() {
        let proc = FakeProc::new("ends");
        proc.process(1, &["PATH=/usr/bin", "HOME=/root"]);
        let mut unused = proc.watch("shell-abc123", 0);
        assert!(exited_within(&mut unused, 3));

        proc.process(
            40,
            &[
                "TERM=xterm",
                "ZEABUR_NODE_SHELL=/shell-abc123/",
                "HOME=/root",
            ],
        );
        let mut used = proc.watch("shell-abc123", 0);
        assert!(!exited_within_quietly(&mut used, 2));
        proc.end(40);
        assert!(exited_within(&mut used, 4));
    }

    #[test]
    fn only_this_pods_sessions_keep_it_running() {
        let proc = FakeProc::new("others");
        proc.process(7, &["ZEABUR_NODE_SHELL=/shell-abc1234/"]);
        proc.process(8, &["ZEABUR_NODE_SHELL=shell-abc123"]);
        proc.process(9, &["X=ZEABUR_NODE_SHELL=/other/"]);
        let mut watch = proc.watch("shell-abc123", 1);
        assert!(exited_within(&mut watch, 4));
    }

    /// Whether `child` exited within `seconds`, leaving it running when it did not.
    fn exited_within_quietly(child: &mut std::process::Child, seconds: u64) -> bool {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(seconds);
        while std::time::Instant::now() < deadline {
            if child.try_wait().unwrap().is_some() {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        false
    }

    fn shell_pod() -> Pod {
        pod_body(&request("vps-1"))
    }

    #[test]
    fn only_the_person_who_opened_a_shell_may_enter_it() {
        let body = shell_pod();
        assert!(is_opened_by(&body, "zeabur:alice@example.com"));
        assert!(!is_opened_by(&body, "zeabur:bob@example.com"));
        let mut unlabelled = body;
        unlabelled.metadata.labels.as_mut().unwrap().remove(LABEL);
        assert!(!is_opened_by(&unlabelled, "zeabur:alice@example.com"));
    }

    #[test]
    fn a_shell_is_claimed_once_and_only_at_the_version_read() {
        let mut body = shell_pod();
        body.metadata.resource_version = Some("7".to_owned());
        let operations = claim(&body, "2026-10-23T05:00:00Z").unwrap();
        assert_eq!(
            operations.first(),
            Some(&json!({"op": "test", "path": "/metadata/resourceVersion", "value": "7"}))
        );
        let mut claimed = body.clone();
        claimed.metadata.annotations.get_or_insert_default().insert(
            SESSION_ANNOTATION.to_owned(),
            "2026-10-23T05:00:00Z".to_owned(),
        );
        assert_eq!(
            crate::json::apply_patch(&value_of(&body), &operations).unwrap(),
            value_of(&claimed)
        );
        assert_eq!(claim(&claimed, "later"), None);
        let mut moved = body.clone();
        moved.metadata.resource_version = Some("8".to_owned());
        assert!(crate::json::apply_patch(&value_of(&moved), &operations).is_err());
        let mut bare = body;
        bare.metadata.annotations = None;
        let applied =
            crate::json::apply_patch(&value_of(&bare), &claim(&bare, "now").unwrap()).unwrap();
        let applied: Pod = serde_json::from_value(applied).unwrap();
        assert_eq!(
            applied
                .metadata
                .annotations
                .unwrap()
                .get(SESSION_ANNOTATION)
                .map(String::as_str),
            Some("now")
        );
    }

    fn pod(status: &Value) -> Pod {
        let mut body = shell_pod();
        body.metadata.creation_timestamp = Some(Time("2026-10-23T05:00:00Z".parse().unwrap()));
        body.status = Some(serde_json::from_value(status.clone()).unwrap());
        body
    }

    #[test]
    fn a_shell_pod_starts_runs_and_ends_at_its_deadline_without_failing() {
        let starting = pod(&json!({"phase": "Pending", "containerStatuses": [
            {"name": "shell", "image": "i", "imageID": "", "ready": false, "restartCount": 0,
             "state": {"waiting": {"reason": "ErrImagePull", "message": "no"}}}]}));
        let running = pod(
            &json!({"phase": "Running", "startTime": "2026-10-23T05:00:03Z",
            "containerStatuses": [{"name": "shell", "image": "i", "imageID": "", "ready": true,
                "restartCount": 0, "state": {"running": {}}}]}),
        );
        let expired = pod(&json!({"phase": "Failed", "reason": "DeadlineExceeded",
            "startTime": "2026-10-23T05:00:03Z"}));
        let other: Pod = serde_json::from_value(json!({"metadata": {"name": "other"}})).unwrap();
        let found = shells(&[starting, running, expired, other]);
        assert_eq!(found.len(), 3);
        assert_eq!(
            found[0].state,
            ShellState::Starting {
                reason: Some("ErrImagePull".to_owned()),
                message: Some("no".to_owned())
            }
        );
        assert_eq!(
            found[0].stops_at,
            Some("2026-10-23T05:30:00Z".parse().unwrap())
        );
        assert_eq!(found[1].state, ShellState::Running);
        assert_eq!(
            found[1].stops_at,
            Some("2026-10-23T05:30:03Z".parse().unwrap())
        );
        assert_eq!(
            found[2].state,
            ShellState::Ended {
                reason: Some("DeadlineExceeded".to_owned())
            }
        );
        assert_eq!(found[2].node, "vps-1");
        assert_eq!(found[2].person.as_deref(), Some("zeabur:alice@example.com"));
    }
}
