//! A debug container and a tools pod on a real cluster, as the person: the debug container is
//! added to a pod whose image has no shell and a terminal opens in it beside the target's
//! processes; the tools pod starts locked down with no token in its spec, in a terminal namespace
//! the person cannot read, and kubectl in it acts as the person with the kubeconfig written
//! through standard input; it is gone once its terminal closes. A second sandbox's person stands
//! in for Zeabur's own service account, with the rights the chart gives it. And a cluster
//! administrator's root shell on a server, whose pod `kubectl debug` makes.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::http::StatusCode;
use axum::http::request::Parts;
use futures_util::{SinkExt as _, StreamExt as _};
use kube::ResourceExt as _;
use kube::api::{Api, ListParams};
use secrecy::SecretString;
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
use zeabur_api::access::{ClusterAccess, Handoff};
use zeabur_api::{Options, Settings};
use zeabur_core::problem::{Denied, Problem};
use zeabur_kube::Cluster;
use zeabur_kube::k8s_openapi::api::core::v1::{Node, Pod};
use zeabur_kube::k8s_openapi::api::events::v1::Event;
use zeabur_kube::k8s_openapi::jiff::{SignedDuration, Timestamp};
use zeabur_test_support::sandbox::{PERSON, Sandbox, create};
use zeabur_test_support::wait::until;

use crate::common::{apply_body, send};
use crate::components::administrator;
use crate::waits::answered;

/// Long enough for a node to pull an image.
const WAIT: Duration = Duration::from_secs(180);

struct Signed {
    cluster: Arc<dyn Cluster>,
    token: String,
}

impl ClusterAccess for Signed {
    fn for_request(&self, _parts: &Parts) -> Result<Arc<dyn Cluster>, Box<Problem>> {
        Ok(Arc::clone(&self.cluster))
    }

    fn handoff(&self, _parts: &Parts) -> Option<Handoff> {
        Some(Handoff {
            token: zeabur_kube::UserToken::new(SecretString::from(self.token.as_str())).unwrap(),
            expires_at: Timestamp::now() + SignedDuration::from_mins(10),
        })
    }
}

fn app(sandbox: &Sandbox) -> Router {
    let mut settings = Settings::default();
    settings.terminal.tools_grace = Duration::ZERO;
    zeabur_api::router_with(
        Arc::new(Signed {
            cluster: Arc::new(sandbox.user().clone()),
            token: sandbox.token().to_owned(),
        }),
        Options {
            settings,
            ..Options::default()
        },
    )
}

fn with_terminals(sandbox: &Sandbox, terminals: &Sandbox, grace: Duration) -> Router {
    let mut settings = Settings::default();
    settings.terminal.tools_grace = grace;
    terminals
        .namespace()
        .clone_into(&mut settings.terminal.namespace);
    zeabur_api::router_with(
        Arc::new(Signed {
            cluster: Arc::new(sandbox.user().clone()),
            token: sandbox.token().to_owned(),
        }),
        Options {
            settings,
            service_account: Some(Arc::new(terminals.user().clone())),
            ..Options::default()
        },
    )
}

/// The terminal namespace, whose person has the Role the chart gives Zeabur there.
async fn terminals() -> Sandbox {
    Sandbox::new(
        "zeabur-terminals",
        json!([
            {"apiGroups": [""], "resources": ["pods"],
             "verbs": ["create", "get", "list", "delete"]},
            {"apiGroups": [""], "resources": ["pods/exec"], "verbs": ["get", "create"]}
        ]),
    )
    .await
}

async fn sandbox() -> Sandbox {
    Sandbox::new(
        "zeabur-terminal",
        json!([
            {"apiGroups": [""], "resources": ["pods"],
             "verbs": ["create", "get", "list", "delete"]},
            {"apiGroups": [""], "resources": ["pods/exec"], "verbs": ["get", "create"]},
            {"apiGroups": [""], "resources": ["pods/ephemeralcontainers"],
             "verbs": ["get", "patch"]},
            {"apiGroups": [""], "resources": ["configmaps"], "verbs": ["get", "list"]}
        ]),
    )
    .await
}

async fn plan_and_apply(app: &Router, project: &str, change: Value) -> (Value, Value) {
    let (status, planned) = send(
        app,
        "POST",
        &format!("/api/v1/projects/{project}/plan"),
        Some(&json!({"changes": [change]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{planned}");
    let (status, applied) = send(
        app,
        "POST",
        &format!("/api/v1/projects/{project}/apply"),
        Some(&apply_body(&json!([change]), &planned)),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{applied}");
    (planned, applied)
}

pub(crate) type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn serve(router: Router) -> SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    address
}

pub(crate) async fn connect(router: Router, path: &str) -> Socket {
    let address = serve(router).await;
    let mut request = format!("ws://{address}{path}")
        .into_client_request()
        .unwrap();
    request
        .headers_mut()
        .insert("origin", format!("http://{address}").parse().unwrap());
    tokio_tungstenite::connect_async(request).await.unwrap().0
}

/// Opens the terminal at `path`, types `input` once it shows `prompt`, and returns the first frame
/// and everything the terminal showed until the process exited.
async fn session(router: Router, path: &str, prompt: &str, input: &str) -> (Value, String) {
    let mut socket = connect(router, path).await;
    let mut first = None;
    let mut shown = Vec::new();
    let mut typed = false;
    let read = async {
        while let Some(message) = socket.next().await {
            match message.unwrap() {
                Message::Text(text) => {
                    let frame: Value = serde_json::from_str(&text).unwrap();
                    if first.is_none() {
                        first = Some(frame.clone());
                    }
                    if frame["type"] != "ready" {
                        break;
                    }
                }
                Message::Binary(bytes) => shown.extend_from_slice(&bytes),
                Message::Ping(_) | Message::Pong(_) | Message::Close(_) | Message::Frame(_) => {}
            }
            if !typed && first.is_some() && String::from_utf8_lossy(&shown).contains(prompt) {
                typed = true;
                socket
                    .send(Message::binary(input.as_bytes().to_vec()))
                    .await
                    .unwrap();
            }
        }
    };
    tokio::time::timeout(WAIT, read)
        .await
        .expect("the terminal ended in time");
    (first.unwrap(), String::from_utf8_lossy(&shown).into_owned())
}

#[tokio::test]
#[ignore = "needs a disposable cluster"]
async fn a_debug_container_opens_a_shell_beside_a_container_without_one() {
    let sandbox = sandbox().await;
    let ns = sandbox.namespace().to_owned();
    let pods = Api::<Pod>::namespaced(sandbox.admin().clone(), &ns);
    create(
        &pods,
        json!({"metadata": {"name": "paused"},
               "spec": {"securityContext": {"runAsNonRoot": true, "runAsUser": 65535},
                        "containers": [{"name": "pause", "image": "registry.k8s.io/pause:3.10"}]}}),
    )
    .await;
    until("the pod to run", WAIT, async || {
        let phase = pods
            .get("paused")
            .await
            .unwrap()
            .status
            .and_then(|s| s.phase);
        match phase.as_deref() {
            Some("Running") => Ok(()),
            other => Err(format!("{other:?}")),
        }
    })
    .await;
    let app = app(&sandbox);
    let status_uri = format!("/api/v1/projects/{ns}/pods/paused/debug");

    let (planned, _) =
        plan_and_apply(&app, &ns, json!({"op": "debugContainer", "pod": "paused"})).await;
    let stays = &planned["warnings"][0];
    assert_eq!(stays["type"], "debugContainerStays", "{planned}");
    let name = stays["container"].as_str().unwrap().to_owned();
    let status = answered(&app, &status_uri, WAIT, |s| {
        s["container"]["state"] == "running"
    })
    .await;
    assert_eq!(status["container"]["name"], name.as_str());

    let stored = serde_json::to_value(pods.get("paused").await.unwrap()).unwrap();
    let added = &stored["spec"]["ephemeralContainers"][0];
    assert_eq!(added["targetContainerName"], "pause");
    assert_eq!(added["securityContext"]["runAsUser"], 65535);
    assert_eq!(
        added["securityContext"]["capabilities"]["drop"],
        json!(["ALL"])
    );

    let (ready, shown) = session(
        app.clone(),
        &format!("/api/v1/projects/{ns}/pods/paused/exec?container={name}"),
        "",
        "echo debug-$((40+2)); id -u; ps; exit\r",
    )
    .await;
    assert_eq!(ready, json!({"type": "ready", "container": name}));
    assert!(shown.contains("debug-42"), "{shown}");
    assert!(shown.contains("65535"), "{shown}");
    assert!(
        shown.contains("/pause"),
        "the target's processes are in sight: {shown}"
    );

    let (again, _) =
        plan_and_apply(&app, &ns, json!({"op": "debugContainer", "pod": "paused"})).await;
    assert_eq!(again["objects"], json!([]));
    assert_eq!(again["warnings"][0]["type"], "debugContainerReused");
}

#[tokio::test]
#[ignore = "needs a disposable cluster"]
async fn removing_the_tools_binding_stops_new_tools_on_the_same_server() {
    use zeabur_kube::k8s_openapi::api::rbac::v1::RoleBinding;
    let sandbox = sandbox().await;
    let terminals = terminals().await;
    let app = with_terminals(&sandbox, &terminals, WAIT);
    let path = format!("/api/v1/projects/{}/tools", sandbox.namespace());
    let (_, applied) =
        plan_and_apply(&app, sandbox.namespace(), json!({"op": "clusterTools"})).await;
    let name = applied
        .pointer("/applied/0/target/name")
        .and_then(Value::as_str)
        .unwrap();
    let before = answered(&app, &path, WAIT, |t| {
        t.pointer("/pods/0/ready") == Some(&Value::Bool(true))
    })
    .await;
    assert_eq!(before.get("available"), Some(&Value::Bool(true)));
    terminals
        .admin_api::<RoleBinding>()
        .delete(PERSON, &kube::api::DeleteParams::default())
        .await
        .unwrap();
    until(
        "the tools binding removal",
        Duration::from_secs(30),
        async || {
            let (_, after) = send(&app, "GET", &path, None).await;
            if after["unavailable"] == "disabled-by-admin" {
                Ok(())
            } else {
                Err(after)
            }
        },
    )
    .await;

    // Shorten the existing deadline so it expires before the container's sleep ends.
    let pods = terminals.admin_api::<Pod>();
    let pod = pods.get(name).await.unwrap();
    assert_eq!(pod.spec.unwrap().active_deadline_seconds, Some(1800));
    pods.patch(
        name,
        &kube::api::PatchParams::default(),
        &kube::api::Patch::Merge(json!({"spec": {"activeDeadlineSeconds": 5}})),
    )
    .await
    .unwrap();
    until("the tools pod deadline after removal", WAIT, async || {
        let status = pods.get(name).await.unwrap().status.unwrap();
        if status.phase.as_deref() == Some("Failed")
            && status.reason.as_deref() == Some("DeadlineExceeded")
        {
            Ok(())
        } else {
            Err(format!("{status:?}"))
        }
    })
    .await;
}

#[tokio::test]
#[ignore = "needs a disposable cluster"]
async fn kubectl_in_a_tools_pod_acts_as_the_person_and_the_pod_goes_after() {
    let sandbox = sandbox().await;
    let terminals = terminals().await;
    let ns = sandbox.namespace().to_owned();
    let app = with_terminals(&sandbox, &terminals, Duration::ZERO);
    let (planned, applied) = plan_and_apply(&app, &ns, json!({"op": "clusterTools"})).await;
    assert!(!planned.to_string().contains(sandbox.token()));
    let name = applied["applied"][0]["target"]["name"]
        .as_str()
        .unwrap()
        .to_owned();

    let pods = terminals.admin_api::<Pod>();
    let theirs = Api::<Pod>::namespaced(sandbox.user().kube().clone(), terminals.namespace());
    assert!(
        theirs.list(&ListParams::default()).await.is_err(),
        "the person cannot list tools pods"
    );
    let exec = Denied {
        verb: "create".to_owned(),
        group: String::new(),
        resource: "pods/exec".to_owned(),
        name: Some(name.clone()),
        namespace: Some(terminals.namespace().to_owned()),
    };
    assert!(
        !sandbox.user().review_access(&exec).await.unwrap(),
        "the person cannot run commands in it past Zeabur"
    );
    let stored = serde_json::to_value(pods.get(&name).await.unwrap()).unwrap();
    assert!(!stored.to_string().contains(sandbox.token()));
    assert_eq!(stored["spec"]["automountServiceAccountToken"], false);
    assert_eq!(
        stored["spec"]["containers"][0]["securityContext"]["readOnlyRootFilesystem"],
        true
    );

    let tools_uri = format!("/api/v1/projects/{ns}/tools");
    answered(&app, &tools_uri, WAIT, |t| t["pods"][0]["ready"] == true).await;
    let (ready, shown) = session(
        app.clone(),
        &format!("/api/v1/projects/{ns}/tools/{name}/terminal"),
        "",
        "kubectl auth whoami -o jsonpath='{.status.userInfo.username}'; echo; \
         kubectl get configmaps -o name; kubectl get secrets; \
         ls /var/run/secrets/kubernetes.io 2>&1; exit\r",
    )
    .await;
    assert_eq!(ready, json!({"type": "ready", "container": "tools"}));
    assert!(
        shown.contains(&format!("system:serviceaccount:{ns}:{PERSON}")),
        "{shown}"
    );
    assert!(shown.contains("configmap/kube-root-ca.crt"), "{shown}");
    assert!(
        shown.contains("forbidden"),
        "only the person's rights: {shown}"
    );
    assert!(
        shown.contains("No such file"),
        "no service account token: {shown}"
    );
    assert!(!shown.contains(sandbox.token()));

    until(
        "the tools pod to go with its terminal",
        WAIT,
        async || match pods.get_opt(&name).await.unwrap() {
            None => Ok(()),
            Some(left) => Err(format!("{:?}", left.status)),
        },
    )
    .await;
}

/// A real `kubectl debug` makes the pod, so this shows that its command, its profile and what it
/// prints are still what the terminal expects.
#[tokio::test]
#[ignore = "needs a disposable cluster"]
async fn a_server_terminal_is_root_on_the_server_and_its_pod_goes_after() {
    let person = administrator("zeabur-server-terminal").await;
    let terminals = terminals().await;
    // The tools pod stays between the two terminals below.
    let app = with_terminals(&person, &terminals, WAIT);
    let nodes = Api::<Node>::all(person.admin().clone());
    let node = nodes.list(&ListParams::default()).await.unwrap().items[0].name_any();

    // The ClusterRoleBinding takes a moment to take effect.
    let applied = until("a cluster tools pod", WAIT, async || {
        match send(&app, "POST", "/api/v1/cluster/tools/apply", None).await {
            (StatusCode::OK, applied) => Ok(applied),
            (status, refused) => Err(format!("{status}: {refused}")),
        }
    })
    .await;
    let name = applied["pod"].as_str().unwrap().to_owned();
    answered(&app, "/api/v1/cluster/tools", WAIT, |t| {
        t["pods"][0]["ready"] == true
    })
    .await;

    // The answer is not in the typed line, which the terminal shows too.
    let (_, shown) = session(
        app.clone(),
        &format!("/api/v1/cluster/tools/{name}/terminal?node={node}"),
        "# ",
        "[ -d /var/lib/kubelet/pods ] && echo \"server $(id -u) $((6 * 7))\"; exit\r",
    )
    .await;
    assert!(shown.contains("server 0 42"), "{shown}");

    let events = Api::<Event>::namespaced(person.admin().clone(), "default");
    let about = ListParams::default().fields("reason=NodeShellOpened");
    let events = events.list(&about).await.unwrap().items;
    let opened = events
        .iter()
        .find(|e| {
            e.related
                .as_ref()
                .is_some_and(|pod| pod.name.as_deref() == Some(&name))
        })
        .expect("an Event about the server");
    let regarding = opened.regarding.as_ref().unwrap();
    assert_eq!(regarding.name.as_deref(), Some(node.as_str()));

    server_pods_go(person.admin()).await;

    // The page closes while a command runs, without an `exit`.
    let mut socket = connect(
        app,
        &format!("/api/v1/cluster/tools/{name}/terminal?node={node}"),
    )
    .await;
    let mut shown = String::new();
    let mut typed = false;
    tokio::time::timeout(WAIT, async {
        while !shown.contains("busy 42") {
            let message = socket.next().await.expect("the terminal is open").unwrap();
            if let Message::Binary(bytes) = message {
                shown.push_str(&String::from_utf8_lossy(&bytes));
            }
            if !typed && shown.contains("# ") {
                typed = true;
                let input = "echo \"busy $((6 * 7))\"; sleep 1000\r";
                socket
                    .send(Message::binary(input.as_bytes().to_vec()))
                    .await
                    .unwrap();
            }
        }
    })
    .await
    .expect("the command runs in time");
    drop(socket);
    server_pods_go(person.admin()).await;
}

/// Waits until no server terminal has a pod.
async fn server_pods_go(client: &kube::Client) {
    let pods = Api::<Pod>::namespaced(client.clone(), "kube-system");
    let ours = ListParams::default().labels("zeabur.com/server-terminal");
    until("the server's debug pod to go", WAIT, async || {
        let left = pods.list(&ours).await.unwrap().items;
        if left.is_empty() {
            Ok(())
        } else {
            Err(format!("{:?}", left[0].status))
        }
    })
    .await;
}
