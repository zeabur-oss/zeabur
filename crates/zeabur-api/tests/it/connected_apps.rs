//! Connected apps: `OAuthClient`s of Zeabur Identity, changed by cluster administrators through
//! member plans.

#[cfg(test)]
pub(crate) mod tests {
    use axum::Router;
    use axum::http::StatusCode;
    use serde_json::{Value, json};
    use zeabur_api::Settings;
    use zeabur_api::settings::IdentitySettings;
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{Identity, ServedResource};

    use crate::common::send;
    use crate::support::TestApi;

    const OLD_HASH: &str =
        "sha256:1111111111111111111111111111111111111111111111111111111111111111";
    const CALLBACK: &str = "https://grafana.example.com/login/generic_oauth";

    fn client(name: &str, spec: &Value) -> Value {
        json!({
            "apiVersion": "identity.zeabur.com/v1alpha1", "kind": "OAuthClient",
            "metadata": {"name": name, "namespace": "zeabur-identity", "uid": format!("uid-{name}"),
                         "resourceVersion": "1"},
            "spec": spec,
        })
    }

    pub(crate) fn grafana() -> Value {
        client(
            "grafana-8f3a1c2b",
            &json!({"displayName": "Grafana", "type": "Confidential",
                   "redirectUris": [CALLBACK], "secretHash": OLD_HASH}),
        )
    }

    pub(crate) fn cluster_of(clients: Vec<Value>) -> MemoryCluster {
        let zeabur = client(
            "zeabur-panel",
            &json!({"displayName": "Zeabur", "type": "Confidential", "audiences": ["kubernetes"],
                   "redirectUris": ["https://zeabur.example.com/auth/callback"],
                   "secretHash": OLD_HASH}),
        );
        let kubectl = client(
            "kubectl",
            &json!({"displayName": "kubectl", "type": "Public", "audiences": ["kubernetes"],
                   "grantTypes": ["AuthorizationCode", "DeviceCode"],
                   "redirectUris": ["http://127.0.0.1:8000/"]}),
        );
        MemoryCluster::new(State {
            identity: Identity {
                username: "zeabur:alice".to_owned(),
                ..Identity::default()
            },
            served: vec![ServedResource::readable(
                "identity.zeabur.com",
                "v1alpha1",
                "oauthclients",
                "OAuthClient",
                true,
            )],
            dynamic: [zeabur, kubectl]
                .into_iter()
                .chain(clients)
                .map(|object| serde_json::from_value(object).unwrap())
                .collect(),
            ..State::default()
        })
    }

    pub(crate) fn app(cluster: &MemoryCluster) -> Router {
        TestApi::new(cluster)
            .with_settings(Settings {
                identity: IdentitySettings {
                    issuer: Some("https://id.example.com/".to_owned()),
                    client_id: "zeabur-panel".to_owned(),
                    ..IdentitySettings::default()
                },
                ..Settings::default()
            })
            .router()
    }

    async fn plan(app: &Router, change: &Value) -> (StatusCode, Value) {
        send(app, "POST", "/api/v1/members/plan", Some(change)).await
    }

    async fn apply(app: &Router, change: &Value, writes: &Value) -> (StatusCode, Value) {
        let body = json!({"change": change, "writes": writes});
        send(app, "POST", "/api/v1/members/apply", Some(&body)).await
    }

    /// Plans `change` and applies the plan: the plan and the answer to the apply.
    async fn change(cluster: &MemoryCluster, change: Value) -> (Value, Value) {
        let app = app(cluster);
        let (status, planned) = plan(&app, &change).await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        let (status, applied) = apply(&app, &change, &planned["writes"]).await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        (planned, applied)
    }

    fn spec(cluster: &MemoryCluster, name: &str) -> Option<Value> {
        cluster
            .inspect(|state| {
                state
                    .dynamic
                    .iter()
                    .find(|object| object.metadata.name.as_deref() == Some(name))
                    .map(|object| object.data["spec"].clone())
            })
            .flatten()
    }

    fn hash(secret: &str) -> String {
        zeabur_identity_api::token_hash(secret.as_bytes())
    }

    pub(crate) fn connect(name: &str) -> Value {
        json!({"op": "connectApp", "name": name, "kind": "server", "addresses": [CALLBACK]})
    }

    fn edit(overrides: &Value) -> Value {
        let mut change = json!({"op": "editApp", "clientId": "grafana-8f3a1c2b", "name": "Grafana",
                                "addresses": [CALLBACK], "clusterAccess": false});
        json_patch::merge(&mut change, overrides);
        change
    }

    #[tokio::test]
    async fn a_connected_app_gets_a_client_id_and_a_secret_that_only_the_apply_shows() {
        let cluster = cluster_of(vec![]);
        let (planned, applied) = change(&cluster, connect("Grafana 監控")).await;
        let client_id = applied["app"]["clientId"].as_str().unwrap();
        let secret = applied["app"]["secret"].as_str().unwrap();
        assert!(client_id.starts_with("grafana-"), "{client_id}");
        assert!(!planned.to_string().contains(secret));
        assert_eq!(
            spec(&cluster, client_id).unwrap(),
            json!({"displayName": "Grafana 監控", "type": "Confidential",
                   "redirectUris": [CALLBACK], "secretHash": hash(secret)})
        );

        let (status, listed) = send(&app(&cluster), "GET", "/api/v1/members/apps", None).await;
        assert_eq!(status, StatusCode::OK, "{listed}");
        assert_eq!(listed["issuer"], "https://id.example.com");
        assert!(!listed.to_string().contains(secret));
        assert!(!listed.to_string().contains("sha256:"));
        let shown: Vec<_> = listed["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|app| (&app["name"], &app["clusterAccess"], &app["usedByZeabur"]))
            .collect();
        assert_eq!(
            shown,
            [
                (&json!("Grafana 監控"), &json!(false), &json!(false)),
                (&json!("kubectl"), &json!(true), &json!(true)),
                (&json!("Zeabur"), &json!(true), &json!(true)),
            ]
        );
    }

    #[tokio::test]
    async fn an_app_on_a_device_gets_no_secret_and_cluster_access_is_an_audience() {
        let cluster = cluster_of(vec![]);
        let wanted = json!({"op": "connectApp", "name": "Lens", "kind": "device",
                            "addresses": ["http://127.0.0.1:9000/callback"],
                            "homeUrl": "https://lens.example.com", "clusterAccess": true});
        let (_, applied) = change(&cluster, wanted).await;
        assert_eq!(applied["app"].get("secret"), None);
        assert_eq!(
            spec(&cluster, applied["app"]["clientId"].as_str().unwrap()).unwrap(),
            json!({"displayName": "Lens", "type": "Public", "audiences": ["kubernetes"],
                   "redirectUris": ["http://127.0.0.1:9000/callback"],
                   "homeUrl": "https://lens.example.com/"})
        );
    }

    #[tokio::test]
    async fn an_edit_writes_only_what_changed() {
        let cluster = cluster_of(vec![grafana()]);
        let (planned, _) = change(
            &cluster,
            edit(&json!({"clusterAccess": true, "homeUrl": "https://grafana.example.com/"})),
        )
        .await;
        assert!(!planned.to_string().contains(OLD_HASH), "{planned}");
        assert_eq!(
            spec(&cluster, "grafana-8f3a1c2b").unwrap(),
            json!({"displayName": "Grafana", "type": "Confidential", "redirectUris": [CALLBACK],
                   "audiences": ["kubernetes"], "homeUrl": "https://grafana.example.com/",
                   "secretHash": OLD_HASH})
        );
        change(&cluster, edit(&json!({"name": "Charts"}))).await;
        assert_eq!(
            spec(&cluster, "grafana-8f3a1c2b").unwrap(),
            json!({"displayName": "Charts", "type": "Confidential", "redirectUris": [CALLBACK],
                   "audiences": [], "secretHash": OLD_HASH})
        );
        let (planned, _) = change(&cluster, edit(&json!({"name": "Charts"}))).await;
        assert_eq!(planned["writes"], json!([]));
    }

    #[tokio::test]
    async fn other_audiences_stay_and_keep_the_cluster_access_as_it_is() {
        let mut other = grafana();
        other["spec"]["audiences"] = json!(["vault", "kubernetes"]);
        let cluster = cluster_of(vec![other]);
        let app = app(&cluster);
        let (status, refused) = plan(&app, &edit(&json!({}))).await;
        assert_eq!(status, StatusCode::CONFLICT, "{refused}");
        assert_eq!(refused["summary"]["key"], "apps.otherAudiences");
        change(
            &cluster,
            edit(&json!({"name": "Charts", "clusterAccess": true})),
        )
        .await;
        let spec = spec(&cluster, "grafana-8f3a1c2b").unwrap();
        assert_eq!(spec["displayName"], "Charts");
        assert_eq!(spec["audiences"], json!(["vault", "kubernetes"]));
    }

    #[tokio::test]
    async fn a_replaced_secret_is_the_only_one_that_works() {
        let cluster = cluster_of(vec![grafana()]);
        let wanted = json!({"op": "replaceAppSecret", "clientId": "grafana-8f3a1c2b"});
        let (planned, applied) = change(&cluster, wanted.clone()).await;
        let secret = applied["app"]["secret"].as_str().unwrap();
        assert!(!planned.to_string().contains(secret));
        // The old secret and the new one are hidden, and the review still shows a change.
        let write = &planned["writes"][0];
        assert_ne!(write["beforeYaml"], write["afterYaml"]);
        let stored = spec(&cluster, "grafana-8f3a1c2b").unwrap();
        assert_eq!(stored["secretHash"], hash(secret));

        // The same plan a second time: the app has another secret by now.
        let (status, _) = apply(&app(&cluster), &wanted, &planned["writes"]).await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(spec(&cluster, "grafana-8f3a1c2b").unwrap(), stored);
    }

    #[tokio::test]
    async fn a_disconnected_app_is_gone() {
        let cluster = cluster_of(vec![grafana()]);
        let wanted = json!({"op": "disconnectApp", "clientId": "grafana-8f3a1c2b"});
        let (planned, _) = change(&cluster, wanted).await;
        assert!(!planned.to_string().contains(OLD_HASH), "{planned}");
        assert_eq!(spec(&cluster, "grafana-8f3a1c2b"), None);
    }

    #[tokio::test]
    async fn a_refused_address_names_its_line() {
        let mut wanted = connect("Grafana");
        wanted["addresses"] = json!([CALLBACK, "https://*.example.com/callback"]);
        let (status, refused) = plan(&app(&cluster_of(vec![])), &wanted).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(refused["summary"]["key"], "apps.address.wildcard");
        assert_eq!(refused["fields"][0]["field"], "addresses[1]");
    }

    #[tokio::test]
    async fn only_a_cluster_administrator_reads_or_changes_apps() {
        let cluster = cluster_of(vec![grafana()]);
        let app = app(&cluster);
        let wanted = json!({"op": "disconnectApp", "clientId": "grafana-8f3a1c2b"});
        let (_, planned) = plan(&app, &wanted).await;
        let before = cluster.inspect(|state| state.dynamic.clone());
        // A developer or a viewer: kube-apiserver does not let them do everything.
        cluster.update(|state| {
            state.refused_rights.insert("* *".to_owned());
        });
        let (status, answer) = send(&app, "GET", "/api/v1/members/apps", None).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{answer}");
        assert!(!answer.to_string().contains("Grafana"), "{answer}");
        for change in [
            connect("Argo CD"),
            edit(&json!({"name": "Mine"})),
            wanted.clone(),
        ] {
            let (status, answer) = plan(&app, &change).await;
            assert_eq!(status, StatusCode::FORBIDDEN, "{answer}");
        }
        let (status, answer) = apply(&app, &wanted, &planned["writes"]).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{answer}");
        assert_eq!(cluster.inspect(|state| state.dynamic.clone()), before);
    }

    #[tokio::test]
    async fn the_apps_zeabur_uses_do_not_change_on_the_page_or_as_yaml() {
        let cluster = cluster_of(vec![grafana()]);
        let app = app(&cluster);
        let before = cluster.inspect(|state| state.dynamic.clone());
        let kind = json!({"group": "identity.zeabur.com", "version": "v1alpha1",
                          "resource": "oauthclients", "kind": "OAuthClient"});
        for id in ["zeabur-panel", "kubectl"] {
            let changes = [
                json!({"op": "editApp", "clientId": id, "name": "Mine", "addresses": [CALLBACK],
                       "clusterAccess": true}),
                json!({"op": "replaceAppSecret", "clientId": id}),
                json!({"op": "disconnectApp", "clientId": id}),
            ];
            let target = json!({"apiVersion": "identity.zeabur.com/v1alpha1", "name": id,
                                "kind": "OAuthClient", "plural": "oauthclients"});
            let mut addressed = target.clone();
            addressed["namespace"] = json!("zeabur-identity");
            let delete = json!({"type": "delete", "uid": format!("uid-{id}")});
            for change in changes {
                let (status, refused) = plan(&app, &change).await;
                assert_eq!(status, StatusCode::CONFLICT, "{refused}");
                assert_eq!(refused["summary"]["key"], "apps.usedByZeabur");
                let writes = json!([{"target": addressed, "write": delete}]);
                let (status, refused) = apply(&app, &change, &writes).await;
                assert_eq!(status, StatusCode::CONFLICT, "{refused}");
            }

            let edited = client(id, &json!({"type": "Public", "redirectUris": [CALLBACK]}));
            let changes = json!([{"op": "edit", "resource": kind, "name": id,
                                  "yaml": edited.to_string()}]);
            let deleted = json!([{"op": "delete", "resource": kind, "name": id}]);
            for changes in [changes, deleted] {
                let request = json!({"changes": changes});
                let page = "/api/v1/projects/zeabur-identity/plan";
                let (status, refused) = send(&app, "POST", page, Some(&request)).await;
                assert_eq!(status, StatusCode::CONFLICT, "{refused}");
                assert_eq!(refused["summary"]["key"], "apps.usedByZeabur");
                let request = json!({"changes": changes, "writes": [
                    {"target": target, "write": delete, "change": 0}]});
                let page = "/api/v1/projects/zeabur-identity/apply";
                let (status, refused) = send(&app, "POST", page, Some(&request)).await;
                assert_eq!(status, StatusCode::CONFLICT, "{refused}");
                assert_eq!(refused["summary"]["key"], "apps.usedByZeabur");
            }
        }
        assert_eq!(cluster.inspect(|state| state.dynamic.clone()), before);
    }

    #[tokio::test]
    async fn an_apply_makes_only_the_write_of_its_change() {
        let cluster = cluster_of(vec![grafana()]);
        let app = app(&cluster);
        let wanted = connect("Grafana");
        let (_, planned) = plan(&app, &wanted).await;
        let write = &planned["writes"][0];
        let with = |path: &str, value: Value| {
            let mut changed = write.clone();
            *changed.pointer_mut(path).unwrap() = value;
            json!([changed])
        };
        let mut renamed = write.clone();
        renamed["target"]["name"] = json!("kubernetes");
        renamed["write"]["body"]["metadata"]["name"] = json!("kubernetes");
        for writes in [
            with("/write/body/spec/displayName", json!("Zeabur")),
            with("/write/body/spec/secretHash", json!(OLD_HASH)),
            json!([renamed]),
            json!([write, write]),
            json!([]),
        ] {
            let (status, refused) = apply(&app, &wanted, &writes).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{refused}");
        }
        let change = edit(&json!({"name": "Charts"}));
        let (_, planned) = plan(&app, &change).await;
        let mut writes = planned["writes"].clone();
        writes[0]["write"]["operations"]
            .as_array_mut()
            .unwrap()
            .push(json!({"op": "add", "path": "/spec/secretHash", "value": OLD_HASH}));
        let (status, refused) = apply(&app, &change, &writes).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{refused}");
    }
}
