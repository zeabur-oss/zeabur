//! A kubectl terminal for the whole cluster: the plan that starts its pod in the terminal
//! namespace with Zeabur's own service account, reuse, the list, the terminal whose kubeconfig
//! starts in `default`, and the refusals: someone who is not a cluster administrator, a binding
//! that lets anyone but Zeabur into the pod's namespace, the person's own computer, an apply by
//! someone no longer an administrator. Project and cluster tools pods stay apart.

#[cfg(test)]
mod tests {
    use std::net::SocketAddr;
    use std::time::Duration;

    use axum::Router;
    use axum::http::StatusCode;
    use futures_util::StreamExt as _;
    use serde_json::{Value, json};
    use tokio_tungstenite::tungstenite::Message;
    use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
    use zeabur_api::Settings;
    use zeabur_kube::k8s_openapi::api::core::v1::{Namespace, Pod};
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{ClusterError, Identity, NamespaceObjects, ServedResource};

    use crate::common::{app, send};
    use crate::support::{TestApi, node_events};

    const NAMESPACE: &str = "zeabur-terminals";
    const TOKEN: &str = "eyJhbGciOi.secret-token-of-alice.sig";
    const WAIT: Duration = Duration::from_secs(5);

    fn namespace(name: &str) -> Namespace {
        serde_json::from_value(json!({"metadata": {"name": name}})).unwrap()
    }

    fn cluster() -> MemoryCluster {
        MemoryCluster::new(State {
            identity: Identity {
                username: "zeabur:alice@example.com".to_owned(),
                groups: vec!["zeabur:admins".to_owned()],
                ..Identity::default()
            },
            namespaces: vec![namespace("shop")],
            nodes: vec![
                serde_json::from_value(json!({"metadata": {"name": "vps-2", "uid": "node-2"}}))
                    .unwrap(),
            ],
            ..State::default()
        })
    }

    /// Zeabur's own service account, which sees the terminal namespace only.
    fn zeabur() -> MemoryCluster {
        MemoryCluster::new(State {
            identity: Identity {
                username: "system:serviceaccount:zeabur:zeabur".to_owned(),
                groups: Vec::new(),
                ..Identity::default()
            },
            namespaces: vec![namespace(NAMESPACE)],
            ..State::default()
        })
    }

    fn signed(cluster: &MemoryCluster, zeabur: &MemoryCluster) -> Router {
        let mut settings = Settings::default();
        settings.terminal.tools_grace = Duration::ZERO;
        TestApi::new(cluster)
            .signed_in(TOKEN)
            .with_settings(settings)
            .with_service_account(zeabur)
            .router()
    }

    async fn plan(app: &Router) -> (StatusCode, Value) {
        send(app, "POST", "/api/v1/cluster/tools/plan", None).await
    }

    async fn apply(app: &Router) -> (StatusCode, Value) {
        send(app, "POST", "/api/v1/cluster/tools/apply", None).await
    }

    fn stored(cluster: &MemoryCluster, namespace: &str) -> Vec<Value> {
        cluster
            .inspect(|s| {
                s.objects.get(namespace).map(|o| {
                    o.pods
                        .iter()
                        .map(|p| serde_json::to_value(p).unwrap())
                        .collect()
                })
            })
            .flatten()
            .unwrap_or_default()
    }

    #[tokio::test]
    async fn zeabur_starts_an_administrators_cluster_tools_pod_in_the_terminal_namespace() {
        let cluster = cluster();
        let zeabur = zeabur();
        let app = signed(&cluster, &zeabur);
        let (status, planned) = plan(&app).await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        assert!(!planned.to_string().contains("secret-token"));
        assert_eq!(planned["namespace"], NAMESPACE);
        let kinds: Vec<&str> = planned["writes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|w| w["target"]["kind"].as_str().unwrap())
            .collect();
        assert_eq!(kinds, ["Pod"]);
        assert_eq!(planned["warnings"][0]["type"], "toolsPod");
        assert_eq!(planned["warnings"][0]["namespace"], NAMESPACE);
        let prefix = planned["pod"].as_str().unwrap().to_owned();
        assert!(
            prefix.ends_with('-'),
            "kube-apiserver names the pod: {prefix}"
        );

        let (status, applied) = apply(&app).await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        assert_eq!(applied["namespace"], NAMESPACE);
        let name = applied["pod"].as_str().unwrap().to_owned();
        assert!(
            name.len() > prefix.len() && name.starts_with(&prefix),
            "{name}"
        );
        assert_eq!(
            cluster.inspect(|s| s.writes.len()),
            Some(0),
            "nothing as the person"
        );
        let [pod] = stored(&zeabur, NAMESPACE).try_into().unwrap();
        assert_eq!(pod["metadata"]["name"], name.as_str());
        assert_eq!(pod["metadata"]["labels"]["zeabur.com/tools"], "cluster");
        assert!(pod["metadata"]["annotations"]["zeabur.com/project"].is_null());
        assert!(!pod.to_string().contains("secret-token"));

        let (status, again) = plan(&app).await;
        assert_eq!(status, StatusCode::OK, "{again}");
        assert_eq!(again["writes"], json!([]));
        assert_eq!(again["pod"], name.as_str());
        assert_eq!(again["warnings"][0]["type"], "toolsPodReused");

        let (_, listed) = send(&app, "GET", "/api/v1/cluster/tools", None).await;
        assert_eq!(listed["available"], true);
        assert_eq!(listed["namespace"], NAMESPACE);
        assert_eq!(listed["pods"][0]["name"], name.as_str());

        let (_, project) = send(&app, "GET", "/api/v1/projects/shop/tools", None).await;
        assert_eq!(project["pods"], json!([]));
    }

    /// Starts the person's tools pod, which runs at once; its name.
    async fn running(app: &Router, zeabur: &MemoryCluster) -> String {
        let (status, applied) = apply(app).await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        zeabur.update(|state| {
            let pod = &mut state.objects.get_mut(NAMESPACE).unwrap().pods[0];
            pod.status = Some(
                serde_json::from_value(json!({"phase": "Running",
                    "containerStatuses": [{"name": "tools", "image": "k8s", "imageID": "",
                    "ready": true, "restartCount": 0, "state": {"running": {}}}]}))
                .unwrap(),
            );
        });
        applied["pod"].as_str().unwrap().to_owned()
    }

    #[tokio::test]
    async fn with_a_server_the_terminal_is_that_servers_own_shell() {
        let cluster = cluster();
        let zeabur = zeabur();
        let app = signed(&cluster, &zeabur);
        let name = running(&app, &zeabur).await;
        let address = serve(app).await;
        let path = format!("/api/v1/cluster/tools/{name}/terminal?node=vps-2");
        let mut socket = connect(address, &path).await;
        assert_eq!(frame(&mut socket).await["type"], "ready");
        let prompt = tokio::time::timeout(Duration::from_secs(5), socket.next())
            .await
            .expect("a prompt in time")
            .unwrap()
            .unwrap();
        assert_eq!(prompt.into_data(), "root@vps-2:~# ");
        let [event] = node_events(&cluster).try_into().unwrap();
        assert_eq!(event["metadata"]["namespace"], "default");
        assert_eq!(event["reason"], "NodeShellOpened");
        assert_eq!(event["regarding"]["kind"], "Node");
        assert_eq!(event["regarding"]["name"], "vps-2");
        assert_eq!(event["regarding"]["uid"], "node-2");
        assert_eq!(
            event["note"],
            format!(
                "zeabur:alice@example.com opened a root shell on this node in pod \
                 {NAMESPACE}/{name}."
            )
        );
        assert_eq!(node_events(&zeabur), Vec::<Value>::new());
    }

    /// A page that closes does not end the shell on the server by itself.
    #[tokio::test]
    async fn the_pod_on_the_server_is_deleted_when_the_page_closes() {
        let cluster = cluster();
        let zeabur = zeabur();
        let app = signed(&cluster, &zeabur);
        let name = running(&app, &zeabur).await;
        let address = serve(app).await;
        let path = format!("/api/v1/cluster/tools/{name}/terminal?node=vps-2");
        let mut socket = connect(address, &path).await;
        assert_eq!(frame(&mut socket).await["type"], "ready");
        let command = zeabur.inspect(|s| s.execs.clone()).unwrap().pop().unwrap();
        let id = command.last().unwrap();
        let debug = |name: &str, id: &str| -> Pod {
            serde_json::from_value(
                json!({"metadata": {"name": name, "namespace": "kube-system",
                "uid": name, "labels": {"zeabur.com/server-terminal": id}}}),
            )
            .unwrap()
        };
        cluster.update(|s| {
            s.namespaces.push(namespace("kube-system"));
            s.objects.insert(
                "kube-system".to_owned(),
                NamespaceObjects {
                    namespace: "kube-system".to_owned(),
                    pods: vec![debug("ours", id), debug("another", "0011")],
                    ..NamespaceObjects::default()
                },
            );
        });
        drop(socket);
        let left = || {
            stored(&cluster, "kube-system")
                .iter()
                .map(|pod| pod["metadata"]["name"].as_str().unwrap().to_owned())
                .collect::<Vec<_>>()
        };
        tokio::time::timeout(Duration::from_secs(5), async {
            while left().len() == 2 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("the pod is deleted");
        assert_eq!(left(), ["another"]);
    }

    #[tokio::test]
    async fn without_the_event_about_the_server_no_shell_opens_on_it() {
        let cluster = cluster();
        let zeabur = zeabur();
        let app = signed(&cluster, &zeabur);
        let name = running(&app, &zeabur).await;
        cluster.update(|s| {
            s.forbidden_writes
                .insert("Event/zeabur-node-shell-vps-2-".to_owned());
        });
        let address = serve(app).await;
        let path = format!("/api/v1/cluster/tools/{name}/terminal?node=vps-2");
        let mut socket = connect(address, &path).await;
        let refused = frame(&mut socket).await;
        assert_eq!(refused["type"], "error", "{refused}");
        assert_eq!(refused["problem"]["status"], 403, "{refused}");
        assert_eq!(node_events(&cluster), Vec::<Value>::new());
    }

    #[tokio::test]
    async fn the_terminal_starts_kubectl_in_the_default_namespace() {
        let cluster = cluster();
        let zeabur = zeabur();
        let app = signed(&cluster, &zeabur);
        let name = running(&app, &zeabur).await;

        let address = serve(app).await;
        let mut socket = connect(address, &format!("/api/v1/cluster/tools/{name}/terminal")).await;
        assert_eq!(
            frame(&mut socket).await,
            json!({"type": "ready", "container": "tools"})
        );
        let runs = zeabur.inspect(|s| s.runs.clone()).unwrap();
        let [setup] = runs.as_slice() else {
            panic!("one setup run: {runs:?}")
        };
        assert_eq!(setup.pod, format!("{NAMESPACE}/{name}"));
        assert!(!setup.command.iter().any(|a| a.contains("secret-token")));
        let config: Value = serde_json::from_slice(&setup.input).unwrap();
        assert_eq!(config["contexts"][0]["context"]["namespace"], "default");
    }

    #[tokio::test(start_paused = true)]
    async fn both_launchers_follow_the_server_binding() {
        let server = zeabur();
        let app = signed(&cluster(), &server);
        for path in ["/api/v1/projects/shop/tools", "/api/v1/cluster/tools"] {
            let (_, listed) = send(&app, "GET", path, None).await;
            assert_eq!(listed["available"], true, "{listed}");
        }
        server.update(|s| {
            s.refused_rights.insert("create pods".to_owned());
        });
        tokio::time::advance(Duration::from_secs(10)).await;
        for path in ["/api/v1/projects/shop/tools", "/api/v1/cluster/tools"] {
            let (_, listed) = send(&app, "GET", path, None).await;
            assert_eq!(listed["unavailable"], "disabled-by-admin", "{listed}");
            assert_eq!(listed["available"], false);
        }
        let (status, problem) = plan(&app).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(problem["code"], "disabled_by_admin", "{problem}");
        let (status, catalog) = send(&app, "GET", "/api/v1/cluster/catalog", None).await;
        assert_eq!(status, StatusCode::OK, "{catalog}");
        assert!(catalog.get("version").is_some_and(Value::is_string));
        server.update(|s| {
            s.refused_rights.clear();
        });
        tokio::time::advance(Duration::from_secs(10)).await;
        assert_eq!(plan(&app).await.0, StatusCode::OK);
    }

    #[tokio::test]
    async fn a_failed_tools_review_is_not_an_administrator_refusal() {
        let server = zeabur();
        server.update(|s| {
            s.review = Some(|_| {
                Box::pin(std::future::ready(Err(ClusterError::Transport(
                    "offline".into(),
                ))))
            });
        });
        let app = signed(&cluster(), &server);
        for path in ["/api/v1/projects/shop/tools", "/api/v1/cluster/tools"] {
            let (status, listed) = send(&app, "GET", path, None).await;
            assert_eq!(status, StatusCode::OK);
            assert_eq!(listed.get("unavailable"), Some(&json!("unavailable")));
        }
        let (status, problem) = plan(&app).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(problem.get("code"), Some(&json!("unavailable")));
        server.update(|s| s.review = None);
        assert_eq!(plan(&app).await.0, StatusCode::OK);
    }

    #[tokio::test]
    async fn the_catalog_is_live_without_its_copy() {
        let server = zeabur();
        server.update(|s| {
            s.refused_rights.insert("patch configmaps".to_owned());
        });
        let app = TestApi::new(&cluster())
            .signed_in(TOKEN)
            .with_settings(Settings {
                namespace: Some("zeabur".to_owned()),
                ..Settings::default()
            })
            .with_service_account(&server)
            .router();
        let (_, catalog) = send(&app, "GET", "/api/v1/cluster/catalog", None).await;
        assert_eq!(catalog["cacheError"], Value::Null, "{catalog}");
        assert!(catalog["version"].is_string());
    }

    #[tokio::test]
    async fn someone_who_is_not_a_cluster_administrator_is_refused() {
        let cluster = cluster();
        cluster.update(|s| s.cluster_wide_denied = true);
        let zeabur = zeabur();
        let app = signed(&cluster, &zeabur);
        let (status, refused) = plan(&app).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{refused}");
        assert_eq!(
            refused["denied"],
            json!({"verb": "*", "group": "*", "resource": "*"})
        );
        let (status, _) = send(&app, "GET", "/api/v1/cluster/tools", None).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(stored(&zeabur, NAMESPACE), Vec::<Value>::new());
    }

    #[tokio::test]
    async fn on_a_persons_own_computer_there_is_no_cluster_tools_pod() {
        let app = app(&cluster());
        let (status, refused) = plan(&app).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{refused}");
        assert_eq!(
            refused["fixKey"]["key"],
            "problem.badRequest.fix.toolsLocally"
        );
        let (_, tools) = send(&app, "GET", "/api/v1/cluster/tools", None).await;
        assert_eq!(tools["available"], false);
    }

    /// RBAC served, and an operator's service account that may exec into pods in every namespace,
    /// as CloudNativePG's `cnpg-cloudnative-pg` ClusterRole grants.
    fn with_operator_exec(cluster: &MemoryCluster) {
        cluster.update(|s| {
            for (plural, kind, namespaced) in [
                ("clusterroles", "ClusterRole", false),
                ("clusterrolebindings", "ClusterRoleBinding", false),
                ("roles", "Role", true),
                ("rolebindings", "RoleBinding", true),
            ] {
                s.served.push(ServedResource::readable(
                    "rbac.authorization.k8s.io",
                    "v1",
                    plural,
                    kind,
                    namespaced,
                ));
            }
            for (kind, body) in [
                (
                    "ClusterRole",
                    json!({"metadata": {"name": "cnpg-cloudnative-pg"}, "rules": [
                        {"apiGroups": [""], "resources": ["pods/exec"],
                         "verbs": ["create", "get"]}]}),
                ),
                (
                    "ClusterRoleBinding",
                    json!({"metadata": {"name": "cnpg-cloudnative-pg"},
                        "roleRef": {"kind": "ClusterRole", "name": "cnpg-cloudnative-pg"},
                        "subjects": [{"kind": "ServiceAccount", "name": "cnpg-cloudnative-pg",
                                      "namespace": "cnpg-system"}]}),
                ),
            ] {
                let mut object = body;
                object["apiVersion"] = json!("rbac.authorization.k8s.io/v1");
                object["kind"] = json!(kind);
                s.dynamic.push(serde_json::from_value(object).unwrap());
            }
        });
    }

    #[tokio::test]
    async fn an_operator_that_may_exec_everywhere_does_not_keep_the_terminal_closed() {
        let cluster = cluster();
        with_operator_exec(&cluster);
        let zeabur = zeabur();
        let app = signed(&cluster, &zeabur);
        let (status, planned) = plan(&app).await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        let (status, applied) = apply(&app).await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        assert_eq!(stored(&zeabur, NAMESPACE).len(), 1);
    }

    #[tokio::test]
    async fn an_apply_works_the_plan_out_again_so_a_pod_started_since_is_used() {
        let cluster = cluster();
        let zeabur = zeabur();
        let app = signed(&cluster, &zeabur);
        let (_, planned) = plan(&app).await;
        assert_eq!(planned["writes"].as_array().unwrap().len(), 1);
        let (status, first) = apply(&app).await;
        assert_eq!(status, StatusCode::OK, "{first}");
        let (status, second) = apply(&app).await;
        assert_eq!(status, StatusCode::OK, "{second}");
        assert_eq!(second["pod"], first["pod"]);
        assert_eq!(stored(&zeabur, NAMESPACE).len(), 1);
    }

    #[tokio::test]
    async fn an_apply_is_refused_to_someone_no_longer_a_cluster_administrator() {
        let cluster = cluster();
        let zeabur = zeabur();
        let app = signed(&cluster, &zeabur);
        let (status, planned) = plan(&app).await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        cluster.update(|s| s.cluster_wide_denied = true);
        let (status, refused) = apply(&app).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{refused}");
        assert_eq!(stored(&zeabur, NAMESPACE), Vec::<Value>::new());
    }

    type Socket = tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >;

    async fn serve(router: Router) -> SocketAddr {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        address
    }

    async fn connect(address: SocketAddr, path: &str) -> Socket {
        let mut request = format!("ws://{address}{path}")
            .into_client_request()
            .unwrap();
        request
            .headers_mut()
            .insert("origin", format!("http://{address}").parse().unwrap());
        tokio_tungstenite::connect_async(request).await.unwrap().0
    }

    async fn frame(socket: &mut Socket) -> Value {
        loop {
            let message = tokio::time::timeout(WAIT, socket.next())
                .await
                .expect("no message in time")
                .expect("the socket ended")
                .unwrap();
            if let Message::Text(text) = &message {
                return serde_json::from_str(text).unwrap();
            }
        }
    }
}
