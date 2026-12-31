//! API tokens: ServiceAccounts in their own namespace with a member's bindings, managed by admins
//! through member plans.

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use axum::http::StatusCode;
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;
    use serde_json::{Value, json};
    use zeabur_api::Settings;
    use zeabur_api::settings::IdentitySettings;
    use zeabur_core::problem::Denied;
    use zeabur_kube::k8s_openapi::api::rbac::v1::PolicyRule;
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::recording::Recording;
    use zeabur_kube::{Cluster as _, DynamicObject, Identity, ServedResource, WriteBody};

    use crate::common::send;
    use crate::support::TestApi;

    const TOKENS: &str = "zeabur-api-tokens";
    /// 2026-11-06T00:00:00Z.
    const NOW: i64 = 1_793_923_200;
    const CHART_ROLES: [&str; 3] = [
        "zeabur-member",
        "zeabur-project-viewer",
        "zeabur-project-developer",
    ];

    fn object(value: Value) -> DynamicObject {
        serde_json::from_value(value).unwrap()
    }

    fn signed_in(username: &str) -> MemoryCluster {
        let mut served = Vec::new();
        for (plural, kind) in [
            ("users", "User"),
            ("credentials", "Credential"),
            ("invitations", "Invitation"),
            ("grants", "Grant"),
        ] {
            served.push(ServedResource::readable(
                "identity.zeabur.com",
                "v1alpha1",
                plural,
                kind,
                true,
            ));
        }
        let rbac = |plural: &str, kind: &str, namespaced: bool| {
            ServedResource::readable("rbac.authorization.k8s.io", "v1", plural, kind, namespaced)
        };
        served.push(ServedResource::readable(
            "",
            "v1",
            "serviceaccounts",
            "ServiceAccount",
            true,
        ));
        served.push(ServedResource::readable(
            "",
            "v1",
            "configmaps",
            "ConfigMap",
            true,
        ));
        served.push(rbac("rolebindings", "RoleBinding", true));
        served.push(rbac("clusterrolebindings", "ClusterRoleBinding", false));
        MemoryCluster::new(State {
            identity: Identity {
                username: username.to_owned(),
                groups: vec![],
                ..Identity::default()
            },
            served,
            dynamic: vec![
                object(json!({
                    "apiVersion": "v1", "kind": "ConfigMap",
                    "metadata": {"name": "kube-root-ca.crt", "namespace": TOKENS, "uid": "uid-ca",
                                 "resourceVersion": "1"},
                    "data": {"ca.crt": "-----BEGIN CERTIFICATE-----\nMIIB\n-----END CERTIFICATE-----\n"},
                })),
                // Labelled with another value than its name: not a token.
                object(json!({
                    "apiVersion": "v1", "kind": "ServiceAccount",
                    "metadata": {"name": "default", "namespace": TOKENS, "uid": "uid-default",
                                 "resourceVersion": "1",
                                 "labels": {"zeabur.com/api-token": "true"}},
                })),
            ],
            now: NOW,
            ..State::default()
        })
    }

    fn settings() -> Settings {
        Settings {
            identity: IdentitySettings {
                issuer: Some("https://id.example.com/".to_owned()),
                project_roles: true,
                ..IdentitySettings::default()
            },
            ..Settings::default()
        }
    }

    /// Plans `change` and applies the plan: the answer of the step that stopped, and the plan.
    async fn change(cluster: &MemoryCluster, change: Value) -> (StatusCode, Value, Value) {
        change_in(cluster, settings(), change).await
    }

    async fn change_in(
        cluster: &MemoryCluster,
        settings: Settings,
        change: Value,
    ) -> (StatusCode, Value, Value) {
        let app = TestApi::new(cluster).with_settings(settings).router();
        let (status, plan) = send(&app, "POST", "/api/v1/members/plan", Some(&change)).await;
        if status != StatusCode::OK {
            return (status, plan, Value::Null);
        }
        let (status, applied) = send(
            &app,
            "POST",
            "/api/v1/members/apply",
            Some(&json!({"change": change, "writes": plan["writes"]})),
        )
        .await;
        (status, applied, plan)
    }

    async fn tokens(cluster: &MemoryCluster) -> Value {
        let app = TestApi::new(cluster).with_settings(settings()).router();
        let (status, body) = send(&app, "GET", "/api/v1/members", None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body["apiTokens"]["items"].clone()
    }

    fn item<'a>(list: &'a Value, name: &str) -> Option<&'a Value> {
        list.as_array()?.iter().find(|t| t["name"] == name)
    }

    /// The writes made, as `verb Kind/namespace/name`.
    fn writes(cluster: &MemoryCluster) -> Vec<String> {
        let mut out = Vec::new();
        for write in cluster.inspect(|s| s.writes.clone()).unwrap() {
            let verb = match write.body {
                WriteBody::Create(_) | WriteBody::CreateAs { .. } => "create",
                WriteBody::Delete(_) => "delete",
                WriteBody::JsonPatch(_)
                | WriteBody::MergePatch(_)
                | WriteBody::Apply(_)
                | WriteBody::ApplyAs { .. }
                | WriteBody::EphemeralContainers(_) => "patch",
            };
            out.push(format!(
                "{verb} {}/{}/{}",
                write.target.resource.kind, write.target.namespace, write.target.name
            ));
        }
        out
    }

    /// The token's objects left in the cluster, as `Kind/namespace/name roleRef`.
    fn held(cluster: &MemoryCluster, name: &str) -> Vec<String> {
        let mut out = Vec::new();
        for o in cluster.inspect(|s| s.dynamic.clone()).unwrap() {
            let labelled = o
                .metadata
                .labels
                .as_ref()
                .and_then(|l| l.get("zeabur.com/api-token"))
                .is_some_and(|v| v == name);
            if !labelled {
                continue;
            }
            let mut kind = String::new();
            if let Some(types) = &o.types {
                kind.clone_from(&types.kind);
            }
            let role = o.data["roleRef"]["name"].as_str().unwrap_or_default();
            out.push(format!(
                "{kind}/{}/{} {role}",
                o.metadata.namespace.clone().unwrap_or_default(),
                o.metadata.name.clone().unwrap_or_default()
            ));
        }
        out.sort();
        out
    }

    fn create(name: &str, projects: &Value, seconds: i64) -> Value {
        json!({"op": "createToken", "name": name, "projects": projects,
               "expirationSeconds": seconds})
    }

    #[tokio::test]
    async fn a_token_is_issued_when_the_request_ends_after_making_its_account() {
        let cluster = signed_in("zeabur:ada");
        let gate = Arc::new(tokio::sync::Semaphore::new(0));
        let recording =
            Recording::new(cluster.clone()).holding_writes_of("zeabur-api-token-ci:viewer", &gate);
        let app = TestApi::new(&recording).with_settings(settings()).router();
        let projects = json!([{"project": "shop", "role": "viewer"}]);
        let change = create("ci", &projects, 86_400);
        let (status, plan) = send(&app, "POST", "/api/v1/members/plan", Some(&change)).await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        let body = json!({"change": change, "writes": plan["writes"]});
        let request =
            tokio::spawn(
                async move { send(&app, "POST", "/api/v1/members/apply", Some(&body)).await },
            );
        let patience = std::time::Duration::from_secs(10);
        tokio::time::timeout(patience, async {
            while held(&cluster, "ci").is_empty() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("the account is made");
        request.abort();
        assert!(request.await.unwrap_err().is_cancelled());
        gate.add_permits(1);
        tokio::time::timeout(patience, async {
            while !writes(&cluster)
                .iter()
                .any(|w| w == "patch ServiceAccount/zeabur-api-tokens/ci")
            {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("the issued token's expiry is recorded");
        assert_eq!(
            item(&tokens(&cluster).await, "ci").unwrap()["expiresAt"],
            "2026-11-07T00:00:00Z"
        );
    }

    #[tokio::test]
    async fn an_admin_makes_a_token_with_roles_in_projects_and_sees_it_once() {
        let cluster = signed_in("zeabur:ada");
        let projects = json!([{"project": "shop", "role": "developer"},
                              {"project": "blog", "role": "viewer"}]);
        let (status, applied, plan) = change(&cluster, create("ci", &projects, 86_400)).await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        assert!(!plan.to_string().contains("memory-token"), "{plan}");
        let planned: Vec<&str> = plan["writes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|w| w["target"]["kind"].as_str().unwrap())
            .collect();
        assert_eq!(planned.first(), Some(&"ServiceAccount"));
        assert_eq!(
            plan["writes"].as_array().unwrap().last().unwrap()["target"]["kind"],
            "TokenRequest"
        );

        assert_eq!(
            held(&cluster, "ci"),
            [
                "RoleBinding/blog/zeabur-api-token-ci:viewer zeabur-project-viewer",
                "RoleBinding/shop/zeabur-api-token-ci:developer zeabur-project-developer",
                "ServiceAccount/zeabur-api-tokens/ci ",
            ]
        );
        let binding = cluster
            .inspect(|s| s.dynamic.clone())
            .unwrap()
            .into_iter()
            .find(|o| o.metadata.namespace.as_deref() == Some("shop"))
            .unwrap();
        assert_eq!(
            binding.data["subjects"],
            json!([{"kind": "ServiceAccount", "name": "ci", "namespace": TOKENS}])
        );

        let issued = &applied["issued"];
        assert!(
            issued["token"]
                .as_str()
                .unwrap()
                .starts_with("memory-token")
        );
        assert_eq!(issued["namespace"], TOKENS);
        assert_eq!(issued["expiresAt"], "2026-11-07T00:00:00Z");
        assert!(issued["ca"].as_str().unwrap().contains("BEGIN CERTIFICATE"));
        assert_eq!(issued["recorded"], true);
        let config: Value = serde_saphyr::from_str(issued["kubeconfig"].as_str().unwrap()).unwrap();
        assert_eq!(config["apiVersion"], "v1");
        assert_eq!(config["kind"], "Config");
        assert_eq!(config["clusters"][0]["cluster"]["server"], "");
        let ca = config["clusters"][0]["cluster"]["certificate-authority-data"]
            .as_str()
            .unwrap();
        assert_eq!(
            STANDARD.decode(ca).unwrap(),
            issued["ca"].as_str().unwrap().as_bytes()
        );
        assert_eq!(config["users"][0]["user"]["token"], issued["token"]);
        assert_eq!(config["current-context"], "ci");
        assert!(
            config["contexts"][0]["context"].get("namespace").is_none(),
            "{config}"
        );

        let listed = tokens(&cluster).await;
        let token = item(&listed, "ci").unwrap();
        assert_eq!(
            token["projects"],
            json!([{"project": "blog", "role": "viewer"},
                   {"project": "shop", "role": "developer"}])
        );
        assert_eq!(token["createdBy"], "ada");
        assert_eq!(token["expiresAt"], "2026-11-07T00:00:00Z");
        assert!(token.get("token").is_none(), "{token}");
        assert!(item(&listed, "default").is_none(), "{listed}");
    }

    #[tokio::test]
    async fn changing_a_tokens_access_replaces_its_project_bindings() {
        let cluster = signed_in("zeabur:ada");
        let (status, ..) = change(
            &cluster,
            create("ci", &json!([{"project": "shop", "role": "viewer"}]), 3600),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        let (status, applied, _) = change(
            &cluster,
            json!({"op": "tokenAccess", "name": "ci",
                   "projects": [{"project": "blog", "role": "developer"}]}),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        assert_eq!(
            held(&cluster, "ci"),
            [
                "RoleBinding/blog/zeabur-api-token-ci:developer zeabur-project-developer",
                "ServiceAccount/zeabur-api-tokens/ci ",
            ]
        );
    }

    #[tokio::test]
    async fn a_token_cannot_be_made_without_the_member_roles() {
        let cluster = signed_in("zeabur:ada");
        let mut settings = settings();
        settings.identity.project_roles = false;
        let app = TestApi::new(&cluster).with_settings(settings).router();
        let (status, body) = send(
            &app,
            "POST",
            "/api/v1/members/plan",
            Some(&create("ci", &json!([]), 3600)),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert_eq!(body["summary"]["key"], "apiTokens.noProjectRoles", "{body}");
        assert_eq!(writes(&cluster), Vec::<String>::new());
    }

    #[tokio::test]
    async fn tokens_are_listed_without_zeabur_identity() {
        let cluster = signed_in("zeabur:ada");
        let (status, ..) = change(
            &cluster,
            create("ci", &json!([{"project": "shop", "role": "viewer"}]), 3600),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        cluster.update(|s| s.served.retain(|r| r.group != "identity.zeabur.com"));
        let app = TestApi::new(&cluster).with_settings(settings()).router();
        let (status, body) = send(&app, "GET", "/api/v1/members", None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["installed"], false);
        assert_eq!(body["canManageTokens"], json!({"allowed": true}));
        assert_eq!(
            item(&body["apiTokens"]["items"], "ci").unwrap()["projects"],
            json!([{"project": "shop", "role": "viewer"}])
        );
    }

    #[tokio::test]
    async fn deleting_a_token_deletes_its_bindings_then_its_service_account() {
        let cluster = signed_in("zeabur:ada");
        let (status, ..) = change(
            &cluster,
            create("ci", &json!([{"project": "shop", "role": "viewer"}]), 3600),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let (status, applied, _) =
            change(&cluster, json!({"op": "deleteToken", "name": "ci"})).await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        let made = writes(&cluster);
        assert_eq!(
            made[made.len() - 2..],
            [
                "delete RoleBinding/shop/zeabur-api-token-ci:viewer",
                "delete ServiceAccount/zeabur-api-tokens/ci",
            ]
        );
        assert_eq!(held(&cluster, "ci"), Vec::<String>::new());
        assert!(item(&tokens(&cluster).await, "ci").is_none());
    }

    #[tokio::test]
    async fn a_role_a_token_gets_after_the_review_stays_and_keeps_the_token_listed() {
        let access =
            |projects: &Value| json!({"op": "tokenAccess", "name": "ci", "projects": projects});
        let given = json!([{"project": "shop", "role": "developer"}]);
        for (reviewed, expected) in [
            (access(&json!([])), StatusCode::OK),
            (
                json!({"op": "deleteToken", "name": "ci"}),
                StatusCode::CONFLICT,
            ),
        ] {
            let cluster = signed_in("zeabur:ada");
            let viewer = json!([{"project": "shop", "role": "viewer"}]);
            let (status, ..) = change(&cluster, create("ci", &viewer, 3600)).await;
            assert_eq!(status, StatusCode::OK);
            let app = TestApi::new(&cluster).with_settings(settings()).router();
            let (_, plan) = send(&app, "POST", "/api/v1/members/plan", Some(&reviewed)).await;
            let (status, body, _) = change(&cluster, access(&given)).await;
            assert_eq!(status, StatusCode::OK, "{body}");
            let before = writes(&cluster).len();
            let apply = json!({"change": reviewed, "writes": plan["writes"]});
            let (status, body) = send(&app, "POST", "/api/v1/members/apply", Some(&apply)).await;
            assert_eq!(status, expected, "{body}");
            assert_eq!(writes(&cluster).split_off(before), Vec::<String>::new());
            let listed = tokens(&cluster).await;
            assert_eq!(item(&listed, "ci").unwrap()["projects"], given);
        }
    }

    #[tokio::test]
    async fn a_token_is_issued_only_for_a_reviewed_request_and_only_for_an_api_token() {
        let cluster = signed_in("zeabur:ada");
        let (status, ..) = change(&cluster, create("ci", &json!([]), 3600)).await;
        assert_eq!(status, StatusCode::OK);
        let issued = cluster.inspect(|s| s.issued_tokens.len()).unwrap();
        let app = TestApi::new(&cluster).with_settings(settings()).router();
        let (status, body) = send(
            &app,
            "POST",
            "/api/v1/members/apply",
            Some(&json!({
                "change": {"op": "renewToken", "name": "ci", "expirationSeconds": 3600},
                "writes": []
            })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body.get("issued"), None, "{body}");

        let renew = json!({"op": "renewToken", "name": "default", "expirationSeconds": 3600});

        let request = json!({
            "target": {"apiVersion": "authentication.k8s.io/v1", "kind": "TokenRequest",
                       "plural": "serviceaccounts/token", "namespace": TOKENS, "name": "default"},
            "write": {"type": "create", "body": {
                "apiVersion": "authentication.k8s.io/v1", "kind": "TokenRequest",
                "metadata": {"name": "default", "namespace": TOKENS},
                "spec": {"expirationSeconds": 3600}}}
        });
        let (status, body) = send(
            &app,
            "POST",
            "/api/v1/members/apply",
            Some(&json!({"change": renew, "writes": [request]})),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert_eq!(cluster.inspect(|s| s.issued_tokens.len()).unwrap(), issued);
    }

    #[tokio::test]
    async fn a_service_account_that_is_no_api_token_is_neither_deleted_nor_bound() {
        let cluster = signed_in("zeabur:ada");
        let app = TestApi::new(&cluster).with_settings(settings()).router();
        let delete = json!({
            "target": {"apiVersion": "v1", "kind": "ServiceAccount",
                       "plural": "serviceaccounts", "namespace": TOKENS, "name": "default"},
            "write": {"type": "delete", "uid": "uid-default"}
        });
        let (status, body) = send(
            &app,
            "POST",
            "/api/v1/members/apply",
            Some(&json!({"change": {"op": "deleteToken", "name": "default"}, "writes": [delete]})),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        let access = json!({"op": "tokenAccess", "name": "default", "projects": []});
        let (status, plan) = send(&app, "POST", "/api/v1/members/plan", Some(&access)).await;
        assert_ne!(status, StatusCode::OK, "{plan}");
        let binding = json!({
            "target": {"apiVersion": "rbac.authorization.k8s.io/v1", "kind": "RoleBinding",
                       "plural": "rolebindings", "namespace": "shop",
                       "name": "zeabur-api-token-default:viewer"},
            "write": {"type": "create", "body": {
                "apiVersion": "rbac.authorization.k8s.io/v1", "kind": "RoleBinding",
                "metadata": {"name": "zeabur-api-token-default:viewer", "namespace": "shop"},
                "roleRef": {"apiGroup": "rbac.authorization.k8s.io", "kind": "ClusterRole",
                            "name": "zeabur-project-viewer"},
                "subjects": [{"kind": "ServiceAccount", "name": "default", "namespace": TOKENS}]}}
        });
        let (status, body) = send(
            &app,
            "POST",
            "/api/v1/members/apply",
            Some(&json!({"change": access, "writes": [binding]})),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert_eq!(cluster.inspect(|s| s.writes.len()).unwrap(), 0);
    }

    #[tokio::test]
    async fn a_token_binding_that_names_another_subject_or_role_is_refused() {
        let cluster = signed_in("zeabur:ada");
        let (status, ..) = change(&cluster, create("ci", &json!([]), 3600)).await;
        assert_eq!(status, StatusCode::OK);
        let written = cluster.inspect(|s| s.writes.len()).unwrap();
        let app = TestApi::new(&cluster).with_settings(settings()).router();
        let binding = |subject: &str, role: &str| {
            json!({
                "target": {"apiVersion": "rbac.authorization.k8s.io/v1", "kind": "RoleBinding",
                           "plural": "rolebindings", "namespace": "shop",
                           "name": "zeabur-api-token-ci:developer"},
                "write": {"type": "create", "body": {
                    "apiVersion": "rbac.authorization.k8s.io/v1", "kind": "RoleBinding",
                    "metadata": {"name": "zeabur-api-token-ci:developer", "namespace": "shop"},
                    "roleRef": {"apiGroup": "rbac.authorization.k8s.io", "kind": "ClusterRole",
                                "name": role},
                    "subjects": [{"kind": "ServiceAccount", "name": subject,
                                  "namespace": TOKENS}]}}
            })
        };
        let access = json!({"op": "tokenAccess", "name": "ci", "projects": []});
        for write in [
            binding("default", "zeabur-project-developer"),
            binding("ci", "cluster-admin"),
        ] {
            let (status, body) = send(
                &app,
                "POST",
                "/api/v1/members/apply",
                Some(&json!({"change": access, "writes": [write]})),
            )
            .await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
        }
        assert_eq!(cluster.inspect(|s| s.writes.len()).unwrap(), written);
    }

    #[tokio::test]
    async fn renewing_issues_another_token_for_the_same_account_and_records_its_expiry() {
        let cluster = signed_in("zeabur:ada");
        let (status, ..) = change(&cluster, create("ci", &json!([]), 3600)).await;
        assert_eq!(status, StatusCode::OK);
        cluster.update(|s| s.now = NOW + 1800);
        let (status, applied, plan) = change(
            &cluster,
            json!({"op": "renewToken", "name": "ci", "expirationSeconds": 7200}),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        assert_eq!(
            plan["writes"].as_array().unwrap().last().unwrap()["target"]["kind"],
            "TokenRequest"
        );
        assert_eq!(applied["issued"]["expiresAt"], "2026-11-06T02:30:00Z");
        let asked = cluster.inspect(|s| s.issued_tokens.clone()).unwrap();
        assert_eq!(asked.last().unwrap(), &(format!("{TOKENS}/ci"), 7200));
        assert_eq!(
            item(&tokens(&cluster).await, "ci").unwrap()["expiresAt"],
            "2026-11-06T02:30:00Z"
        );
    }

    /// Given a token renewed for a shorter time than the earlier one has left, then the list shows
    /// when the earlier one expires, since that is when the last one stops working.
    #[tokio::test]
    async fn a_shorter_renewal_keeps_the_later_expiry_in_the_list() {
        let cluster = signed_in("zeabur:ada");
        let (status, ..) = change(&cluster, create("ci", &json!([]), 7200)).await;
        assert_eq!(status, StatusCode::OK);
        let listed = item(&tokens(&cluster).await, "ci").unwrap()["expiresAt"].clone();
        let renew = json!({"op": "renewToken", "name": "ci", "expirationSeconds": 3600});
        let (status, applied, _) = change(&cluster, renew).await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        assert_ne!(applied["issued"]["expiresAt"], listed);
        assert_eq!(
            item(&tokens(&cluster).await, "ci").unwrap()["expiresAt"],
            listed
        );
    }

    #[tokio::test]
    async fn the_kubeconfig_of_a_token_has_the_api_server_the_admin_set() {
        let cluster = signed_in("zeabur:ada");
        let server = |applied: &Value| {
            let config: Value =
                serde_saphyr::from_str(applied["issued"]["kubeconfig"].as_str().unwrap()).unwrap();
            config["clusters"][0]["cluster"]["server"].clone()
        };
        let (status, applied, _) = change(&cluster, create("ci", &json!([]), 3600)).await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        assert_eq!(server(&applied), "");
        cluster.update(|s| {
            s.dynamic.push(object(json!({
                "apiVersion": "v1", "kind": "ConfigMap",
                "metadata": {"name": "zeabur-settings", "namespace": "zeabur", "uid": "uid-s",
                             "resourceVersion": "1"},
                "data": {"public-addresses": r#"{"apiServer":"https://k8s.example.com:6443"}"#},
            })));
        });
        let in_cluster = Settings {
            namespace: Some("zeabur".to_owned()),
            ..settings()
        };
        let (status, applied, _) = change_in(
            &cluster,
            in_cluster,
            json!({"op": "renewToken", "name": "ci", "expirationSeconds": 3600}),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        assert_eq!(server(&applied), "https://k8s.example.com:6443");
    }

    #[tokio::test]
    async fn the_kubeconfig_of_a_token_with_one_project_starts_in_it() {
        let cluster = signed_in("zeabur:ada");
        let projects = json!([{"project": "shop", "role": "viewer"}]);
        let namespace = |applied: &Value| {
            let config: Value =
                serde_saphyr::from_str(applied["issued"]["kubeconfig"].as_str().unwrap()).unwrap();
            assert_eq!(config["current-context"], "null", "{config}");
            config["contexts"][0]["context"]["namespace"].clone()
        };
        let (status, applied, _) = change(&cluster, create("null", &projects, 3600)).await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        assert_eq!(namespace(&applied), "shop");
        let (status, applied, _) = change(
            &cluster,
            json!({"op": "renewToken", "name": "null", "expirationSeconds": 3600}),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        assert_eq!(namespace(&applied), "shop");
    }

    #[tokio::test]
    async fn a_person_without_rights_in_the_token_namespace_is_refused_before_any_write() {
        let cluster = signed_in("zeabur:bob");
        cluster.update(|s| {
            s.forbidden_namespaces.insert(TOKENS.to_owned());
        });
        for op in [
            create("ci", &json!([]), 3600),
            json!({"op": "renewToken", "name": "ci", "expirationSeconds": 3600}),
            json!({"op": "deleteToken", "name": "ci"}),
        ] {
            let (status, body, _) = change(&cluster, op).await;
            assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
        }
        assert_eq!(writes(&cluster), Vec::<String>::new());
        let app = TestApi::new(&cluster).with_settings(settings()).router();
        let (status, body) = send(&app, "GET", "/api/v1/members", None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(
            body["canManageTokens"],
            json!({"allowed": false, "denied": true}),
            "{body}"
        );
    }

    #[tokio::test]
    async fn bad_names_lifetimes_and_projects_are_refused_before_any_write() {
        let cluster = signed_in("zeabur:ada");
        let (status, ..) = change(&cluster, create("ci", &json!([]), 3600)).await;
        assert_eq!(status, StatusCode::OK);
        let before = writes(&cluster);
        let refused = [
            (create("ci", &json!([]), 3600), StatusCode::CONFLICT),
            (create("CI", &json!([]), 3600), StatusCode::BAD_REQUEST),
            (create("ci2", &json!([]), 60), StatusCode::BAD_REQUEST),
            (
                create(
                    "ci2",
                    &json!([{"project": TOKENS, "role": "developer"}]),
                    3600,
                ),
                StatusCode::BAD_REQUEST,
            ),
            (
                json!({"op": "deleteToken", "name": "default"}),
                StatusCode::NOT_FOUND,
            ),
        ];
        for (op, expected) in refused {
            let (status, body, _) = change(&cluster, op).await;
            assert_eq!(status, expected, "{body}");
        }
        assert_eq!(writes(&cluster), before);
    }

    #[tokio::test]
    async fn a_plan_made_before_someone_else_took_the_name_is_not_applied() {
        let cluster = signed_in("zeabur:ada");
        let app = TestApi::new(&cluster).with_settings(settings()).router();
        let (status, plan) = send(
            &app,
            "POST",
            "/api/v1/members/plan",
            Some(&create("ci", &json!([]), 3600)),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        let (status, ..) = change(&cluster, create("ci", &json!([]), 3600)).await;
        assert_eq!(status, StatusCode::OK);
        let (status, body) = send(
            &app,
            "POST",
            "/api/v1/members/apply",
            Some(&json!({"change": create("ci", &json!([]), 3600), "writes": plan["writes"]})),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn of_concurrent_applies_of_one_create_plan_one_issues_a_token() {
        let cluster = signed_in("zeabur:ada");
        let app = TestApi::new(&cluster).with_settings(settings()).router();
        let (status, plan) = send(
            &app,
            "POST",
            "/api/v1/members/plan",
            Some(&create(
                "ci",
                &json!([{"project": "shop", "role": "developer"}]),
                3600,
            )),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        let change = create(
            "ci",
            &json!([{"project": "shop", "role": "developer"}]),
            3600,
        );
        let body = json!({"change": change, "writes": plan["writes"]});
        let applied = crate::common::apply_together(&app, "/api/v1/members/apply", &body, 64).await;
        let won = crate::common::winner(applied);
        assert!(won["issued"]["token"].is_string(), "{won}");
        let asked = cluster.inspect(|s| s.issued_tokens.clone()).unwrap();
        assert_eq!(asked, [(format!("{TOKENS}/ci"), 3600)]);
    }

    #[tokio::test]
    async fn a_renew_plan_applied_again_issues_no_second_token() {
        let cluster = signed_in("zeabur:ada");
        let (status, ..) = change(&cluster, create("ci", &json!([]), 3600)).await;
        assert_eq!(status, StatusCode::OK);
        let app = TestApi::new(&cluster).with_settings(settings()).router();
        let (status, plan) = send(
            &app,
            "POST",
            "/api/v1/members/plan",
            Some(&json!({"op": "renewToken", "name": "ci", "expirationSeconds": 7200})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        let change = json!({"op": "renewToken", "name": "ci", "expirationSeconds": 7200});
        let body = json!({"change": change, "writes": plan["writes"]});
        let (status, first) = send(&app, "POST", "/api/v1/members/apply", Some(&body)).await;
        assert_eq!(status, StatusCode::OK, "{first}");
        let before = cluster.inspect(|s| s.issued_tokens.clone()).unwrap();
        let (status, again) = send(&app, "POST", "/api/v1/members/apply", Some(&body)).await;
        assert_eq!(status, StatusCode::CONFLICT, "{again}");
        assert!(again.get("issued").is_none(), "{again}");
        assert_eq!(
            cluster.inspect(|s| s.issued_tokens.clone()).unwrap(),
            before
        );
    }

    #[tokio::test]
    async fn an_issued_token_is_kept_in_no_object_and_in_no_later_answer() {
        let cluster = signed_in("zeabur:ada");
        let projects = json!([{"project": "shop", "role": "developer"}]);
        let (status, applied, _) = change(&cluster, create("ci", &projects, 3600)).await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        let token = applied["issued"]["token"].as_str().unwrap().to_owned();
        let stored = cluster.inspect(|s| s.dynamic.clone()).unwrap();
        for object in &stored {
            let text = serde_json::to_string(object).unwrap();
            assert!(!text.contains(&token), "{text}");
        }
        let app = TestApi::new(&cluster).with_settings(settings()).router();
        let (status, members) = send(&app, "GET", "/api/v1/members", None).await;
        assert_eq!(status, StatusCode::OK, "{members}");
        assert!(!members.to_string().contains(&token), "{members}");
        let (status, plan) = send(
            &app,
            "POST",
            "/api/v1/members/plan",
            Some(&json!({"op": "deleteToken", "name": "ci"})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        assert!(!plan.to_string().contains(&token), "{plan}");
    }

    fn role(name: &str, rules: &Value) -> DynamicObject {
        object(json!({
            "apiVersion": "rbac.authorization.k8s.io/v1", "kind": "ClusterRole",
            "metadata": {"name": name, "namespace": ""}, "rules": rules,
        }))
    }

    fn binding(namespace: &str, name: &str, role: &str, subject: &Value) -> DynamicObject {
        let kind = if namespace.is_empty() {
            "ClusterRoleBinding"
        } else {
            "RoleBinding"
        };
        object(json!({
            "apiVersion": "rbac.authorization.k8s.io/v1", "kind": kind,
            "metadata": {"name": name, "namespace": namespace, "resourceVersion": "1"},
            "roleRef": {"apiGroup": "rbac.authorization.k8s.io", "kind": "ClusterRole", "name": role},
            "subjects": [subject],
        }))
    }

    /// A cluster with the token `ci`, Viewer in `blog`, and the roles the bindings name.
    async fn with_a_viewer_token(extra: Vec<DynamicObject>) -> MemoryCluster {
        let cluster = signed_in("zeabur:ada");
        cluster.update(|s| {
            s.dynamic.extend([
                role(
                    "zeabur-project-viewer",
                    &json!([
                        {"apiGroups": [""], "resources": ["pods"], "verbs": ["get", "list"]}]),
                ),
                role(
                    "reads-secrets",
                    &json!([
                        {"apiGroups": [""], "resources": ["secrets"], "verbs": ["get"]}]),
                ),
                role(
                    "cluster-admin",
                    &json!([
                        {"apiGroups": ["*"], "resources": ["*"], "verbs": ["*"]}]),
                ),
                role("version", &json!([])),
            ]);
        });
        let projects = json!([{"project": "blog", "role": "viewer"}]);
        let (status, applied, _) = change(&cluster, create("ci", &projects, 86_400)).await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        cluster.update(|s| s.dynamic.extend(extra));
        cluster
    }

    async fn rights(cluster: &MemoryCluster, name: &str) -> (StatusCode, Value) {
        let app = TestApi::new(cluster).with_settings(settings()).router();
        send(
            &app,
            "GET",
            &format!("/api/v1/members/tokens/{name}/rights"),
            None,
        )
        .await
    }

    fn ci() -> Value {
        json!({"kind": "ServiceAccount", "name": "ci", "namespace": TOKENS})
    }

    #[tokio::test]
    async fn a_token_given_more_by_hand_says_what_and_with_which_binding() {
        let cluster = with_a_viewer_token(vec![
            binding("shop", "by-hand", "reads-secrets", &ci()),
            // Another namespace's account of the same name.
            binding(
                "payments",
                "other",
                "reads-secrets",
                &json!(
                {"kind": "ServiceAccount", "name": "ci", "namespace": "payments"}),
            ),
            // Every account has it, and it allows none of what is asked.
            binding(
                "",
                "discovery",
                "version",
                &json!(
                {"kind": "Group", "name": "system:authenticated"}),
            ),
        ])
        .await;
        let (status, body) = rights(&cluster, "ci").await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(
            body,
            json!({"notChecked": 0, "places": [
                {"namespace": "shop", "more": ["readSecrets"], "missing": [], "groups": [], "outside": [
                    {"apiVersion": "rbac.authorization.k8s.io/v1", "kind": "RoleBinding",
                     "namespace": "shop", "name": "by-hand"}]},
            ]})
        );
    }

    #[tokio::test]
    async fn a_binding_beside_the_token_names_it_without_a_namespace() {
        let cluster = with_a_viewer_token(vec![binding(
            TOKENS,
            "by-hand",
            "reads-secrets",
            &json!({"kind": "ServiceAccount", "name": "ci"}),
        )])
        .await;
        let (_, body) = rights(&cluster, "ci").await;
        assert_eq!(body["places"][0]["namespace"], TOKENS, "{body}");
        assert_eq!(body["places"][0]["more"], json!(["readSecrets"]));
        assert_eq!(body["places"][0]["outside"][0]["name"], "by-hand");
    }

    #[tokio::test]
    async fn a_token_bound_to_the_whole_cluster_by_hand_says_so_once() {
        let cluster =
            with_a_viewer_token(vec![binding("", "too-much", "cluster-admin", &ci())]).await;
        let (_, body) = rights(&cluster, "ci").await;
        let places = body["places"].as_array().unwrap();
        assert_eq!(places.len(), 1, "{body}");
        assert!(places[0].get("namespace").is_none());
        assert_eq!(places[0]["outside"][0]["name"], "too-much");
        let can = places[0]["more"].as_array().unwrap();
        assert!(can.contains(&json!("giveRights")), "{body}");
    }

    #[tokio::test]
    async fn a_group_every_service_account_is_in_counts_for_a_token() {
        let cluster = with_a_viewer_token(vec![binding(
            "shop",
            "everyone",
            "reads-secrets",
            &json!({"kind": "Group", "name": "system:serviceaccounts"}),
        )])
        .await;
        let (_, body) = rights(&cluster, "ci").await;
        assert_eq!(body["places"][0]["namespace"], "shop", "{body}");
        assert_eq!(body["places"][0]["more"], json!(["readSecrets"]));
        assert_eq!(body["places"][0]["outside"], json!([]));
        assert_eq!(body["places"][0]["groups"][0]["name"], "everyone", "{body}");
    }

    /// The chart's `ClusterRole` for a project role, with the rules Kubernetes gathers for it.
    fn chart_role(name: &str) -> DynamicObject {
        use std::collections::BTreeMap;
        let rules: BTreeMap<String, Vec<Value>> = serde_saphyr::from_str(include_str!(
            "../../../../deploy/chart/zeabur/files/member-roles.yaml"
        ))
        .unwrap();
        let sets: BTreeMap<String, Vec<String>> = serde_saphyr::from_str(include_str!(
            "../../../../deploy/chart/zeabur/files/member-role-sets.yaml"
        ))
        .unwrap();
        let own = vec![name.to_owned()];
        let gathered: Vec<&Value> = sets
            .get(name)
            .unwrap_or(&own)
            .iter()
            .flat_map(|set| &rules[set])
            .collect();
        role(name, &json!(gathered))
    }

    /// The chart's binding of `zeabur-member` to every API token.
    fn chart_binding() -> DynamicObject {
        let group = json!({"apiGroup": "rbac.authorization.k8s.io", "kind": "Group",
                           "name": "system:serviceaccounts:zeabur-api-tokens"});
        binding("", "zeabur-api-tokens", "zeabur-member", &group)
    }

    /// What the token `ci` may do of everything the chart's roles allow: across the cluster, in two
    /// projects and beside the tokens.
    async fn allowed(cluster: &MemoryCluster) -> Vec<Denied> {
        let who = Identity {
            username: format!("system:serviceaccount:{TOKENS}:ci"),
            groups: vec![
                "system:serviceaccounts".to_owned(),
                format!("system:serviceaccounts:{TOKENS}"),
                "system:authenticated".to_owned(),
            ],
            ..Identity::default()
        };
        let rules: Vec<PolicyRule> = CHART_ROLES
            .iter()
            .flat_map(|name| {
                let rules = chart_role(name).data["rules"].clone();
                serde_json::from_value::<Vec<PolicyRule>>(rules).unwrap()
            })
            .collect();
        let mut allowed = Vec::new();
        for rule in &rules {
            for group in rule.api_groups.iter().flatten() {
                for resource in rule.resources.iter().flatten() {
                    for verb in &rule.verbs {
                        for namespace in [None, Some("blog"), Some("shop"), Some(TOKENS)] {
                            let request = Denied::new(verb, group, resource, namespace, None);
                            if cluster.review_access_of(&who, &request).await.unwrap() {
                                allowed.push(request);
                            }
                        }
                    }
                }
            }
        }
        allowed
    }

    #[tokio::test]
    async fn the_charts_binding_gives_a_token_what_one_of_its_own_gave() {
        for projects in [
            json!([]),
            json!([{"project": "blog", "role": "viewer"}]),
            json!([{"project": "blog", "role": "viewer"}, {"project": "shop", "role": "developer"}]),
        ] {
            let cluster = signed_in("zeabur:ada");
            cluster.update(|s| {
                s.dynamic.extend(CHART_ROLES.map(chart_role));
                s.dynamic.push(chart_binding());
            });
            let (status, applied, _) = change(&cluster, create("ci", &projects, 86_400)).await;
            assert_eq!(status, StatusCode::OK, "{applied}");
            let with_the_charts = allowed(&cluster).await;
            let nodes = Denied::new("list", "", "nodes", None, None);
            assert!(with_the_charts.contains(&nodes), "{with_the_charts:?}");
            cluster.update(|s| {
                s.dynamic
                    .retain(|o| o.metadata.name.as_deref() != Some("zeabur-api-tokens"));
                s.dynamic
                    .push(binding("", "zeabur-api-token-ci", "zeabur-member", &ci()));
            });
            assert_eq!(with_the_charts, allowed(&cluster).await, "{projects}");
        }
    }

    #[tokio::test]
    async fn a_token_with_the_charts_roles_differs_in_nothing() {
        let cluster = signed_in("zeabur:ada");
        cluster.update(|s| {
            s.dynamic.extend([
                chart_role("zeabur-project-viewer"),
                chart_role("zeabur-project-developer"),
                chart_role("zeabur-member"),
                chart_binding(),
                // What an earlier version made for each token.
                binding("", "zeabur-api-token-ci", "zeabur-member", &ci()),
            ]);
        });
        let projects = json!([{"project": "blog", "role": "viewer"},
                              {"project": "shop", "role": "developer"}]);
        let (status, applied, _) = change(&cluster, create("ci", &projects, 86_400)).await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        let (status, body) = rights(&cluster, "ci").await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body, json!({"places": [], "notChecked": 0}));
    }

    #[tokio::test]
    async fn a_right_to_list_secrets_is_a_right_to_read_them() {
        let cluster = with_a_viewer_token(vec![]).await;
        cluster.update(|s| {
            s.dynamic.push(role(
                "lists-secrets",
                &json!([{"apiGroups": [""], "resources": ["secrets"], "verbs": ["list"]}]),
            ));
            s.dynamic
                .push(binding("shop", "by-hand", "lists-secrets", &ci()));
        });
        let (_, body) = rights(&cluster, "ci").await;
        assert_eq!(body["places"][0]["more"], json!(["readSecrets"]), "{body}");
    }

    #[tokio::test]
    async fn a_binding_that_no_longer_names_the_token_gives_it_no_role() {
        let cluster = with_a_viewer_token(vec![]).await;
        cluster.update(|s| {
            let binding = s
                .dynamic
                .iter_mut()
                .find(|o| o.metadata.namespace.as_deref() == Some("blog"))
                .unwrap();
            binding.data["subjects"][0]["name"] = json!("another");
        });
        let all = tokens(&cluster).await;
        let listed = item(&all, "ci").unwrap();
        assert_eq!(listed["projects"], json!([]), "{listed}");
        let (_, body) = rights(&cluster, "ci").await;
        assert_eq!(body, json!({"places": [], "notChecked": 0}));
    }

    #[tokio::test]
    async fn a_role_that_gives_less_than_zeaburs_says_what_is_missing() {
        let cluster = with_a_viewer_token(vec![]).await;
        cluster.update(|s| {
            let role = s
                .dynamic
                .iter_mut()
                .find(|o| o.metadata.name.as_deref() == Some("zeabur-project-viewer"))
                .unwrap();
            role.data["rules"] = json!([]);
        });
        let (_, body) = rights(&cluster, "ci").await;
        assert_eq!(body["places"][0]["namespace"], "blog", "{body}");
        assert_eq!(body["places"][0]["missing"], json!(["see"]));
    }

    #[tokio::test]
    async fn a_role_changed_by_hand_in_zeaburs_own_binding_is_not_zeaburs() {
        let cluster = with_a_viewer_token(vec![]).await;
        cluster.update(|s| {
            let binding = s
                .dynamic
                .iter_mut()
                .find(|o| o.metadata.namespace.as_deref() == Some("blog"))
                .unwrap();
            binding.data["roleRef"]["name"] = json!("reads-secrets");
        });
        let (_, body) = rights(&cluster, "ci").await;
        assert_eq!(
            body["places"][0]["outside"][0]["name"],
            "zeabur-api-token-ci:viewer"
        );
    }

    #[tokio::test]
    async fn only_who_may_review_access_learns_a_tokens_rights_and_only_of_a_token() {
        let cluster = with_a_viewer_token(vec![]).await;
        let (status, _) = rights(&cluster, "default").await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        cluster.update(|s| {
            s.refused_rights
                .insert("create subjectaccessreviews".to_owned());
        });
        let (status, body) = rights(&cluster, "ci").await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
        assert!(body.to_string().contains("subjectaccessreviews"), "{body}");
    }
}
