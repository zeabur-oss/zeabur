//! Creating a project, adopting a namespace, letting it go and a project's details through the API,
//! against an in-memory cluster: the write is one patch of the Namespace, cluster-scoped; the list
//! shows the result; a system namespace and a refused patch get typed problems.

#[cfg(test)]
mod tests {
    use axum::Router;
    use axum::http::StatusCode;
    use serde_json::{Value, json};
    use zeabur_api::Settings;
    use zeabur_api::settings::IdentitySettings;
    use zeabur_core::names::MANAGE_VERB;
    use zeabur_core::problem::Status;
    use zeabur_kube::k8s_openapi::api::core::v1::Namespace;
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{AccessRule, AccessRules, Identity, WriteBody};

    use crate::common::{app, apply_body, plan_and_apply, send};
    use crate::support::{TestApi, resume_of};

    fn namespace(name: &str, labels: &Value) -> Namespace {
        serde_json::from_value(json!({"apiVersion": "v1", "kind": "Namespace",
            "metadata": {"name": name, "resourceVersion": "5", "labels": labels}}))
        .unwrap()
    }

    fn cluster() -> MemoryCluster {
        MemoryCluster::new(State {
            identity: Identity {
                username: "alice".to_owned(),
                groups: vec!["developers".to_owned()],
                ..Identity::default()
            },
            namespaces: vec![
                namespace("kube-system", &json!({})),
                namespace("shop", &json!({"team": "web"})),
            ],
            ..State::default()
        })
    }

    async fn summary(app: &Router, name: &str) -> Value {
        let (status, list) = send(app, "GET", "/api/v1/projects", None).await;
        assert_eq!(status, StatusCode::OK, "{list}");
        list["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["name"] == name)
            .cloned()
            .unwrap()
    }

    #[tokio::test]
    async fn adopting_a_namespace_with_empty_labels_previews_no_removal() {
        let cluster = MemoryCluster::new(State {
            namespaces: vec![namespace("shop", &json!({}))],
            ..State::default()
        });
        let app = app(&cluster);
        let (status, plan) = send(
            &app,
            "POST",
            "/api/v1/projects/shop/plan",
            Some(&json!({"changes": [{"op": "adopt"}]})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        assert_eq!(plan["preview"]["removals"], json!([]), "{plan}");
        assert_eq!(
            plan["objects"][0]["changes"],
            json!([{"path": "metadata.labels.zeabur.com/project", "after": "true"}])
        );
    }

    #[tokio::test]
    async fn adopting_then_letting_go_patches_only_the_label_of_the_namespace() {
        let cluster = cluster();
        let app = app(&cluster);
        assert_eq!(summary(&app, "shop").await["adopted"], false);

        let (status, applied) = plan_and_apply(&app, "shop", json!([{"op": "adopt"}])).await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        assert_eq!(applied["applied"][0]["target"]["kind"], "Namespace");
        let shop = summary(&app, "shop").await;
        assert_eq!(shop["adopted"], true);
        let writes = cluster.inspect(|s| s.writes.clone()).unwrap();
        assert_eq!(writes.len(), 1);
        // Cluster-scoped, and the patch adds the one label after pinning the object as read.
        assert_eq!(writes[0].target.namespace, "");
        assert_eq!(
            writes[0].body,
            WriteBody::JsonPatch(
                serde_json::from_value(json!([
                    {"op": "test", "path": "/metadata/uid", "value": "uid-Namespace--shop"},
                    {"op": "test", "path": "/metadata/resourceVersion", "value": "5"},
                    {"op": "test", "path": "/metadata/labels", "value": {"team":"web"}},
                    {"op": "add", "path": "/metadata/labels/zeabur.com~1project", "value": "true"}
                ]))
                .unwrap()
            )
        );

        let (status, applied) = plan_and_apply(
            &app,
            "shop",
            json!([{"op": "details", "displayName": "Web shop", "icon": "storefront"}]),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        let shop = summary(&app, "shop").await;
        assert_eq!(
            (&shop["displayName"], &shop["icon"]),
            (&json!("Web shop"), &json!("storefront"))
        );

        let (status, applied) = plan_and_apply(&app, "shop", json!([{"op": "unadopt"}])).await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        let stored = cluster
            .inspect(|s| {
                s.namespaces
                    .iter()
                    .find(|n| n.metadata.name.as_deref() == Some("shop"))
                    .cloned()
            })
            .flatten()
            .unwrap();
        // Only the project label went; the other label and the details stay.
        assert_eq!(
            stored
                .metadata
                .labels
                .unwrap()
                .into_iter()
                .collect::<Vec<_>>(),
            [("team".to_owned(), "web".to_owned())]
        );
        assert_eq!(stored.metadata.annotations.unwrap().len(), 2);
        assert_eq!(summary(&app, "shop").await["adopted"], false);
    }

    #[tokio::test]
    async fn a_system_namespace_is_refused_with_its_own_type() {
        let cluster = cluster();
        let app = app(&cluster);
        assert_eq!(summary(&app, "kube-system").await["system"], true);
        let (status, problem) = plan_and_apply(&app, "kube-system", json!([{"op": "adopt"}])).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{problem}");
        assert_eq!(problem["type"], "/problems/system-namespace");
        assert_eq!(problem["kind"], "system-namespace");
        assert_eq!(
            cluster.inspect(|s| (s.writes.len(), s.dry_runs)),
            Some((0, 0))
        );
    }

    /// The keys of every S3 destination are in this namespace. One that became a project before it
    /// was reserved still opens, and can stop being one.
    #[tokio::test]
    async fn the_s3_destinations_namespace_can_only_stop_being_a_project() {
        const NAME: &str = "zeabur-s3-destinations";
        let cluster = cluster();
        cluster.update(|s| {
            s.namespaces
                .push(namespace(NAME, &json!({"zeabur.com/project": "true"})));
        });
        let app = app(&cluster);
        let project = format!("/api/v1/projects/{NAME}");
        let (status, body) = send(&app, "GET", &project, None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let (status, body) = send(&app, "GET", &format!("{project}/namespace"), None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(
            (&body["adopted"], &body["system"]),
            (&json!(true), &json!(true))
        );

        let (status, applied) = plan_and_apply(&app, NAME, json!([{"op": "unadopt"}])).await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        let listed = summary(&app, NAME).await;
        assert_eq!(
            (&listed["adopted"], &listed["system"]),
            (&json!(false), &json!(true))
        );

        let (status, problem) = plan_and_apply(&app, NAME, json!([{"op": "adopt"}])).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{problem}");
        assert_eq!(problem["type"], "/problems/system-namespace");
    }

    #[tokio::test]
    async fn a_refused_patch_names_the_right_to_ask_for() {
        let cluster = cluster();
        cluster.update(|s| {
            s.forbidden_writes.insert("Namespace/shop".to_owned());
        });
        let app = app(&cluster);
        let (status, namespace) = send(&app, "GET", "/api/v1/projects/shop/namespace", None).await;
        assert_eq!(status, StatusCode::OK, "{namespace}");
        assert_eq!(
            namespace["canChange"],
            json!({"allowed": false, "denied": true})
        );
        assert_eq!(namespace["adopted"], false);
        assert_eq!(namespace["system"], false);

        let (status, problem) = plan_and_apply(&app, "shop", json!([{"op": "adopt"}])).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{problem}");
        assert_eq!(
            problem["denied"],
            json!({"verb": "patch", "group": "", "resource": "namespaces", "name": "shop"})
        );
        assert_eq!(cluster.inspect(|s| s.writes.len()), Some(0));
    }

    fn with_roles(project_roles: bool) -> Settings {
        Settings {
            identity: IdentitySettings {
                project_roles,
                ..IdentitySettings::default()
            },
            ..Settings::default()
        }
    }

    /// With the member roles, a Developer changes the details but adopting needs
    /// `zeabur-manage`; without them nothing guards the labels, so `patch` is enough.
    #[tokio::test]
    async fn adopting_needs_the_manage_verb_only_where_the_policy_guards_the_labels() {
        let cluster = cluster();
        cluster.update(|s| {
            s.refused_rights.insert(format!("{MANAGE_VERB} namespaces"));
        });
        let uri = "/api/v1/projects/shop/namespace";
        let (status, guarded) = send(
            &TestApi::new(&cluster)
                .with_settings(with_roles(true))
                .router(),
            "GET",
            uri,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{guarded}");
        assert_eq!(
            (
                &guarded["canChange"],
                &guarded["canAdopt"],
                &guarded["labelsGuarded"]
            ),
            (
                &json!({"allowed": true}),
                &json!({"allowed": false, "denied": true}),
                &json!(true)
            )
        );
        let (_, open) = send(
            &TestApi::new(&cluster)
                .with_settings(with_roles(false))
                .router(),
            "GET",
            uri,
            None,
        )
        .await;
        assert_eq!(
            (
                &open["canChange"],
                &open["canAdopt"],
                &open["labelsGuarded"]
            ),
            (
                &json!({"allowed": true}),
                &json!({"allowed": true}),
                &json!(false)
            )
        );

        cluster.update(|s| s.refused_rights.clear());
        let (_, manager) = send(
            &TestApi::new(&cluster)
                .with_settings(with_roles(true))
                .router(),
            "GET",
            uri,
            None,
        )
        .await;
        assert_eq!(manager["canAdopt"], json!({"allowed": true}));
    }

    #[tokio::test]
    async fn nobody_may_adopt_a_namespace_of_the_cluster() {
        let cluster = cluster();
        cluster.update(|s| {
            let mut system = s.namespaces[0].clone();
            system.metadata.name = Some("kube-system".to_owned());
            system.metadata.labels = None;
            s.namespaces.push(system);
        });
        let uri = "/api/v1/projects/kube-system/namespace";
        let (status, body) = send(&TestApi::new(&cluster).router(), "GET", uri, None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["canChange"], json!({"allowed": true}));
        assert_eq!(body["canAdopt"], json!({"allowed": false, "denied": true}));
    }

    fn node(name: &str, memory: &str, cpu: &str) -> zeabur_kube::k8s_openapi::api::core::v1::Node {
        serde_json::from_value(json!({
            "metadata": {"name": name, "uid": format!("uid-{name}")},
            "status": {"conditions": [{"type": "Ready", "status": "True"}],
                       "allocatable": {"cpu": cpu, "memory": memory, "pods": "110"}}
        }))
        .unwrap()
    }

    /// Build limits are the Namespace's annotations: the plan holds them to the largest node,
    /// and a person who may not patch the Namespace is refused at the apply like for any detail.
    #[tokio::test]
    async fn build_limits_stay_within_the_largest_node_and_need_the_right_to_patch_the_namespace() {
        let cluster = cluster();
        cluster.update(|s| {
            s.namespaces = vec![namespace("shop", &json!({"zeabur.com/project": "true"}))];
            s.nodes = vec![node("a", "4Gi", "2"), node("b", "16Gi", "8")];
        });
        let app = app(&cluster);
        let (_, shown) = send(&app, "GET", "/api/v1/projects/shop/namespace", None).await;
        assert_eq!(shown["maxBuildMemoryBytes"], 16_u64 << 30);
        assert_eq!(shown["maxBuildCpuMillicores"], 8000);

        let (status, problem) = plan_and_apply(
            &app,
            "shop",
            json!([{"op": "buildLimits", "buildMemory": "32Gi"}]),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{problem}");
        let (status, problem) = plan_and_apply(
            &app,
            "shop",
            json!([{"op": "buildLimits", "buildMemory": "8Gi", "buildCpu": "4"}]),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{problem}");
        let (_, shown) = send(&app, "GET", "/api/v1/projects/shop/namespace", None).await;
        assert_eq!(
            (&shown["buildMemory"], &shown["buildCpu"]),
            (&json!("8Gi"), &json!("4"))
        );

        cluster.update(|s| {
            s.forbidden_writes.insert("Namespace/shop".to_owned());
        });
        let (status, problem) = plan_and_apply(
            &app,
            "shop",
            json!([{"op": "buildLimits", "buildMemory": "2Gi", "buildCpu": "1"}]),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{problem}");
    }

    fn rule(verbs: &[&str], group: &str) -> AccessRule {
        AccessRule {
            verbs: verbs.iter().map(|&v| v.to_owned()).collect(),
            groups: vec![group.to_owned()],
        }
    }

    /// A Viewer's rules: read what runs, change nothing, and ask about themselves.
    fn viewer_rules() -> AccessRules {
        AccessRules {
            rules: vec![
                rule(&["get", "list", "watch"], ""),
                rule(&["get", "list", "watch"], "apps"),
                rule(&["create"], "authorization.k8s.io"),
            ],
            incomplete: false,
        }
    }

    /// A project is read-only when its rules review has no write verb; an incomplete or failed
    /// review leaves it unknown.
    #[tokio::test]
    async fn the_namespace_says_whether_the_project_is_read_only() {
        let cluster = cluster();
        let uri = "/api/v1/projects/shop/namespace";
        let app = app(&cluster);
        let shown = |rules: Option<AccessRules>| {
            cluster.update(|s| {
                s.access_rules.insert("shop".to_owned(), rules);
            });
            async {
                let (status, body) = send(&app, "GET", uri, None).await;
                assert_eq!(status, StatusCode::OK, "{body}");
                body["readOnly"].clone()
            }
        };

        let viewer = viewer_rules();
        assert_eq!(shown(Some(viewer.clone())).await, json!(true));
        cluster.update(|s| {
            s.refused_rights.insert("get pods/log".to_owned());
        });
        let (_, logs) = send(&app, "GET", uri, None).await;
        assert_eq!(
            logs["canReadLogs"],
            json!({"allowed": false, "denied": true})
        );
        // A read-only project may still let the person read secret values.
        assert_eq!(logs["canReadSecrets"], json!({"allowed": true}));
        let mut developer = viewer.clone();
        developer.rules.push(rule(&["patch"], "apps"));
        assert_eq!(shown(Some(developer)).await, json!(false));
        let incomplete = AccessRules {
            incomplete: true,
            ..viewer
        };
        assert_eq!(shown(Some(incomplete)).await, Value::Null);
        assert_eq!(shown(None).await, Value::Null);
    }

    /// Cluster actions are cluster-wide access reviews: every right in `kube-system`, as a
    /// RoleBinding of `cluster-admin` there gives, allows none of them.
    #[tokio::test]
    async fn the_cluster_says_whether_the_person_may_change_nodes_and_backups() {
        let cluster = cluster();
        let app = app(&cluster);
        let (status, open) = send(&app, "GET", "/api/v1/cluster", None).await;
        assert_eq!(status, StatusCode::OK, "{open}");
        assert_eq!(
            open["can"],
            json!({"changeNodes": {"allowed": true}, "deleteNodes": {"allowed": true}, "changeBackups": {"allowed": true}})
        );
        cluster.update(|s| {
            s.access_rules
                .insert("kube-system".to_owned(), Some(AccessRules::everything()));
            s.cluster_wide_denied = true;
        });
        let (_, member) = send(&app, "GET", "/api/v1/cluster", None).await;
        assert_eq!(
            member["can"],
            json!({"changeNodes": {"allowed": false, "denied": true}, "deleteNodes": {"allowed": false, "denied": true}, "changeBackups": {"allowed": false, "denied": true}})
        );
    }

    /// The chart's admission policy refuses a Developer's label change with `403`; the answer
    /// quotes it as `policy-denied`, not as missing rights.
    #[tokio::test]
    async fn the_policys_refusal_of_a_label_change_is_quoted() {
        let cluster = cluster();
        let words = "Only an admin can change the namespace's labels.";
        cluster.update(|s| {
            s.admission_refusals.insert(
                "Namespace/shop".to_owned(),
                Status::new(
                    403,
                    "Forbidden",
                    format!(
                        "namespaces \"shop\" is forbidden: ValidatingAdmissionPolicy \
                         'zeabur-project-namespace' with binding 'zeabur-project-namespace' \
                         denied request: {words}"
                    ),
                ),
            );
        });
        let app = TestApi::new(&cluster)
            .with_settings(with_roles(true))
            .router();
        let (status, problem) = plan_and_apply(&app, "shop", json!([{"op": "adopt"}])).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{problem}");
        assert_eq!(problem["kind"], "policy-denied");
        assert_eq!(
            problem["why"],
            json!({"key": "problem.why.policy-denied",
                   "params": {"policy": "zeabur-project-namespace", "message": words}})
        );
        assert_eq!(cluster.inspect(|s| s.writes.len()), Some(0));
    }

    #[tokio::test]
    async fn a_refused_read_of_the_namespace_names_the_get() {
        let cluster = cluster();
        cluster.update(|s| {
            s.forbidden_resources.insert("namespaces".to_owned());
        });
        let app = app(&cluster);
        let denied = json!({"verb": "get", "group": "", "resource": "namespaces", "name": "shop"});
        let (status, problem) = send(&app, "GET", "/api/v1/projects/shop/namespace", None).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{problem}");
        assert_eq!(problem["denied"], denied);

        let (status, problem) = plan_and_apply(&app, "shop", json!([{"op": "adopt"}])).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{problem}");
        assert_eq!(problem["denied"], denied);
    }

    #[tokio::test]
    async fn the_namespace_says_whether_the_person_may_change_it() {
        let cluster = cluster();
        cluster.update(|s| {
            s.namespaces.push(
                serde_json::from_value(json!({"metadata": {"name": "blog",
                "labels": {"zeabur.com/project": "true"},
                "annotations": {"zeabur.com/display-name": "Blog",
                    "zeabur.com/icon": "not-an-icon"}}}))
                .unwrap(),
            );
        });
        let app = app(&cluster);
        let (status, namespace) = send(&app, "GET", "/api/v1/projects/blog/namespace", None).await;
        assert_eq!(status, StatusCode::OK, "{namespace}");
        assert_eq!(namespace["canChange"], json!({"allowed": true}));
        assert_eq!(namespace["adopted"], true);
        assert_eq!(namespace["displayName"], "Blog");
        // An icon outside the built-in set is no icon.
        assert!(namespace.get("icon").is_none());
        let (status, _) = send(&app, "GET", "/api/v1/projects/nowhere/namespace", None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    /// Given a cluster that refuses objects in a namespace that does not exist, when a new project
    /// is planned, then only the Namespace is tried and the review says which writes wait for it.
    #[tokio::test]
    async fn the_review_of_a_new_project_says_which_writes_wait_for_its_namespace() {
        let cluster = cluster();
        cluster.update(|s| s.namespace_lifecycle = true);
        let app = app(&cluster);
        let changes = json!([{"op": "createProject", "displayName": "My app"}]);
        let plan = "/api/v1/projects/my-app/plan";
        let (status, planned) = send(&app, "POST", plan, Some(&json!({"changes": changes}))).await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        let [namespace, rest @ ..] = planned["objects"].as_array().unwrap().as_slice() else {
            panic!("{planned}");
        };
        assert!(namespace.get("waits").is_none(), "{namespace}");
        assert!(
            !rest.is_empty() && rest.iter().all(|o| o["waits"] == true),
            "{planned}"
        );
        let (status, applied) = plan_and_apply(&app, "my-app", changes).await;
        assert_eq!(status, StatusCode::OK, "{applied}");
    }

    /// Given kube-apiserver made the new namespace's `default` ServiceAccount before the apply
    /// reaches it, when the project is applied, then the same write turns its token off.
    #[tokio::test]
    async fn a_new_project_whose_default_account_is_already_made_changes_it() {
        let cluster = cluster();
        let app = app(&cluster);
        let changes = json!([{"op": "createProject", "displayName": "My app"}]);
        let (status, planned) = send(
            &app,
            "POST",
            "/api/v1/projects/my-app/plan",
            Some(&json!({"changes": changes})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        cluster.update(|s| {
            s.dynamic.push(
                serde_json::from_value(json!({"apiVersion": "v1", "kind": "ServiceAccount",
                    "metadata": {"name": "default", "namespace": "my-app"}}))
                .unwrap(),
            );
        });
        let (status, applied) = send(
            &app,
            "POST",
            "/api/v1/projects/my-app/apply",
            Some(&apply_body(&changes, &planned)),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        let writes = cluster.inspect(|s| s.writes.clone()).unwrap();
        let account = writes
            .iter()
            .find(|w| w.target.kind == "ServiceAccount")
            .expect("the default ServiceAccount is written");
        assert!(matches!(account.body, WriteBody::Apply(_)), "{account:?}");
    }

    #[tokio::test]
    async fn a_new_project_is_one_created_namespace_with_the_label_and_shows_in_the_list() {
        let cluster = cluster();
        let app = app(&cluster);
        let (_, list) = send(&app, "GET", "/api/v1/projects", None).await;
        assert_eq!(list["canCreate"], json!({"allowed": true}), "{list}");

        let (status, applied) = plan_and_apply(
            &app,
            "my-app",
            json!([{"op": "createProject", "displayName": "My app"}]),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        let writes = cluster.inspect(|s| s.writes.clone()).unwrap();
        assert_eq!(writes[0].target.namespace, "");
        assert_eq!(writes[0].target.plural, "namespaces");
        assert!(matches!(writes[0].body, WriteBody::Create(_)));
        let account = writes
            .iter()
            .find(|w| w.target.kind == "ServiceAccount")
            .expect("the default ServiceAccount is written");
        assert_eq!(
            (
                account.target.namespace.as_str(),
                account.target.name.as_str()
            ),
            ("my-app", "default")
        );
        assert!(
            matches!(&account.body, WriteBody::Apply(b) if b["automountServiceAccountToken"] == false),
            "{account:?}"
        );
        let created = summary(&app, "my-app").await;
        assert_eq!(created["adopted"], true, "{created}");
        assert_eq!(created["displayName"], "My app", "{created}");

        let (status, taken) = send(
            &app,
            "POST",
            "/api/v1/projects/shop/plan",
            Some(&json!({"changes": [{"op": "createProject"}]})),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{taken}");
    }

    #[tokio::test]
    async fn the_list_says_whether_the_person_may_read_each_namespace_that_is_not_a_project() {
        let cluster = cluster();
        cluster.update(|s| {
            s.cluster_wide_denied = true;
            s.namespaces
                .push(serde_json::from_value(json!({"metadata": {"name": "legacy"}})).unwrap());
        });
        let app = app(&cluster);
        let (_, list) = send(&app, "GET", "/api/v1/projects", None).await;
        let legacy = |list: &Value| {
            list["items"]
                .as_array()
                .and_then(|items| items.iter().find(|p| p["name"] == "legacy"))
                .map(|p| p["canRead"].clone())
        };
        assert_eq!(
            list["canCreate"],
            json!({"allowed": false, "denied": true}),
            "{list}"
        );
        assert_eq!(legacy(&list), Some(json!({"allowed": true})), "{list}");

        cluster.update(|s| {
            s.refused_rights.insert("list pods".to_owned());
        });
        let (_, list) = send(&app, "GET", "/api/v1/projects", None).await;
        assert_eq!(
            legacy(&list),
            Some(json!({"allowed": false, "denied": true})),
            "{list}"
        );
    }

    #[tokio::test]
    async fn the_namespaces_of_zeabur_and_of_platform_components_are_system_ones() {
        let cluster = cluster();
        cluster.update(|s| {
            s.namespaces.extend([
                namespace("zeabur", &json!({})),
                namespace("zeabur-api-tokens", &json!({})),
                namespace("zeabur-s3-destinations", &json!({})),
                namespace("observability", &json!({"zeabur.com/platform": "true"})),
            ]);
        });
        let app = TestApi::new(&cluster)
            .with_settings(Settings {
                namespace: Some("zeabur".to_owned()),
                ..Settings::default()
            })
            .router();
        for (name, system) in [
            ("zeabur", true),
            ("zeabur-api-tokens", true),
            ("zeabur-s3-destinations", true),
            ("observability", true),
            ("shop", false),
        ] {
            assert_eq!(summary(&app, name).await["system"], system, "{name}");
            let path = format!("/api/v1/projects/{name}/namespace");
            let (_, alone) = send(&app, "GET", &path, None).await;
            assert_eq!(alone["system"], system, "{alone}");
        }
    }

    #[tokio::test]
    async fn the_namespace_of_s3_destinations_is_never_a_project() {
        let cluster = cluster();
        cluster.update(|s| {
            s.namespaces
                .push(namespace("zeabur-s3-destinations", &json!({})));
        });
        let (status, problem) = plan_and_apply(
            &app(&cluster),
            "zeabur-s3-destinations",
            json!([{"op": "adopt"}]),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{problem}");
        assert_eq!(problem["type"], "/problems/system-namespace");
    }

    #[tokio::test]
    async fn a_person_who_may_read_every_namespace_is_not_reviewed_for_each() {
        let cluster = cluster();
        let recorded = zeabur_kube::recording::Recording::new(cluster.clone());
        let app = app(&recorded);
        let reviews = async || {
            let before = recorded.tally().get("review_access").copied().unwrap_or(0);
            let (_, list) = send(&app, "GET", "/api/v1/projects", None).await;
            (recorded.tally()["review_access"] - before, list)
        };
        let (few, _) = reviews().await;
        cluster.update(|s| {
            for name in ["legacy", "staging", "tools"] {
                s.namespaces
                    .push(serde_json::from_value(json!({"metadata": {"name": name}})).unwrap());
            }
        });
        let (more, list) = reviews().await;
        assert_eq!(more, few, "{list}");
        for item in list["items"].as_array().unwrap() {
            if ["legacy", "staging", "tools"].contains(&item["name"].as_str().unwrap()) {
                assert_eq!(item["canRead"], json!({"allowed": true}), "{item}");
            }
        }
    }

    #[tokio::test]
    async fn without_the_right_to_create_namespaces_the_list_says_so_and_the_apply_is_refused() {
        let cluster = cluster();
        cluster.update(|s| s.cluster_wide_denied = true);
        let app = app(&cluster);
        let (_, list) = send(&app, "GET", "/api/v1/projects", None).await;
        assert_eq!(
            list["canCreate"],
            json!({"allowed": false, "denied": true}),
            "{list}"
        );
        let (status, refused) =
            plan_and_apply(&app, "my-app", json!([{"op": "createProject"}])).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{refused}");
        assert!(cluster.inspect(|s| s.writes.is_empty()).unwrap());
    }
    fn new_project() -> Value {
        json!([{"op": "createProject", "displayName": "My app"}])
    }

    /// A cluster with a platform namespace, so a new project gets a `NetworkPolicy` too.
    fn cluster_with_platform() -> MemoryCluster {
        let cluster = cluster();
        cluster.update(|s| {
            s.namespace_lifecycle = true;
            s.namespaces.push(namespace(
                "observability",
                &json!({"zeabur.com/platform": "true"}),
            ));
        });
        cluster
    }

    /// The plan of what is left of a new project whose apply stopped after its Namespace, and
    /// the `resume` it was made with.
    async fn left_of_a_new_project(
        cluster: &MemoryCluster,
        app: &Router,
        meanwhile: impl FnOnce(&mut State),
    ) -> (StatusCode, Value, Vec<Value>) {
        let plan = "/api/v1/projects/my-app/plan";
        let changes = new_project();
        let (_, planned) = send(app, "POST", plan, Some(&json!({"changes": changes}))).await;
        cluster.update(|s| {
            s.write_refusals.insert(
                "ServiceAccount/default".to_owned(),
                Status::new(500, "InternalError", "etcd is slow"),
            );
        });
        let body = apply_body(&changes, &planned);
        let (_, problem) = send(app, "POST", "/api/v1/projects/my-app/apply", Some(&body)).await;
        assert_eq!(problem["applied"][0]["kind"], "Namespace", "{problem}");
        assert_eq!(problem["failed"]["step"], 1, "{problem}");
        cluster.update(|s| {
            s.write_refusals.clear();
            meanwhile(s);
        });
        let resume = resume_of(&planned, &problem, &[]);
        let left = json!({"changes": changes, "resume": resume});
        let (status, left) = send(app, "POST", plan, Some(&left)).await;
        (status, left, resume)
    }

    /// Given a new project whose apply stopped after its Namespace, when what is left is planned
    /// and applied, then the project has all its objects.
    #[tokio::test]
    async fn a_new_project_that_stopped_halfway_can_be_finished() {
        let cluster = cluster_with_platform();
        let app = app(&cluster);
        let (status, left, resume) = left_of_a_new_project(&cluster, &app, |_| {}).await;
        assert_eq!(status, StatusCode::OK, "{left}");
        let mut body = apply_body(&new_project(), &left);
        body["resume"] = json!(resume);
        let (status, applied) =
            send(&app, "POST", "/api/v1/projects/my-app/apply", Some(&body)).await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        let written: Vec<String> = cluster
            .inspect(|s| s.writes.iter().map(|w| w.target.kind.clone()).collect())
            .unwrap();
        assert_eq!(written, ["Namespace", "ServiceAccount", "NetworkPolicy"]);
        assert_eq!(summary(&app, "my-app").await["displayName"], "My app");
    }

    /// A namespace someone made again under the name is not the project the person started.
    #[tokio::test]
    async fn what_is_left_of_a_new_project_never_goes_into_another_namespace() {
        let cluster = cluster_with_platform();
        let app = app(&cluster);
        let (status, refused, _) = left_of_a_new_project(&cluster, &app, |s| {
            for namespace in &mut s.namespaces {
                if namespace.metadata.name.as_deref() == Some("my-app") {
                    namespace.metadata.uid = Some("another".to_owned());
                }
            }
        })
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{refused}");
    }

    /// Given the `default` ServiceAccount Kubernetes made, which the person may create but not
    /// patch, when the project is applied, then the refusal names the patch that was sent.
    #[tokio::test]
    async fn a_refused_patch_of_the_default_account_names_the_right_to_patch() {
        let cluster = cluster();
        let app = app(&cluster);
        let changes = new_project();
        let plan = "/api/v1/projects/my-app/plan";
        let (_, planned) = send(&app, "POST", plan, Some(&json!({"changes": changes}))).await;
        cluster.update(|s| {
            s.dynamic.push(
                serde_json::from_value(json!({"apiVersion": "v1", "kind": "ServiceAccount",
                    "metadata": {"name": "default", "namespace": "my-app"}}))
                .unwrap(),
            );
            s.forbidden_writes
                .insert("patch ServiceAccount/default".to_owned());
        });
        let body = apply_body(&changes, &planned);
        let (status, problem) =
            send(&app, "POST", "/api/v1/projects/my-app/apply", Some(&body)).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{problem}");
        assert_eq!(
            problem["denied"],
            json!({"verb": "patch", "group": "", "resource": "serviceaccounts",
                "name": "default", "namespace": "my-app"}),
            "{problem}"
        );
        assert_eq!(problem["failed"]["object"]["verb"], "patch", "{problem}");
    }

    #[tokio::test]
    async fn a_new_project_says_that_its_network_policy_could_not_be_planned() {
        let policy = |body: &Value| body.to_string().contains("networkpolicies");
        let changes = json!([{"op": "createProject", "displayName": "My app"}]);
        for broken in [false, true] {
            let cluster = cluster();
            cluster.update(|s| {
                s.namespaces.push(namespace(
                    "observability",
                    &json!({"zeabur.com/platform": "true"}),
                ));
            });
            let request = json!({"changes": changes});
            let path = "/api/v1/projects/my-app/plan";
            let (_, plan) = send(&app(&cluster), "POST", path, Some(&request)).await;
            assert!(policy(&plan), "{plan}");
            assert_eq!(plan["warnings"], json!([]), "{plan}");

            cluster.update(|s| {
                if broken {
                    s.broken.insert("list namespaces".to_owned());
                } else {
                    // A Developer reads their own namespaces, not the list of all.
                    s.granted_reads = Some(["get namespaces".to_owned()].into());
                }
            });
            let (_, plan) = send(&app(&cluster), "POST", path, Some(&request)).await;
            assert!(!policy(&plan), "{plan}");
            assert!(
                plan["warnings"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|w| w["type"] == "networkPolicyUnknown"),
                "{plan}"
            );
            let (status, applied) = plan_and_apply(&app(&cluster), "my-app", changes.clone()).await;
            assert_eq!(
                status,
                StatusCode::OK,
                "the project is still made: {applied}"
            );
        }
    }
}
