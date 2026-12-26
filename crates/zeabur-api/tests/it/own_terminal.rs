//! Terminals in the person's own terminal app: what `kubectl` is asked to run, and what the page
//! gets where no terminal may start.

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use axum::Router;
    use axum::http::StatusCode;
    use serde_json::{Value, json};
    use zeabur_api::own_terminal::{App, AppError, Kubectl, Output, OwnTerminal};
    use zeabur_kube::k8s_openapi::api::core::v1::Pod;
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{Identity, NamespaceObjects};

    use crate::common::send;
    use crate::support::{TestApi, node_events};

    const KUBECONFIG: &str = "/Users/ada/it's here/config";
    const POD: &str = "node-debugger-vps-1-x7k2p";

    /// A computer that writes down what it is asked to run.
    #[derive(Default)]
    struct Computer {
        ran: Mutex<Vec<Vec<String>>>,
        opened: Mutex<Vec<Vec<String>>>,
        beside: Mutex<Option<Vec<String>>>,
        /// The wait for the end of a terminal loses its connection.
        wait_breaks: bool,
        /// Why no terminal opens.
        broken: Option<AppError>,
        missing_app: Option<String>,
    }

    impl App for Computer {
        fn kubectl(&self, args: Vec<String>) -> Output<'_> {
            let said = if args.iter().any(|arg| arg == "debug") {
                format!("Creating debugging pod {POD} with container debugger on node vps-1.\n")
            } else {
                String::new()
            };
            let broke = self.wait_breaks && args.iter().any(|arg| arg.ends_with("Ready=false"));
            self.ran.lock().unwrap().push(args);
            Box::pin(std::future::ready(if broke {
                Err(AppError::Failed("connection lost".to_owned()))
            } else {
                Ok(said)
            }))
        }

        fn open(
            &self,
            args: Vec<String>,
            beside: Option<Vec<String>>,
        ) -> Output<'_, Option<String>> {
            let opened = self.broken.clone().map_or_else(
                || {
                    self.opened.lock().unwrap().push(args);
                    *self.beside.lock().unwrap() = beside;
                    Ok(self.missing_app.clone())
                },
                Err,
            );
            Box::pin(std::future::ready(opened))
        }
    }

    fn cluster() -> MemoryCluster {
        let pod: Pod = serde_json::from_value(json!({
            "metadata": {"name": "web-1", "namespace": "shop"},
            "spec": {"containers": [{"name": "web", "image": "nginx:1.29"},
                                    {"name": "worker", "image": "worker:1"}]},
            "status": {"phase": "Running", "containerStatuses": [
                {"name": "web", "image": "nginx:1.29", "imageID": "", "ready": true,
                 "restartCount": 0, "state": {"running": {}}},
                {"name": "worker", "image": "worker:1", "imageID": "", "ready": true,
                 "restartCount": 0, "state": {"running": {}}}
            ]}
        }))
        .unwrap();
        MemoryCluster::new(State {
            identity: Identity {
                username: "ada".to_owned(),
                ..Identity::default()
            },
            nodes: vec![
                serde_json::from_value(json!({"metadata": {"name": "vps-1", "uid": "node-1"}}))
                    .unwrap(),
            ],
            objects: BTreeMap::from([(
                "shop".to_owned(),
                NamespaceObjects {
                    namespace: "shop".to_owned(),
                    pods: vec![pod],
                    ..NamespaceObjects::default()
                },
            )]),
            ..State::default()
        })
    }

    fn on(cluster: &MemoryCluster, app: Option<&Arc<Computer>>) -> Router {
        TestApi::new(cluster)
            .with_own_terminal(OwnTerminal {
                kubectl: Kubectl {
                    kubeconfig: Some(PathBuf::from(KUBECONFIG)),
                    context: Some("prod eu".to_owned()),
                    server: Some("https://192.0.2.1:6443".to_owned()),
                },
                app: app.map(|app| -> Arc<dyn App> { Arc::<Computer>::clone(app) }),
            })
            .router()
    }

    async fn open(app: &Router, terminal: Value) -> (StatusCode, Value) {
        send(app, "POST", "/api/v1/terminals", Some(&terminal)).await
    }

    fn web() -> Value {
        json!({"op": "container", "project": "shop", "pod": "web-1", "container": "worker"})
    }

    /// The arguments after the ones that name the cluster, which every command starts with.
    fn after_cluster(args: &[String]) -> Vec<&str> {
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        assert_eq!(
            args[..3],
            [
                "--kubeconfig=/Users/ada/it's here/config",
                "--context=prod eu",
                "--server=https://192.0.2.1:6443"
            ]
        );
        args[3..].to_vec()
    }

    #[tokio::test]
    async fn the_session_says_where_to_open_a_terminal() {
        let computer = Arc::new(Computer::default());
        for (app, mode) in [(Some(&computer), "app"), (None, "command")] {
            let (_, session) = send(&on(&cluster(), app), "GET", "/api/v1/session", None).await;
            assert_eq!(session["ownTerminal"], mode);
        }
    }

    #[tokio::test]
    async fn a_container_opens_in_the_terminal_app_with_the_windows_cluster() {
        let computer = Arc::new(Computer::default());
        let api = on(&cluster(), Some(&computer));
        let (status, answer) = open(&api, web()).await;
        assert_eq!(status, StatusCode::OK, "{answer}");
        assert_eq!(answer, json!({"type": "opened", "debug": false}));
        let opened = computer.opened.lock().unwrap().clone();
        assert_eq!(
            after_cluster(&opened[0]),
            [
                "exec", "-it", "-n", "shop", "web-1", "-c", "worker", "--", "sh"
            ]
        );
    }

    #[tokio::test]
    async fn a_folder_reaches_the_shell_as_one_argument() {
        let computer = Arc::new(Computer::default());
        let api = on(&cluster(), Some(&computer));
        let mut terminal = web();
        terminal["folder"] = json!("/srv/it's \"$(id)\"; ls");
        let (status, answer) = open(&api, terminal).await;
        assert_eq!(status, StatusCode::OK, "{answer}");
        let opened = computer.opened.lock().unwrap().clone();
        assert_eq!(
            after_cluster(&opened[0])[7..],
            [
                "--",
                "sh",
                "-c",
                "cd -- \"$1\"; exec sh",
                "sh",
                "/srv/it's \"$(id)\"; ls"
            ]
        );
    }

    #[tokio::test]
    async fn a_container_without_a_shell_opens_a_debug_container() {
        let cluster = cluster();
        cluster.update(|s| s.without_shell = BTreeSet::from(["shop/web-1".to_owned()]));
        let computer = Arc::new(Computer::default());
        let (_, answer) = open(&on(&cluster, Some(&computer)), web()).await;
        assert_eq!(answer["debug"], true);
        let opened = computer.opened.lock().unwrap().clone();
        let args = after_cluster(&opened[0]);
        assert_eq!(args[..5], ["debug", "-it", "-n", "shop", "web-1"]);
        assert!(args.contains(&"--target=worker"));
    }

    #[tokio::test]
    async fn a_chosen_app_that_is_gone_is_named() {
        let computer = Computer {
            missing_app: Some("WezTerm".to_owned()),
            ..Computer::default()
        };
        let (_, answer) = open(&on(&cluster(), Some(&Arc::new(computer))), web()).await;
        assert_eq!(answer["missingApp"], "WezTerm");
    }

    /// The pod of a server's terminal is deleted when the terminal ends, and when it never opens.
    #[tokio::test]
    async fn a_servers_terminal_opens_in_a_pod_that_goes_with_it() {
        let refused = "The application cannot be opened.";
        for (broken, why) in [
            (None, Value::Null),
            (Some(AppError::NoTerminal), json!("noTerminal")),
            (
                Some(AppError::Failed(refused.to_owned())),
                json!("notStarted"),
            ),
        ] {
            let opens = broken.is_none();
            let computer = Arc::new(Computer {
                broken,
                ..Computer::default()
            });
            let api = on(&cluster(), Some(&computer));
            let (status, answer) = open(&api, json!({"op": "server", "node": "vps-1"})).await;
            assert_eq!(status, StatusCode::OK, "{answer}");
            assert_eq!(answer["type"], if opens { "opened" } else { "command" });
            assert_eq!(answer["why"], why);
            assert_eq!(
                answer["said"],
                if why == "notStarted" {
                    json!(refused)
                } else {
                    Value::Null
                }
            );
            if opens {
                assert_eq!(answer["limitHours"], 4);
                let opened = computer.opened.lock().unwrap().clone();
                assert_eq!(
                    after_cluster(&opened[0]),
                    [
                        "--namespace=kube-system",
                        "exec",
                        "-it",
                        POD,
                        "--",
                        "sh",
                        "/tmp/enter"
                    ]
                );
                let beside = computer.beside.lock().unwrap().clone().unwrap();
                assert_eq!(
                    after_cluster(&beside)[..6],
                    ["--namespace=kube-system", "exec", "-i", POD, "--", "sh"]
                );
            }
            let removed = async {
                loop {
                    let ran = computer.ran.lock().unwrap().clone();
                    if ran.iter().any(|args| {
                        after_cluster(args).contains(&"delete") && args.iter().any(|a| a == POD)
                    }) {
                        return;
                    }
                    tokio::task::yield_now().await;
                }
            };
            tokio::time::timeout(Duration::from_secs(5), removed)
                .await
                .expect("the pod is deleted");
        }
    }

    /// The wait can fail while the shell is in use, so the pod stays for the next sweep.
    #[tokio::test]
    async fn a_wait_that_breaks_does_not_delete_the_pod_of_an_open_terminal() {
        let computer = Arc::new(Computer {
            wait_breaks: true,
            ..Computer::default()
        });
        let api = on(&cluster(), Some(&computer));
        let (_, answer) = open(&api, json!({"op": "server", "node": "vps-1"})).await;
        assert_eq!(answer["type"], "opened", "{answer}");
        // Nothing holds the app once the task that watches the terminal is done.
        drop(api);
        tokio::time::timeout(Duration::from_secs(5), async {
            while Arc::strong_count(&computer) > 1 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("the wait ends");
        let ran = computer.ran.lock().unwrap().clone();
        let last = after_cluster(ran.last().unwrap());
        assert!(last.contains(&"--for=condition=Ready=false"), "{last:?}");
        // It is marked before anything that can fail, so a sweep finds it.
        let marked = |args: &Vec<String>| after_cluster(args).contains(&"label");
        assert_eq!(ran.iter().position(marked), Some(2), "{ran:?}");
    }

    #[tokio::test]
    async fn a_servers_terminal_leaves_an_event_that_names_who_opened_it() {
        let cluster = cluster();
        let api = on(&cluster, Some(&Arc::default()));
        let (status, answer) = open(&api, json!({"op": "server", "node": "vps-1"})).await;
        assert_eq!(status, StatusCode::OK, "{answer}");
        let [event] = node_events(&cluster).try_into().unwrap();
        assert_eq!(event["reason"], "NodeShellOpened");
        assert_eq!(event["regarding"]["name"], "vps-1");
        assert_eq!(event["regarding"]["uid"], "node-1");
        assert_eq!(event["related"]["name"], POD);
        assert_eq!(
            event["note"],
            format!("ada opened a root shell on this node in pod kube-system/{POD}.")
        );
    }

    #[tokio::test]
    async fn without_the_event_no_terminal_opens_and_the_pod_is_deleted() {
        let cluster = cluster();
        cluster.update(|s| {
            s.forbidden_writes
                .insert("Event/zeabur-node-shell-vps-1-".to_owned());
        });
        let computer = Arc::new(Computer::default());
        let api = on(&cluster, Some(&computer));
        let (status, answer) = open(&api, json!({"op": "server", "node": "vps-1"})).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{answer}");
        assert!(computer.opened.lock().unwrap().is_empty());
        let ran = computer.ran.lock().unwrap().clone();
        let last = after_cluster(ran.last().unwrap());
        assert!(last.contains(&"delete") && last.contains(&POD), "{last:?}");
    }

    #[tokio::test]
    async fn a_server_is_for_cluster_administrators() {
        let cluster = cluster();
        cluster.update(|s| {
            s.cluster_wide_denied = true;
        });
        let computer = Arc::new(Computer::default());
        let api = on(&cluster, Some(&computer));
        let (status, _) = open(&api, json!({"op": "server", "node": "vps-1"})).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert!(computer.ran.lock().unwrap().is_empty());
    }

    /// `zeaburctl ui` has no app, so no request to it can start a program.
    #[tokio::test]
    async fn a_page_in_a_browser_gets_the_command() {
        let api = on(&cluster(), None);
        let (_, account) = send(&api, "GET", "/api/v1/account", None).await;
        assert_eq!(account["ownTerminal"], "command");
        let (status, answer) = open(&api, json!({"op": "server", "node": "vps-1"})).await;
        assert_eq!(status, StatusCode::OK, "{answer}");
        assert_eq!(answer["why"], "browser");
        let command = answer["command"].as_str().unwrap();
        assert!(
            command.starts_with(
                r"kubectl '--kubeconfig=/Users/ada/it'\''s here/config' '--context=prod eu' "
            ),
            "{command}"
        );
        assert!(command.contains(" debug node/vps-1 -it "), "{command}");
    }

    #[tokio::test]
    async fn names_that_are_no_names_and_commands_from_the_page_are_refused() {
        let computer = Arc::new(Computer::default());
        let api = on(&cluster(), Some(&computer));
        for terminal in [
            json!({"op": "server", "node": "vps-1; id"}),
            json!({"op": "server", "node": "--kubeconfig=/tmp/other"}),
            json!({"op": "container", "project": "shop", "pod": "$(id)"}),
            json!({"op": "container", "project": "shop", "pod": "web-1", "folder": "tmp"}),
            json!({"op": "container", "project": "shop", "pod": "web-1", "folder": "/a\nb"}),
        ] {
            let (status, answer) = open(&api, terminal).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{answer}");
        }
        assert!(computer.ran.lock().unwrap().is_empty());
        assert!(computer.opened.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn in_the_cluster_no_terminal_opens_outside_the_page() {
        let (status, _) = open(&TestApi::new(&cluster()).router(), web()).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
}
