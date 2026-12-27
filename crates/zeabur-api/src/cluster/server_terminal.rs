//! A root shell on a server, made by `kubectl debug` [kubectl-debug-node].
//!
//! 1. [`start`] runs `kubectl debug node/<node>` with the `sysadmin` profile. The pod's command
//!    only waits on the pipe `/tmp/end`, for [`LIMIT_SECONDS`] at most.
//! 2. [`enter`] opens the node's own shell in it with `kubectl exec`, and writes to the pipe when
//!    the shell ends, so the pod ends too. A pod that no shell entered within five minutes ends by
//!    itself. [`leave`] runs beside it for a connection that breaks.
//! 3. The pod is deleted once it has ended ([`remove`]). Where that was not possible, as when the
//!    person's credential expired first, their next server terminal deletes it ([`sweep`]).
//!
//! When the connection of a `kubectl exec -it` breaks, as with a closed window, containerd 2.0.5
//! tells the shell nothing and it goes on. The input of a `kubectl exec -i` without a terminal does
//! end then. So [`leave`] is one of those, and it ends the pod with everything that ran in it.
//!
//! The shell is not the pod's own command, as `kubectl debug -it` would make it. A container's
//! terminal stays open when `kubectl` is gone, so a closed window would leave a root shell in a pod
//! without a time limit, and its log would hold everything typed.
//!
//! Before a shell can open, [`record`] writes an `events.k8s.io/v1` Event about the node as the
//! person [k8s-event], so `kubectl describe node` shows who opened a root shell and when. Without
//! the Event no shell opens. A command that a person runs by hand ([`by_hand`]) leaves none.
//!
//! In the cluster, [`SCRIPT`] does the three steps in the person's tools pod (see
//! [`crate::tools`]), and [`close`] deletes the pod as soon as the page's connection ends. On the
//! person's computer, `own_terminal` does them.
//!
//! [kubectl-debug-node]: https://kubernetes.io/docs/tasks/debug/debug-cluster/kubectl-node-debug/
//! [k8s-event]: https://kubernetes.io/docs/reference/kubernetes-api/cluster-resources/event-v1/

use std::sync::Arc;

use zeabur_core::problem::{Kind, Problem};
use zeabur_kube::k8s_openapi::api::core::v1::{Node, ObjectReference, Pod};
use zeabur_kube::k8s_openapi::api::events::v1::Event;
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::{MicroTime, ObjectMeta};
use zeabur_kube::k8s_openapi::jiff::Timestamp;
use zeabur_kube::{Cluster, ClusterExt as _, FIELD_MANAGER, ResourceRef};

use crate::error::{ApiError, get_read, read_problem, to_json};
use crate::writes::{ClusterWrite, WriteTarget, carry_out};

/// Where the pods go. A cluster that refuses privileged pods by default allows them here, as its
/// own network needs them.
pub(crate) const NAMESPACE: &str = "kube-system";
/// How long a server terminal lasts at most.
pub(crate) const LIMIT_HOURS: u32 = 4;
const LIMIT_SECONDS: u32 = LIMIT_HOURS * 60 * 60;
/// The name `kubectl debug` gives the pod starts with this.
const PREFIX: &str = "node-debugger-";
/// The label of a server terminal's pod. In the cluster its value names the terminal.
const LABEL: &str = "zeabur.com/server-terminal";
/// The namespace of the Event about the node, as the kubelet's own node events have.
const EVENT_NAMESPACE: &str = "default";
/// The Event's `reason`.
const EVENT_REASON: &str = "NodeShellOpened";
/// The pod's own command. It leaves [`ENTER`] as a script, so `kubectl exec` gets no quotes.
const WAIT: &str = r#"mkfifo /tmp/end && printf %s "$2" > /tmp/enter || exit 1
(sleep 300; [ -e /tmp/entered ] || echo > /tmp/end) &
exec timeout "$1" cat /tmp/end"#;
/// The node's shell, `bash` where it has one, then the end of the pod.
const ENTER: &str = ": > /tmp/entered
chroot /host sh -c 'command -v bash >/dev/null 2>&1 && exec bash -l; exec sh -l'
echo > /tmp/end
";
/// Ends the pod when its input ends.
const LEAVE: &str = "cat > /dev/null; echo > /tmp/end";

/// Why only cluster administrators may open one.
pub(crate) const ROOT: &str = "it is root on the server, outside Zeabur and Kubernetes.";

/// The three steps in one terminal, run as
/// `sh -c SCRIPT sh <node> <image> <wait> <enter> <limit> <leave> <id>`.
pub(crate) const SCRIPT: &str = r#"
kc() { kubectl --namespace=kube-system "$@"; }
kc delete pod -l zeabur.com/server-terminal --field-selector=status.phase!=Running,status.phase!=Pending --wait=false >/dev/null 2>&1
said=$(kc debug "node/$1" --profile=sysadmin --image="$2" -- sh -c "$3" sh "$5" "$4") || exit 1
pod=$(printf '%s\n' "$said" | sed -n 's/^Creating debugging pod \(node-debugger-[a-z0-9.-]*\) .*/\1/p')
[ -n "$pod" ] || { printf '%s\n' "$said" >&2; exit 1; }
trap 'kc delete pod "$pod" --wait=false >/dev/null 2>&1' EXIT
trap 'exit 1' HUP INT TERM
kc label pod "$pod" "zeabur.com/server-terminal=$7" >/dev/null || exit 1
kc wait pod "$pod" --for=condition=Ready --timeout=90s >/dev/null || { kc get pod "$pod" >&2; exit 1; }
# From here a hangup ends all of these at once, and the pod with them.
trap - HUP
exec 3>&1
code=$(exec 4>&1; { kc exec -it "$pod" -- sh /tmp/enter >&3; echo $? >&4; } | kc exec -i "$pod" -- sh -c "$6" >/dev/null 2>&1)
exit "${code:-1}"
"#;

/// The command of [`SCRIPT`] for `node`. `id` names this terminal for [`close`].
pub(crate) fn script(node: &str, image: &str, id: &str) -> Vec<String> {
    [
        "sh",
        "-c",
        SCRIPT,
        "sh",
        node,
        image,
        WAIT,
        ENTER,
        &LIMIT_SECONDS.to_string(),
        LEAVE,
        id,
    ]
    .map(str::to_owned)
    .to_vec()
}

/// Deletes the pod of the terminal `id` as the person of `cluster`. Nobody can open its shell
/// again. Where this fails, [`leave`] ends the pod with the tools pod.
pub(crate) async fn close(cluster: &dyn Cluster, id: &str) {
    let pods = cluster
        .list_labelled(&ResourceRef::of::<Pod>(), Some(NAMESPACE), LABEL, id)
        .await
        .unwrap_or_default();
    for metadata in pods {
        let pod = Pod {
            metadata,
            ..Pod::default()
        };
        let _deleted = cluster
            .write(&crate::tools::delete_request(NAMESPACE, &pod))
            .await;
    }
}

/// Records on `node` that `person` opens a root shell on it `at` this time, in `pod`: a namespace
/// and a name. `cluster` is the person's.
///
/// # Errors
///
/// `404` without such a node; else why kube-apiserver refused the Event. No shell may open then.
pub(crate) async fn record(
    cluster: &Arc<dyn Cluster>,
    person: &str,
    node: &str,
    pod: (&str, &str),
    at: Timestamp,
) -> Result<(), ApiError> {
    let found = cluster
        .find::<Node>(None, node)
        .await
        .map_err(|e| {
            read_problem(
                e,
                &format!("node {node}"),
                get_read("", "nodes", None, node),
            )
        })?
        .ok_or_else(|| {
            ApiError::from(Problem::new(
                Kind::NotFound,
                format!("There is no node named {node}."),
            ))
        })?;
    let prefix = format!("zeabur-node-shell-{node}-");
    let body = to_json(&event(
        prefix.clone(),
        person,
        (node, found.metadata.uid),
        pod,
        at,
    ))?;
    let target = WriteTarget::of(&ResourceRef::of::<Event>(), EVENT_NAMESPACE, &prefix);
    carry_out(
        cluster,
        &[ClusterWrite::create(target, body.clone(), &body)],
    )
    .await?;
    Ok(())
}

/// The Event of [`record`]. kube-apiserver completes its name from `prefix`.
fn event(
    prefix: String,
    person: &str,
    (node, uid): (&str, Option<String>),
    (namespace, pod): (&str, &str),
    at: Timestamp,
) -> Event {
    Event {
        metadata: ObjectMeta {
            generate_name: Some(prefix),
            namespace: Some(EVENT_NAMESPACE.to_owned()),
            labels: Some([("zeabur.com/node-shell".to_owned(), "true".to_owned())].into()),
            ..ObjectMeta::default()
        },
        event_time: Some(MicroTime(at)),
        reporting_controller: Some("zeabur.com/node-shell".to_owned()),
        reporting_instance: Some(FIELD_MANAGER.to_owned()),
        action: Some("OpenShell".to_owned()),
        reason: Some(EVENT_REASON.to_owned()),
        type_: Some("Normal".to_owned()),
        regarding: Some(ObjectReference {
            api_version: Some("v1".to_owned()),
            kind: Some("Node".to_owned()),
            name: Some(node.to_owned()),
            uid,
            ..ObjectReference::default()
        }),
        related: Some(ObjectReference {
            api_version: Some("v1".to_owned()),
            kind: Some("Pod".to_owned()),
            namespace: Some(namespace.to_owned()),
            name: Some(pod.to_owned()),
            ..ObjectReference::default()
        }),
        note: Some(format!(
            "{person} opened a root shell on this node in pod {namespace}/{pod}."
        )),
        ..Event::default()
    }
}

fn kubectl<const N: usize>(args: [&str; N]) -> Vec<String> {
    let mut all = vec![format!("--namespace={NAMESPACE}")];
    all.extend(args.map(str::to_owned));
    all
}

/// The arguments that start the pod on `node`.
pub(crate) fn start(node: &str, image: &str) -> Vec<String> {
    kubectl([
        "debug",
        &format!("node/{node}"),
        "--profile=sysadmin",
        &format!("--image={image}"),
        "--",
        "sh",
        "-c",
        WAIT,
        "sh",
        &LIMIT_SECONDS.to_string(),
        ENTER,
    ])
}

/// The pod that `kubectl debug` says it made.
pub(crate) fn started(said: &str) -> Option<&str> {
    said.split_whitespace()
        .find(|word| word.starts_with(PREFIX))
}

/// The arguments that mark `pod` for [`sweep`]: `kubectl debug` sets no label of ours.
pub(crate) fn mark(pod: &str) -> Vec<String> {
    kubectl(["label", "pod", pod, &format!("{LABEL}=true")])
}

/// The arguments that delete the pods of server terminals that have ended.
pub(crate) fn sweep() -> Vec<String> {
    kubectl([
        "delete",
        "pod",
        "-l",
        LABEL,
        "--field-selector=status.phase!=Running,status.phase!=Pending",
        "--wait=false",
    ])
}

/// The arguments that wait until a terminal can open in `pod`.
pub(crate) fn ready(pod: &str) -> Vec<String> {
    kubectl(["wait", "pod", pod, "--for=condition=Ready", "--timeout=90s"])
}

/// The arguments that open the node's shell in `pod`.
pub(crate) fn enter(pod: &str) -> Vec<String> {
    kubectl(["exec", "-it", pod, "--", "sh", "/tmp/enter"])
}

/// The arguments of what runs beside [`enter`] and ends `pod` when its input ends.
pub(crate) fn leave(pod: &str) -> Vec<String> {
    kubectl(["exec", "-i", pod, "--", "sh", "-c", LEAVE])
}

/// The arguments that wait until the terminal in `pod` has ended.
pub(crate) fn ended(pod: &str) -> Vec<String> {
    kubectl([
        "wait",
        "pod",
        pod,
        "--for=condition=Ready=false",
        &format!("--timeout={LIMIT_SECONDS}s"),
    ])
}

/// The arguments that delete `pod`.
pub(crate) fn remove(pod: &str) -> Vec<String> {
    kubectl(["delete", "pod", pod, "--wait=false"])
}

/// The arguments of one command that a person can run by hand. Its pod stays until they delete it.
pub(crate) fn by_hand(node: &str, image: &str) -> Vec<String> {
    kubectl([
        "debug",
        &format!("node/{node}"),
        "-it",
        "--profile=sysadmin",
        &format!("--image={image}"),
        "--",
        "chroot",
        "/host",
        "sh",
        "-l",
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pod_is_read_from_what_kubectl_says() {
        let said = "Creating debugging pod node-debugger-vps-1-x7k2p with container debugger on \
                    node vps-1.\n";
        assert_eq!(started(said), Some("node-debugger-vps-1-x7k2p"));
        assert_eq!(started("error: nodes \"vps-9\" not found"), None);
    }
}
