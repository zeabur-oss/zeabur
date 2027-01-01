//! Members, kept in Zeabur Identity's custom resources.

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::Arc;

    use axum::Router;
    use axum::http::StatusCode;
    use serde_json::{Value, json};
    use zeabur_api::Settings;
    use zeabur_api::members::access::{
        Holder, ProjectRole, baseline_binding, registry_binding, role_binding,
    };
    use zeabur_api::settings::{BuildSettings, IdentitySettings};
    use zeabur_core::problem::{AppliedObject, Status};
    use zeabur_kube::k8s_openapi::jiff::{SignedDuration, Timestamp};
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::recording::Recording;
    use zeabur_kube::{DynamicObject, Identity, ServedResource, WriteBody};
    use zeabur_plan::FILLED_AT_APPLY;
    use zeabur_telemetry::Feature;

    use crate::common::send;
    use crate::support::{TestApi, recorder, taken};

    const NS: &str = "zeabur-identity";

    fn rbac(object: impl serde::Serialize) -> DynamicObject {
        let mut value = serde_json::to_value(object).unwrap();
        // The memory cluster keeps a cluster-scoped object in namespace "".
        if value["metadata"].get("namespace").is_none() {
            value["metadata"]["namespace"] = "".into();
        }
        serde_json::from_value(value).unwrap()
    }

    fn object(kind: &str, name: &str, spec: Value, labels: Value) -> DynamicObject {
        let mut value = json!({
            "apiVersion": "identity.zeabur.com/v1alpha1",
            "kind": kind,
            "metadata": {"name": name, "namespace": NS, "uid": format!("uid-{name}"),
                         "resourceVersion": "1", "creationTimestamp": "2026-10-01T00:00:00Z"},
        });
        value["metadata"]["labels"] = labels;
        value["spec"] = spec;
        serde_json::from_value(value).unwrap()
    }

    fn user(name: &str, admin: bool) -> DynamicObject {
        let account_type = if admin { "Admin" } else { "Regular" };
        object(
            "User",
            name,
            json!({"username": name, "groups": [], "accountType": account_type}),
            json!({}),
        )
    }

    /// A passkey as Zeabur Identity writes it: the `passkey` field names the kind.
    fn passkey(name: &str, owner: &str) -> DynamicObject {
        object(
            "Credential",
            name,
            json!({"user": owner,
                   "passkey": {"credentialId": name, "record": "{}", "backupEligible": false}}),
            json!({"identity.zeabur.com/user": owner}),
        )
    }

    /// Makes `object` owned by the `User` named `name` with the UID `uid`.
    fn own(object: &mut DynamicObject, name: &str, uid: &str) {
        let user = json!({"apiVersion": "identity.zeabur.com/v1alpha1", "kind": "User",
                          "name": name, "uid": uid});
        object.metadata.owner_references = Some(vec![serde_json::from_value(user).unwrap()]);
    }

    fn password(name: &str, owner: &str) -> DynamicObject {
        object(
            "Credential",
            name,
            json!({"user": owner, "password": {"hash": "$pbkdf2-sha256$i=600000$c2FsdA$aGFzaA"}}),
            json!({"identity.zeabur.com/user": owner}),
        )
    }

    pub(crate) fn signed_in(username: &str) -> MemoryCluster {
        let served = [
            "users:User",
            "credentials:Credential",
            "invitations:Invitation",
            "grants:Grant",
        ]
        .into_iter()
        .map(|r| {
            let (plural, kind) = r.split_once(':').unwrap();
            ServedResource::readable("identity.zeabur.com", "v1alpha1", plural, kind, true)
        })
        .chain([
            ServedResource::readable(
                "rbac.authorization.k8s.io",
                "v1",
                "rolebindings",
                "RoleBinding",
                true,
            ),
            ServedResource::readable(
                "rbac.authorization.k8s.io",
                "v1",
                "clusterrolebindings",
                "ClusterRoleBinding",
                false,
            ),
        ])
        .collect();
        MemoryCluster::new(State {
            identity: Identity {
                username: username.to_owned(),
                groups: vec![],
                ..Identity::default()
            },
            served,
            dynamic: vec![
                user("ada", true),
                user("bob", false),
                passkey("ada-1", "ada"),
                password("ada-password", "ada"),
                passkey("bob-1", "bob"),
                passkey("bob-2", "bob"),
                object(
                    "Invitation",
                    "inv-bob",
                    json!({"user": "bob", "tokenHash": format!("sha256:{}", "0".repeat(64)), "expiresAt": 4_000_000_000_i64}),
                    json!({"identity.zeabur.com/user": "bob"}),
                ),
                object(
                    "Grant",
                    "grant-bob",
                    json!({"user": "bob", "client": "zeabur", "audience": "zeabur",
                           "credential": "bob-1", "credentialVersion": "uid-bob-1/1",
                           "authTime": 1_790_000_000, "expiresAt": 4_000_000_000_i64,
                           "initialIdleExpiresAt": 1_791_000_000,
                           "initialHash": format!("sha256:{}", "0".repeat(64))}),
                    json!({"identity.zeabur.com/user": "bob"}),
                ),
                rbac(role_binding(
                    "shop",
                    &Holder::member("bob"),
                    ProjectRole::Viewer,
                )),
                rbac(role_binding(
                    "blog",
                    &Holder::member("bob"),
                    ProjectRole::Developer,
                )),
                rbac(baseline_binding(&Holder::member("bob"))),
            ],
            ..State::default()
        })
    }

    pub(crate) fn settings() -> Settings {
        Settings {
            identity: IdentitySettings {
                issuer: Some("https://id.example.com/".to_owned()),
                project_roles: true,
                ..IdentitySettings::default()
            },
            ..Settings::default()
        }
    }

    async fn call(
        cluster: &MemoryCluster,
        method: &str,
        uri: &str,
        body: Option<&Value>,
    ) -> (StatusCode, Value) {
        send(
            &TestApi::new(cluster)
                .with_settings(settings())
                .with_clock(crate::support::now)
                .router(),
            method,
            uri,
            body,
        )
        .await
    }

    /// Plans `change` and applies the plan on one server: the answer of the step that stopped,
    /// and the plan.
    async fn change_with(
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

    async fn change(cluster: &MemoryCluster, change: Value) -> (StatusCode, Value, Value) {
        change_with(cluster, settings(), change).await
    }

    /// A plan's writes, as `verb Kind/name`; an invitation made, by the prefix of its random
    /// name.
    fn planned(plan: &Value) -> Vec<String> {
        plan["writes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|w| {
                let verb = w["write"]["type"].as_str().unwrap();
                let kind = w["target"]["kind"].as_str().unwrap();
                let name = w["target"]["name"].as_str().unwrap();
                let name = if verb == "create" && kind == "Invitation" {
                    "inv-"
                } else {
                    name
                };
                format!("{verb} {kind}/{name}")
            })
            .collect()
    }

    /// The writes made, as `verb Kind/name`.
    fn writes(cluster: &MemoryCluster) -> Vec<String> {
        cluster
            .inspect(|s| s.writes.clone())
            .unwrap()
            .iter()
            .map(|w| {
                let verb = match w.body {
                    WriteBody::Create(_) | WriteBody::CreateAs { .. } => "create",
                    WriteBody::Delete(_) => "delete",
                    WriteBody::JsonPatch(_)
                    | WriteBody::MergePatch(_)
                    | WriteBody::Apply(_)
                    | WriteBody::ApplyAs { .. }
                    | WriteBody::EphemeralContainers(_) => "patch",
                };
                format!("{verb} {}/{}", w.target.resource.kind, w.target.name)
            })
            .collect()
    }

    #[tokio::test]
    async fn members_list_everyone_with_their_passkeys_and_pending_links() {
        let cluster = signed_in("zeabur:ada");
        let (status, body) = call(&cluster, "GET", "/api/v1/members", None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["installed"], true);
        let names: Vec<_> = body["items"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["username"].clone())
            .collect();
        assert_eq!(names, [json!("ada"), json!("bob")]);
        assert_eq!(body["items"]["items"][0]["role"], "admin");
        assert_eq!(body["items"]["items"][0]["you"], true);
        assert_eq!(
            body["items"]["items"][0]["passkeys"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        assert_eq!(body["items"]["items"][0]["linked"], json!([]));
        assert_eq!(
            body["items"]["items"][1]["passkeys"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        assert_eq!(body["items"]["items"][1]["sessions"], 1);
        assert_eq!(body["invitations"]["items"][0]["name"], "inv-bob");
        assert_eq!(body["setupLinks"]["issuer"], "https://id.example.com");
    }

    #[tokio::test]
    async fn without_zeabur_identity_the_list_says_it_is_not_installed() {
        let cluster = MemoryCluster::new(State::default());
        let (status, body) = call(&cluster, "GET", "/api/v1/members", None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["installed"], false);
    }

    #[tokio::test]
    async fn a_person_who_may_not_read_the_members_is_told_the_rule_and_still_gets_the_tokens() {
        for resource in ["users", "credentials"] {
            let cluster = signed_in("zeabur:bob");
            cluster.update(|s| {
                s.forbidden_in_namespaces
                    .insert(format!("{resource}.identity.zeabur.com"));
            });
            let (status, body) = call(&cluster, "GET", "/api/v1/members", None).await;
            assert_eq!(status, StatusCode::OK, "{body}");
            assert_eq!(body["installed"], true, "{body}");
            for list in ["items", "invitations"] {
                let error = &body[list]["error"];
                assert_eq!(error["code"], 403, "{body}");
                assert_eq!(error["denied"]["resource"], resource, "{body}");
                assert_eq!(error["denied"]["group"], "identity.zeabur.com", "{body}");
            }
            assert_eq!(body["apiTokens"]["items"], json!([]), "{body}");
        }
    }

    #[tokio::test]
    async fn a_reset_removes_links_then_passkeys_then_sessions_before_the_new_link() {
        let cluster = signed_in("zeabur:ada");
        let (status, body) = call(
            &cluster,
            "POST",
            "/api/v1/members/bob/setup-links",
            Some(&json!({"reset": true})),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        assert_eq!(body["reset"], true);
        let made = writes(&cluster);
        assert_eq!(
            made[..4],
            [
                "delete Invitation/inv-bob",
                "delete Credential/bob-1",
                "delete Credential/bob-2",
                "delete Grant/grant-bob"
            ]
        );
        assert!(made[4].starts_with("create Invitation/inv-"));
    }

    /// Given a link that is opened while a reset runs, then the passkey and the session it added go
    /// too.
    #[tokio::test]
    async fn a_reset_removes_what_a_link_added_until_it_was_deleted() {
        let cluster = signed_in("zeabur:ada");
        let gate = Arc::new(tokio::sync::Semaphore::new(0));
        let held = Recording::new(cluster.clone()).holding_writes_of("inv-bob", &gate);
        let app = TestApi::new(&held).with_settings(settings()).router();
        let reset = tokio::spawn(async move {
            let uri = "/api/v1/members/bob/setup-links";
            send(&app, "POST", uri, Some(&json!({"reset": true}))).await
        });
        let waiting = async {
            while !held.calls().iter().any(|call| call.contains("inv-bob")) {
                tokio::task::yield_now().await;
            }
        };
        tokio::time::timeout(std::time::Duration::from_secs(10), waiting)
            .await
            .unwrap();
        cluster.update(|s| s.dynamic.push(passkey("bob-3", "bob")));
        gate.add_permits(1);
        let (status, body) = reset.await.unwrap();
        assert_eq!(status, StatusCode::CREATED, "{body}");
        assert!(writes(&cluster).contains(&"delete Credential/bob-3".to_owned()));
    }

    #[tokio::test]
    async fn a_reset_makes_the_new_link_even_when_the_request_ends() {
        let cluster = signed_in("zeabur:ada");
        let gate = Arc::new(tokio::sync::Semaphore::new(0));
        let held = Recording::new(cluster.clone()).holding_writes_of("bob-1", &gate);
        let app = TestApi::new(&held).with_settings(settings()).router();
        let request = tokio::spawn(async move {
            let uri = "/api/v1/members/bob/setup-links";
            send(&app, "POST", uri, Some(&json!({"reset": true}))).await
        });
        let patience = std::time::Duration::from_secs(10);
        tokio::time::timeout(patience, async {
            while writes(&cluster).is_empty() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("the reset starts");
        request.abort();
        assert!(request.await.unwrap_err().is_cancelled());
        gate.add_permits(1);
        tokio::time::timeout(patience, async {
            while !writes(&cluster)
                .iter()
                .any(|w| w.starts_with("create Invitation/"))
            {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("bob gets a new link");
    }

    #[tokio::test]
    async fn a_link_without_reset_keeps_the_passkeys_and_nobody_resets_themselves() {
        let cluster = signed_in("zeabur:ada");
        let (status, _) = call(
            &cluster,
            "POST",
            "/api/v1/members/bob/setup-links",
            Some(&json!({})),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        assert!(
            !writes(&cluster)
                .iter()
                .any(|w| w.starts_with("delete Credential"))
        );
        let (status, body) = call(
            &cluster,
            "POST",
            "/api/v1/members/ada/setup-links",
            Some(&json!({"reset": true})),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert_eq!(body["summary"]["key"], "members.resetSelf");
        assert_eq!(body["fixKey"]["key"], "members.resetSelf.fix");
    }

    /// Given a cluster that will not say who the person is, when they reset an account or remove a
    /// passkey, then nothing is written: it could be their own. The list still opens.
    #[tokio::test]
    async fn nothing_that_could_be_your_own_goes_while_the_cluster_will_not_say_who_you_are() {
        let cluster = signed_in("zeabur:ada");
        cluster.update(|s| {
            s.broken.insert("create selfsubjectreviews".to_owned());
        });
        let reset = json!({"reset": true});
        for (method, path, body) in [
            ("POST", "/api/v1/members/ada/setup-links", Some(&reset)),
            ("DELETE", "/api/v1/members/ada/credentials/ada-1", None),
        ] {
            let (status, answer) = call(&cluster, method, path, body).await;
            assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{answer}");
        }
        assert_eq!(writes(&cluster).len(), 0);
        let (status, answer) = call(&cluster, "GET", "/api/v1/members", None).await;
        assert_eq!(status, StatusCode::OK, "{answer}");
    }

    /// The lifetime of a new link for bob.
    async fn lifetime(cluster: &MemoryCluster, reset: bool) -> SignedDuration {
        let uri = "/api/v1/members/bob/setup-links";
        let (status, body) = call(cluster, "POST", uri, Some(&json!({"reset": reset}))).await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        let expires: Timestamp = body["expiresAt"].as_str().unwrap().parse().unwrap();
        expires.duration_since(crate::support::now())
    }

    /// Bob's `Credential`s, changed by `change`; one it answers `false` for is removed.
    fn change_credentials(cluster: &MemoryCluster, change: fn(&mut DynamicObject) -> bool) {
        cluster.update(|s| {
            s.dynamic
                .retain_mut(|o| o.data["spec"]["user"] != "bob" || !is_credential(o) || change(o));
        });
    }

    fn is_credential(object: &DynamicObject) -> bool {
        object
            .types
            .as_ref()
            .is_some_and(|t| t.kind == "Credential")
    }

    #[tokio::test]
    async fn a_link_lasts_a_day_for_someone_who_can_sign_in_and_seven_days_for_anyone_else() {
        for reset in [false, true] {
            assert_eq!(
                lifetime(&signed_in("zeabur:ada"), reset).await,
                SignedDuration::from_hours(24)
            );

            let never_joined = signed_in("zeabur:ada");
            change_credentials(&never_joined, |_| false);
            assert_eq!(
                lifetime(&never_joined, reset).await,
                SignedDuration::from_hours(7 * 24)
            );
        }
    }

    #[tokio::test]
    async fn a_credential_that_is_not_understood_does_not_lengthen_a_link() {
        let cluster = signed_in("zeabur:ada");
        change_credentials(&cluster, |credential| {
            credential.data["spec"] = json!({"user": "bob", "future": {}});
            true
        });
        assert_eq!(
            lifetime(&cluster, false).await,
            SignedDuration::from_hours(24)
        );
    }

    /// The names of `username`'s invitations that exist.
    fn invitations_of(cluster: &MemoryCluster, username: &str) -> Vec<String> {
        cluster
            .inspect(|s| s.dynamic.clone())
            .unwrap()
            .into_iter()
            .filter(|o| o.types.as_ref().is_some_and(|t| t.kind == "Invitation"))
            .filter(|o| o.data["spec"]["user"] == username)
            .filter_map(|o| o.metadata.name)
            .collect()
    }

    /// Resets `bob`'s sign-in with something of the members unread, and expects a refusal that
    /// wrote nothing.
    async fn removes_nothing_of_bob(cluster: &MemoryCluster) {
        let link = "/api/v1/members/bob/setup-links";
        let reset = json!({"reset": true});
        let (status, problem) = call(cluster, "POST", link, Some(&reset)).await;
        assert!(!status.is_success(), "{problem}");
        assert_eq!(problem["summary"]["key"], "members.notAllRead", "{problem}");
        assert_eq!(writes(cluster), Vec::<String>::new());
    }

    #[tokio::test]
    async fn nothing_is_removed_when_a_kind_of_sign_in_could_not_be_read() {
        for kind in ["grants", "invitations"] {
            let cluster = signed_in("zeabur:ada");
            cluster.update(|s| {
                s.forbidden_in_namespaces
                    .insert(format!("{kind}.identity.zeabur.com"));
            });
            removes_nothing_of_bob(&cluster).await;
        }
    }

    #[tokio::test]
    async fn nothing_is_removed_when_a_session_or_a_credential_is_not_understood() {
        for kind in ["Grant", "Credential", "Invitation"] {
            let cluster = signed_in("zeabur:ada");
            cluster.update(|s| {
                for object in &mut s.dynamic {
                    if object.types.as_ref().is_some_and(|t| t.kind == kind) {
                        object.data["spec"] = json!({"user": "bob", "future": {}});
                    }
                }
            });
            removes_nothing_of_bob(&cluster).await;
        }
    }

    #[tokio::test]
    async fn a_new_link_ends_the_earlier_ones_and_leaves_one() {
        let cluster = signed_in("zeabur:ada");
        let path = "/api/v1/members/bob/setup-links";
        let (status, first) = call(&cluster, "POST", path, Some(&json!({}))).await;
        assert_eq!(status, StatusCode::CREATED, "{first}");
        let (status, second) = call(&cluster, "POST", path, Some(&json!({}))).await;
        assert_eq!(status, StatusCode::CREATED, "{second}");
        assert_ne!(first["url"], second["url"]);
        assert_ne!(first["name"], second["name"]);
        let name = second["name"].as_str().unwrap();
        assert_eq!(invitations_of(&cluster, "bob"), [name]);
        let made = writes(&cluster);
        assert_eq!(made.len(), 4, "{made:?}");
        assert_eq!(made[1], "delete Invitation/inv-bob");
        assert_eq!(
            made[3],
            format!("delete Invitation/{}", first["name"].as_str().unwrap())
        );
    }

    #[tokio::test]
    async fn your_last_passkey_is_refused_and_another_is_removed() {
        let cluster = signed_in("zeabur:ada");
        let (status, body) = call(
            &cluster,
            "DELETE",
            "/api/v1/members/ada/credentials/ada-1",
            None,
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert_eq!(body["summary"]["key"], "account.lastPasskey");
        assert_eq!(body["fixKey"]["key"], "account.lastPasskey.fix");
        assert_eq!(writes(&cluster).len(), 0);
        let (status, body) = call(
            &cluster,
            "DELETE",
            "/api/v1/members/bob/credentials/bob-1",
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
        assert_eq!(writes(&cluster), ["delete Credential/bob-1"]);
        let (status, _) = call(
            &cluster,
            "DELETE",
            "/api/v1/members/bob/credentials/ada-1",
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn revoking_a_link_deletes_it_and_one_already_gone_is_fine() {
        let cluster = signed_in("zeabur:ada");
        let (status, _) = call(
            &cluster,
            "DELETE",
            "/api/v1/members/invitations/inv-bob",
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        let (status, _) = call(
            &cluster,
            "DELETE",
            "/api/v1/members/invitations/inv-bob",
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        assert_eq!(writes(&cluster), ["delete Invitation/inv-bob"]);
    }

    /// The bindings Zeabur holds for `username`, as `namespace/role`.
    fn bindings(cluster: &MemoryCluster, username: &str) -> Vec<String> {
        let mut found: Vec<String> = cluster
            .inspect(|s| s.dynamic.clone())
            .unwrap()
            .iter()
            .filter(|o| {
                o.metadata
                    .labels
                    .as_ref()
                    .and_then(|l| l.get("zeabur.com/member"))
                    .is_some_and(|u| u == username)
            })
            .map(|o| {
                format!(
                    "{}/{}",
                    o.metadata.namespace.as_deref().unwrap_or_default(),
                    o.data["roleRef"]["name"].as_str().unwrap()
                )
            })
            .collect();
        found.sort();
        found
    }

    #[tokio::test]
    async fn members_show_their_projects_or_name_the_bindings_that_could_not_be_read() {
        let cluster = signed_in("zeabur:ada");
        let (_, body) = call(&cluster, "GET", "/api/v1/members", None).await;
        assert_eq!(body["projectRoles"], true);
        assert_eq!(body["assignableRoles"], json!(["developer", "viewer"]));
        assert_eq!(body["defaultRole"], "developer");
        assert_eq!(body["items"]["items"][0].get("projects"), None);
        assert_eq!(
            body["items"]["items"][1]["projects"],
            json!([{"project": "blog", "role": "developer"}, {"project": "shop", "role": "viewer"}])
        );
        cluster.update(|s| {
            s.forbidden_resources
                .insert("rolebindings.rbac.authorization.k8s.io".to_owned());
        });
        let (status, body) = call(&cluster, "GET", "/api/v1/members", None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["items"]["items"][1].get("projects"), None);
        assert_eq!(body["errors"][0]["details"]["kind"], "rolebindings");
    }

    fn dynamic(cluster: &MemoryCluster, namespace: &str, name: &str) -> DynamicObject {
        cluster
            .inspect(|s| s.dynamic.clone())
            .unwrap()
            .into_iter()
            .find(|o| {
                o.metadata.namespace.as_deref() == Some(namespace)
                    && o.metadata.name.as_deref() == Some(name)
            })
            .unwrap()
    }

    #[tokio::test]
    async fn an_invitation_is_reported_once_its_link_is_made_and_other_changes_are_not() {
        let cluster = signed_in("zeabur:ada");
        let (used, seen) = recorder();
        let app = TestApi::new(&cluster)
            .with_settings(settings())
            .with_used(used)
            .router();
        let apply = |change: Value| {
            let app = app.clone();
            async move {
                let (_, plan) = send(&app, "POST", "/api/v1/members/plan", Some(&change)).await;
                send(
                    &app,
                    "POST",
                    "/api/v1/members/apply",
                    Some(&json!({"change": change, "writes": plan["writes"]})),
                )
                .await
            }
        };
        let (status, ..) = apply(json!({"op": "access", "username": "bob", "admin": true})).await;
        assert_eq!(status, StatusCode::OK);
        let (status, ..) = send(
            &app,
            "POST",
            "/api/v1/members/apply",
            Some(
                &json!({"change": {"op": "remove", "username": "bob"}, "writes": [{
                    "target": {"apiVersion": "v1", "kind": "Secret", "plural": "secrets",
                               "namespace": NS, "name": "bob"},
                    "write": {"type": "delete"}
                }]}),
            ),
        )
        .await;
        assert_ne!(status, StatusCode::OK);
        assert_eq!(taken(&seen), []);
        let (status, ..) = apply(json!({"op": "invite", "username": "cy"})).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(taken(&seen), [Feature::MemberInvited]);
    }

    #[tokio::test]
    async fn an_invitation_is_planned_without_writing_and_its_link_is_made_only_at_apply() {
        let cluster = signed_in("zeabur:ada");
        let (status, plan) = call(
            &cluster,
            "POST",
            "/api/v1/members/plan",
            Some(&json!({"op": "invite", "username": "cy", "displayName": "Cy", "admin": true})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        assert_eq!(plan.get("token"), None);
        assert_eq!(plan["newMember"], true);
        assert_eq!(
            plan["writes"][2]["write"]["body"]["metadata"]["ownerReferences"][0]["uid"],
            FILLED_AT_APPLY,
            "a new member's uid is known only at apply"
        );
        assert_eq!(
            planned(&plan),
            [
                "create User/cy",
                "create ClusterRoleBinding/zeabur-member-cy",
                "create Invitation/inv-"
            ]
        );
        assert!(
            plan["writes"][0]["afterYaml"]
                .as_str()
                .unwrap()
                .contains("accountType: Admin")
        );
        assert_eq!(writes(&cluster).len(), 0);

        let (status, applied, plan_of_apply) = change(
            &cluster,
            json!({"op": "invite", "username": "cy", "displayName": "Cy", "admin": true}),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        let link = &plan_of_apply["link"];
        assert_eq!(link["createdMember"], true);
        let url = link["url"].as_str().unwrap();
        let token = url
            .strip_prefix("https://id.example.com/setup#token=")
            .unwrap();
        let name = link["name"].as_str().unwrap();
        assert!(token.starts_with(&format!("{name}.")));
        assert_eq!(
            writes(&cluster),
            [
                "create User/cy".to_owned(),
                "create ClusterRoleBinding/zeabur-member-cy".to_owned(),
                format!("create Invitation/{name}")
            ]
        );
        let invitation = dynamic(&cluster, NS, name);
        let stored = serde_json::to_string(&invitation).unwrap();
        assert!(!stored.contains(token.split_once('.').unwrap().1));
        assert_eq!(invitation.data["spec"]["user"], "cy");
        assert_eq!(
            zeabur_graph::OwnerGraph::references(&invitation.metadata)[0].uid,
            dynamic(&cluster, NS, "cy").metadata.uid.unwrap(),
            "the new member's uid is filled in at apply"
        );
        assert_eq!(
            invitation.data["spec"]["tokenHash"],
            zeabur_identity_api::token_hash(token.as_bytes()),
            "the hash in the reviewed write is the one written"
        );
        assert_eq!(
            dynamic(&cluster, NS, "cy").data["spec"]["accountType"],
            "Admin"
        );
    }

    #[tokio::test]
    async fn inviting_an_existing_member_replaces_their_link_and_a_bad_name_is_refused() {
        let cluster = signed_in("zeabur:ada");
        let (status, applied, plan) =
            change(&cluster, json!({"op": "invite", "username": "bob"})).await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        assert_eq!(plan["newMember"], false);
        assert_eq!(
            planned(&plan),
            [
                "patch User/bob",
                "create Invitation/inv-",
                "delete Invitation/inv-bob"
            ]
        );
        let made = writes(&cluster);
        assert!(made[1].starts_with("create Invitation/inv-"), "{made:?}");
        assert_eq!(plan["link"]["createdMember"], false);
        assert_eq!(writes(&cluster).len(), 3);
        let (status, ..) = change(&cluster, json!({"op": "invite", "username": "Bob Smith"})).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn a_username_that_another_member_has_is_refused_whatever_their_object_is_called() {
        let cluster = signed_in("zeabur:ada");
        cluster.update(|s| {
            s.dynamic.push(object(
                "User",
                "cy-old",
                json!({"username": "cy", "groups": [], "accountType": "Regular"}),
                json!({}),
            ));
        });
        let (status, body, _) = change(&cluster, json!({"op": "invite", "username": "cy"})).await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert_eq!(body["summary"]["key"], "members.usernameTaken");
        assert_eq!(body["summary"]["params"]["object"], "cy-old", "{body}");
        assert_eq!(writes(&cluster).len(), 0);
    }

    #[tokio::test]
    async fn removing_a_member_removes_their_bindings_then_them_but_never_yourself() {
        let cluster = signed_in("zeabur:ada");
        let (status, applied, plan) =
            change(&cluster, json!({"op": "remove", "username": "bob"})).await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        assert_eq!(plan.get("link"), None);
        let made = writes(&cluster);
        assert_eq!(
            made,
            [
                "delete RoleBinding/zeabur-member-bob:developer",
                "delete RoleBinding/zeabur-member-bob:viewer",
                "delete ClusterRoleBinding/zeabur-member-bob",
                "delete User/bob"
            ]
        );
        assert_eq!(planned(&plan), made);
        assert_eq!(plan["writes"][0]["target"]["namespace"], "blog");
        assert_eq!(plan["writes"][2]["target"]["namespace"], "");
        assert_eq!(plan["writes"][3]["write"]["uid"], "uid-bob");
        assert_eq!(bindings(&cluster, "bob").len(), 0);
        let (status, body, _) = change(&cluster, json!({"op": "remove", "username": "ada"})).await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert_eq!(body["summary"]["key"], "members.removeSelf");
        let (status, ..) = change(&cluster, json!({"op": "remove", "username": "nobody"})).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn a_member_whose_sign_ins_cannot_be_read_is_still_removed() {
        let cluster = signed_in("zeabur:ada");
        cluster.update(|s| {
            s.forbidden_in_namespaces
                .insert("grants.identity.zeabur.com".to_owned());
            for object in &mut s.dynamic {
                if object
                    .types
                    .as_ref()
                    .is_some_and(|t| t.kind == "Credential")
                {
                    object.data["spec"] = json!({"user": "bob", "future": {}});
                }
            }
        });
        let (status, applied, _) =
            change(&cluster, json!({"op": "remove", "username": "bob"})).await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        assert_eq!(writes(&cluster).last().unwrap(), "delete User/bob");
    }

    #[tokio::test]
    async fn a_user_made_again_since_the_plan_is_not_removed() {
        let cluster = signed_in("zeabur:ada");
        let app = TestApi::new(&cluster).with_settings(settings()).router();
        let remove = json!({"op": "remove", "username": "bob"});
        let (status, plan) = send(&app, "POST", "/api/v1/members/plan", Some(&remove)).await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        cluster.update(|s| {
            let bob = s
                .dynamic
                .iter_mut()
                .find(|o| o.metadata.name.as_deref() == Some("bob"))
                .unwrap();
            bob.metadata.uid = Some("uid-bob-again".to_owned());
        });
        let body = json!({"change": remove, "writes": plan["writes"]});
        let (status, applied) = send(&app, "POST", "/api/v1/members/apply", Some(&body)).await;
        assert!(!status.is_success(), "{applied}");
        assert_eq!(
            dynamic(&cluster, NS, "bob").metadata.uid.as_deref(),
            Some("uid-bob-again")
        );
    }

    /// The memory cluster has no garbage collector: what the removed member owned stays, as with a
    /// slow one.
    #[tokio::test]
    async fn a_member_made_again_has_nothing_of_the_removed_one() {
        let cluster = signed_in("zeabur:ada");
        cluster.update(|s| {
            for object in &mut s.dynamic {
                if object.data["spec"]["user"] == "bob" {
                    own(object, "bob", "uid-bob");
                }
            }
        });
        let (status, applied, _) =
            change(&cluster, json!({"op": "remove", "username": "bob"})).await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        let (_, body) = call(&cluster, "GET", "/api/v1/members", None).await;
        assert_eq!(body["invitations"]["items"], json!([]), "{body}");

        let (status, applied, plan) =
            change(&cluster, json!({"op": "invite", "username": "bob"})).await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        assert_eq!(plan["newMember"], true, "{plan}");
        let again = dynamic(&cluster, NS, "bob").metadata.uid.unwrap();
        assert_ne!(again, "uid-bob");
        let name = plan["link"]["name"].as_str().unwrap();
        assert_eq!(
            zeabur_graph::OwnerGraph::references(&dynamic(&cluster, NS, name).metadata)[0].uid,
            again
        );
        let (_, body) = call(&cluster, "GET", "/api/v1/members", None).await;
        assert_eq!(body["invitations"]["items"][0]["name"], *name, "{body}");
        assert!(body["invitations"]["items"].get(1).is_none(), "{body}");
        let bob = &body["items"]["items"][1];
        assert_eq!(bob["username"], "bob", "{body}");
        assert_eq!(bob["passkeys"], json!([]), "{body}");
        assert_eq!(bob["sessions"], 0, "{body}");
    }

    #[tokio::test]
    async fn a_passkey_of_a_removed_user_of_the_same_name_is_not_another_of_yours() {
        let cluster = signed_in("zeabur:ada");
        let mut old = passkey("ada-old", "ada");
        own(&mut old, "ada", "uid-ada-before");
        cluster.update(|s| {
            s.dynamic.push(old);
            for object in &mut s.dynamic {
                if object.metadata.name.as_deref() == Some("ada-1") {
                    own(object, "ada", "uid-ada");
                }
            }
        });
        let only = "/api/v1/members/ada/credentials/ada-1";
        let (status, body) = call(&cluster, "DELETE", only, None).await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert_eq!(body["summary"]["key"], "account.lastPasskey");
        assert_eq!(writes(&cluster), Vec::<String>::new());
    }

    #[tokio::test]
    async fn without_an_issuer_no_link_is_planned() {
        let cluster = signed_in("zeabur:ada");
        let (status, body, _) = change_with(
            &cluster,
            Settings::default(),
            json!({"op": "invite", "username": "cy"}),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert_eq!(body["summary"]["key"], "members.noIssuer");
        assert_eq!(body["fixKey"]["key"], "members.noIssuer.fix");
        assert_eq!(writes(&cluster).len(), 0);
    }

    #[tokio::test]
    async fn a_new_member_gets_the_baseline_and_a_binding_per_project_before_the_link() {
        let cluster = signed_in("zeabur:ada");
        let (status, body, plan) = change(
            &cluster,
            json!({"op": "invite", "username": "cy", "projects": [
                {"project": "shop", "role": "developer"},
                {"project": "blog", "role": "viewer"}
            ]}),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(
            planned(&plan),
            [
                "create User/cy",
                "create ClusterRoleBinding/zeabur-member-cy",
                "create RoleBinding/zeabur-member-cy:viewer",
                "create RoleBinding/zeabur-member-cy:developer",
                "create Invitation/inv-",
            ]
        );
        let made = writes(&cluster);
        assert_eq!(
            made[..4],
            [
                "create User/cy",
                "create ClusterRoleBinding/zeabur-member-cy",
                "create RoleBinding/zeabur-member-cy:viewer",
                "create RoleBinding/zeabur-member-cy:developer",
            ]
        );
        assert!(made[4].starts_with("create Invitation/"));
        assert_eq!(
            bindings(&cluster, "cy"),
            [
                "/zeabur-member",
                "blog/zeabur-project-viewer",
                "shop/zeabur-project-developer"
            ]
        );
        assert_eq!(
            dynamic(&cluster, "shop", "zeabur-member-cy:developer").data["subjects"],
            json!([{"kind": "User", "apiGroup": "rbac.authorization.k8s.io", "name": "zeabur:cy"}])
        );
    }

    #[tokio::test]
    async fn an_admin_with_projects_or_a_project_twice_is_refused() {
        let cluster = signed_in("zeabur:ada");
        for body in [
            json!({"op": "invite", "username": "cy", "admin": true,
                   "projects": [{"project": "shop", "role": "viewer"}]}),
            json!({"op": "invite", "username": "cy", "projects": [
                {"project": "shop", "role": "viewer"}, {"project": "shop", "role": "developer"}]}),
            json!({"op": "invite", "username": "cy",
                   "projects": [{"project": "Shop", "role": "viewer"}]}),
        ] {
            let (status, answer, _) = change(&cluster, body).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{answer}");
        }
        assert_eq!(writes(&cluster).len(), 0);
    }

    #[tokio::test]
    async fn changing_a_role_replaces_its_binding_and_a_project_left_out_loses_it() {
        let cluster = signed_in("zeabur:ada");
        let (status, body, plan) = change(
            &cluster,
            json!({"op": "access", "username": "bob", "admin": false, "projects": [
                {"project": "shop", "role": "developer"},
                {"project": "billing", "role": "viewer"}
            ]}),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(
            bindings(&cluster, "bob"),
            [
                "/zeabur-member",
                "billing/zeabur-project-viewer",
                "shop/zeabur-project-developer"
            ]
        );
        let expected = [
            "create RoleBinding/zeabur-member-bob:viewer",
            "create RoleBinding/zeabur-member-bob:developer",
            "delete RoleBinding/zeabur-member-bob:developer",
            "delete RoleBinding/zeabur-member-bob:viewer",
        ];
        assert_eq!(writes(&cluster), expected);
        assert_eq!(planned(&plan), expected);
        assert!(
            plan["writes"][2]["beforeYaml"]
                .as_str()
                .unwrap()
                .contains("zeabur-project-developer")
        );
    }

    /// Admission may refuse the new binding; the member then still has the old one.
    #[tokio::test]
    async fn a_refused_new_role_leaves_the_old_one() {
        let cluster = signed_in("zeabur:ada");
        let held = bindings(&cluster, "bob");
        cluster.update(|s| {
            s.create_refusals.insert(
                "RoleBinding".to_owned(),
                Status::new(403, "Forbidden", "no new role bindings"),
            );
        });
        let (status, body, _) = change(
            &cluster,
            json!({"op": "access", "username": "bob", "admin": false, "projects": [
                {"project": "shop", "role": "developer"},
                {"project": "blog", "role": "developer"}
            ]}),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
        assert_eq!(bindings(&cluster, "bob"), held);
    }

    /// A binding of an earlier Zeabur has another name; it is replaced all the same.
    #[tokio::test]
    async fn a_role_change_replaces_a_binding_of_any_name_and_leaves_one_of_someone_else() {
        let cluster = signed_in("zeabur:ada");
        cluster.update(|s| {
            let shop = s
                .dynamic
                .iter_mut()
                .find(|o| o.metadata.namespace.as_deref() == Some("shop"))
                .unwrap();
            shop.metadata.name = Some("zeabur-member-bob".to_owned());
            let mut other = shop.clone();
            other.metadata.name = Some("by-hand".to_owned());
            other.metadata.labels = None;
            s.dynamic.push(other);
        });
        let to_developer =
            json!({"op": "project", "username": "bob", "project": "shop", "role": "developer"});
        let (status, body, _) = change(&cluster, to_developer.clone()).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(
            bindings(&cluster, "bob"),
            [
                "/zeabur-member",
                "blog/zeabur-project-developer",
                "shop/zeabur-project-developer"
            ]
        );
        let by_hand = json!({
            "target": {"apiVersion": "rbac.authorization.k8s.io/v1", "kind": "RoleBinding",
                       "plural": "rolebindings", "namespace": "shop", "name": "by-hand"},
            "write": {"type": "delete"}
        });
        let (status, body) = call(
            &cluster,
            "POST",
            "/api/v1/members/apply",
            Some(&json!({"change": to_developer, "writes": [by_hand]})),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    }

    /// The project bindings of `username`, as `project/role`.
    fn roles(cluster: &MemoryCluster, username: &str) -> Vec<String> {
        let mut found = bindings(cluster, username);
        found.retain(|binding| !binding.starts_with('/'));
        found
    }

    /// Plans `reviewed`, has another admin make `meanwhile`, then applies the plan: its answer, the
    /// planned writes and those it made.
    async fn overtaken(
        cluster: &MemoryCluster,
        settings: Settings,
        reviewed: &Value,
        meanwhile: &Value,
    ) -> (StatusCode, Value, Vec<String>, Vec<String>) {
        let app = TestApi::new(cluster)
            .with_settings(settings.clone())
            .router();
        let (status, plan) = send(&app, "POST", "/api/v1/members/plan", Some(reviewed)).await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        let (status, body, _) = change_with(cluster, settings, meanwhile.clone()).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let before = writes(cluster).len();
        let apply = json!({"change": reviewed, "writes": plan["writes"]});
        let (status, body) = send(&app, "POST", "/api/v1/members/apply", Some(&apply)).await;
        (
            status,
            body,
            planned(&plan),
            writes(cluster).split_off(before),
        )
    }

    fn role(project: &str, role: &str) -> Value {
        json!({"op": "project", "username": "bob", "project": project, "role": role})
    }

    /// bob is a Viewer in shop and a Developer in blog.
    #[tokio::test]
    async fn a_role_another_admin_gives_after_the_review_stays() {
        let access = |projects: Value| json!({"op": "access", "username": "bob", "admin": false, "projects": projects});
        let blog = json!([{"project": "blog", "role": "developer"}]);
        for (reviewed, meanwhile, status, left) in [
            (
                json!({"op": "project", "username": "bob", "project": "shop"}),
                role("shop", "developer"),
                StatusCode::OK,
                vec![
                    "blog/zeabur-project-developer",
                    "shop/zeabur-project-developer",
                ],
            ),
            (
                access(blog),
                role("shop", "developer"),
                StatusCode::OK,
                vec![
                    "blog/zeabur-project-developer",
                    "shop/zeabur-project-developer",
                ],
            ),
            (
                access(json!([])),
                role("billing", "viewer"),
                StatusCode::OK,
                vec!["billing/zeabur-project-viewer"],
            ),
            // Both give the same role: the second creation of its binding is refused.
            (
                role("blog", "viewer"),
                role("blog", "viewer"),
                StatusCode::CONFLICT,
                vec!["blog/zeabur-project-viewer", "shop/zeabur-project-viewer"],
            ),
        ] {
            let cluster = signed_in("zeabur:ada");
            let (answered, body, planned, made) =
                overtaken(&cluster, settings(), &reviewed, &meanwhile).await;
            assert_eq!(answered, status, "{reviewed}: {body}");
            assert_eq!(roles(&cluster, "bob"), left, "{reviewed}");
            assert!(made.iter().all(|w| planned.contains(w)), "{made:?}");
            let (_, body) = call(&cluster, "GET", "/api/v1/members", None).await;
            let shown: Vec<String> = body["items"]["items"][1]["projects"]
                .as_array()
                .unwrap()
                .iter()
                .map(|p| {
                    let (project, role) = (p["project"].as_str(), p["role"].as_str());
                    format!("{}/zeabur-project-{}", project.unwrap(), role.unwrap())
                })
                .collect();
            assert_eq!(shown, left, "{reviewed}");
        }
    }

    #[tokio::test]
    async fn a_member_with_a_role_given_after_the_review_is_not_reported_removed() {
        let remove = json!({"op": "remove", "username": "bob"});
        for (project, given) in [("shop", "developer"), ("billing", "viewer")] {
            let cluster = signed_in("zeabur:ada");
            let (status, body, planned, made) =
                overtaken(&cluster, settings(), &remove, &role(project, given)).await;
            assert_eq!(status, StatusCode::CONFLICT, "{body}");
            assert_eq!(body["summary"]["key"], "members.newRole");
            assert_eq!(body["summary"]["params"]["projects"], project);
            let applied: Vec<AppliedObject> =
                serde_json::from_value(body["applied"].clone()).unwrap();
            assert_eq!(applied.len(), made.len(), "{body}");
            assert!(made.iter().all(|w| planned.contains(w)), "{made:?}");
            // The role needs the baseline.
            assert!(bindings(&cluster, "bob").contains(&"/zeabur-member".to_owned()));
            let (_, body) = call(&cluster, "GET", "/api/v1/members", None).await;
            let bob = &body["items"]["items"][1];
            assert_eq!(bob["username"], "bob", "{body}");
            assert_eq!(
                bob["projects"],
                json!([{"project": project, "role": given}])
            );

            let (status, body, _) = change(&cluster, remove.clone()).await;
            assert_eq!(status, StatusCode::OK, "{body}");
            assert_eq!(bindings(&cluster, "bob"), Vec::<String>::new());
        }
    }

    #[tokio::test]
    async fn a_member_whose_roles_cannot_be_read_after_the_deletions_is_not_removed() {
        let cluster = signed_in("zeabur:ada");
        let app = TestApi::new(&cluster).with_settings(settings()).router();
        let remove = json!({"op": "remove", "username": "bob"});
        let (_, plan) = send(&app, "POST", "/api/v1/members/plan", Some(&remove)).await;
        cluster.update(|s| {
            s.forbidden_resources
                .insert("rolebindings.rbac.authorization.k8s.io".to_owned());
        });
        let apply = json!({"change": remove, "writes": plan["writes"]});
        let (status, body) = send(&app, "POST", "/api/v1/members/apply", Some(&apply)).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
        assert!(!writes(&cluster).contains(&"delete User/bob".to_owned()));
    }

    #[tokio::test]
    async fn an_account_whose_deletion_fails_says_what_was_deleted_before() {
        let cluster = signed_in("zeabur:ada");
        cluster.update(|s| {
            let refusal = Status::new(403, "Forbidden", "keep the users");
            s.write_refusals.insert("User/bob".to_owned(), refusal);
        });
        let (status, body, plan) =
            change(&cluster, json!({"op": "remove", "username": "bob"})).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
        assert_eq!(body["failed"]["object"]["kind"], "User", "{body}");
        assert_eq!(body["failed"]["step"], 3, "{body}");
        let applied: Vec<AppliedObject> = serde_json::from_value(body["applied"].clone()).unwrap();
        let applied: Vec<String> = applied
            .iter()
            .map(|o| format!("{} {}/{}", o.verb, o.kind, o.name))
            .collect();
        assert_eq!(applied, planned(&plan)[..3]);
    }

    /// bob reaches the build registry while he is a Developer in any project.
    #[tokio::test]
    async fn the_registry_binding_follows_the_review() {
        let registry = "zot/zeabur-registry-client";
        let settings = || Settings {
            builds: BuildSettings {
                registry: Some("zot.zot.svc:5000".to_owned()),
            },
            ..settings()
        };
        let take = json!({"op": "project", "username": "bob", "project": "blog"});
        for (also, meanwhile, left) in [
            // Already deleted with the role, by the other admin.
            (
                None,
                role("blog", "viewer"),
                vec!["blog/zeabur-project-viewer"],
            ),
            // Another project still needs it.
            (
                Some(role("lab", "developer")),
                role("blog", "viewer"),
                vec![
                    "blog/zeabur-project-viewer",
                    "lab/zeabur-project-developer",
                    registry,
                ],
            ),
        ] {
            let cluster = signed_in("zeabur:ada");
            cluster.update(|s| {
                s.served.push(ServedResource::readable(
                    "",
                    "v1",
                    "namespaces",
                    "Namespace",
                    false,
                ));
                s.dynamic.push(rbac(json!({
                    "apiVersion": "v1", "kind": "Namespace", "metadata": {"name": "zot"}
                })));
                s.dynamic
                    .push(rbac(registry_binding("zot", &Holder::member("bob"))));
            });
            if let Some(also) = also {
                let (status, body, _) = change_with(&cluster, settings(), also).await;
                assert_eq!(status, StatusCode::OK, "{body}");
            }
            let (status, body, planned, made) =
                overtaken(&cluster, settings(), &take, &meanwhile).await;
            assert_eq!(status, StatusCode::OK, "{body}");
            assert!(made.iter().all(|w| planned.contains(w)), "{made:?}");
            let mut held = roles(&cluster, "bob");
            held.retain(|binding| !binding.starts_with("shop/"));
            assert_eq!(held, left);
        }
    }

    #[tokio::test]
    async fn a_write_for_another_member_or_with_a_wider_role_is_refused() {
        let binding = |verb: &str, name: &str, user: &str, role: &str| {
            let object = json!({
                "apiVersion": "rbac.authorization.k8s.io/v1", "kind": "RoleBinding",
                "metadata": {"name": name, "namespace": "shop"},
                "roleRef": {"apiGroup": "rbac.authorization.k8s.io", "kind": "ClusterRole",
                            "name": role},
                "subjects": [{"apiGroup": "rbac.authorization.k8s.io", "kind": "User",
                              "name": format!("zeabur:{user}")}]
            });
            let write = if verb == "create" {
                json!({"type": "create", "body": object})
            } else {
                json!({"type": "delete"})
            };
            json!({
                "target": {"apiVersion": "rbac.authorization.k8s.io/v1", "kind": "RoleBinding",
                           "plural": "rolebindings", "namespace": "shop", "name": name},
                "write": write
            })
        };
        let mine = "zeabur-member-bob:developer";
        for tampered in [
            binding("create", mine, "ada", "zeabur-project-developer"),
            binding("create", mine, "bob", "cluster-admin"),
            binding(
                "create",
                "zeabur-member-ada:developer",
                "ada",
                "zeabur-project-developer",
            ),
            binding(
                "delete",
                "zeabur-member-ada:viewer",
                "ada",
                "zeabur-project-viewer",
            ),
        ] {
            let cluster = signed_in("zeabur:ada");
            cluster.update(|s| {
                let ada = role_binding("shop", &Holder::member("ada"), ProjectRole::Viewer);
                s.dynamic.push(rbac(ada));
            });
            let apply = json!({"change": role("shop", "developer"), "writes": [tampered]});
            let (status, body) =
                call(&cluster, "POST", "/api/v1/members/apply", Some(&apply)).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{tampered}: {body}");
            assert_eq!(writes(&cluster), Vec::<String>::new());
        }
    }

    /// Another admin may change the member's access after the person picked them.
    #[tokio::test]
    async fn a_change_in_one_project_leaves_what_others_changed_meanwhile() {
        let cluster = signed_in("zeabur:ada");
        cluster.update(|s| {
            s.dynamic
                .retain(|o| o.metadata.namespace.as_deref() != Some("shop"));
            s.dynamic.push(rbac(role_binding(
                "billing",
                &Holder::member("bob"),
                ProjectRole::Viewer,
            )));
        });
        let (status, body, plan) = change(
            &cluster,
            json!({"op": "project", "username": "bob", "project": "lab", "role": "viewer"}),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(
            planned(&plan),
            ["create RoleBinding/zeabur-member-bob:viewer"]
        );
        let (status, body, plan) = change(
            &cluster,
            json!({"op": "project", "username": "bob", "project": "lab"}),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(
            planned(&plan),
            ["delete RoleBinding/zeabur-member-bob:viewer"]
        );
        assert_eq!(
            bindings(&cluster, "bob"),
            [
                "/zeabur-member",
                "billing/zeabur-project-viewer",
                "blog/zeabur-project-developer"
            ]
        );
    }

    #[tokio::test]
    async fn an_admin_gets_no_role_in_one_project() {
        let cluster = signed_in("zeabur:ada");
        let (status, body, _) = change(
            &cluster,
            json!({"op": "project", "username": "ada", "project": "shop", "role": "viewer"}),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
        assert_eq!(writes(&cluster).len(), 0);
    }

    #[tokio::test]
    async fn an_admin_loses_their_project_bindings_and_nobody_demotes_themselves() {
        let cluster = signed_in("zeabur:ada");
        let (status, body, plan) = change(
            &cluster,
            json!({"op": "access", "username": "bob", "admin": true}),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(bindings(&cluster, "bob"), ["/zeabur-member"]);
        assert_eq!(planned(&plan)[0], "patch User/bob");
        assert_eq!(
            dynamic(&cluster, NS, "bob").data["spec"]["accountType"],
            "Admin"
        );
        let (status, body, _) = change(
            &cluster,
            json!({"op": "access", "username": "ada", "admin": false}),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert_eq!(body["summary"]["key"], "members.demoteSelf");
    }

    #[tokio::test]
    async fn without_the_member_roles_projects_are_refused() {
        let cluster = signed_in("zeabur:ada");
        let off = Settings {
            identity: IdentitySettings {
                issuer: Some("https://id.example.com/".to_owned()),
                ..IdentitySettings::default()
            },
            ..Settings::default()
        };
        let (status, body, _) = change_with(
            &cluster,
            off,
            json!({"op": "access", "username": "bob", "admin": false,
                   "projects": [{"project": "shop", "role": "viewer"}]}),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert_eq!(body["summary"]["key"], "members.noProjectRoles");
        assert_eq!(writes(&cluster).len(), 0);
    }

    #[tokio::test]
    async fn a_refused_binding_read_stops_the_plan() {
        let cluster = signed_in("zeabur:ada");
        cluster.update(|s| {
            s.forbidden_resources
                .insert("rolebindings.rbac.authorization.k8s.io".to_owned());
        });
        let (status, body, _) = change(
            &cluster,
            json!({"op": "access", "username": "bob", "admin": false, "projects": []}),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
        assert_eq!(body["denied"]["resource"], "rolebindings");
        assert_eq!(writes(&cluster).len(), 0);
    }

    #[tokio::test]
    async fn a_plan_is_refused_once_the_member_changed_or_its_writes_were_changed() {
        let cluster = signed_in("zeabur:ada");
        let app = TestApi::new(&cluster).with_settings(settings()).router();
        let change = json!({"op": "access", "username": "bob", "admin": true});
        let (status, plan) = send(&app, "POST", "/api/v1/members/plan", Some(&change)).await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        let mut moved = plan["writes"].clone();
        let [user, bindings @ ..] = moved.as_array_mut().unwrap().as_mut_slice() else {
            panic!("{plan}");
        };
        assert!(!bindings.is_empty(), "{plan}");
        assert_eq!(user["target"]["kind"], "User");
        user["target"]["namespace"] = json!("kube-system");
        let (status, body) = send(
            &app,
            "POST",
            "/api/v1/members/apply",
            Some(&json!({"change": change, "writes": moved})),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
        cluster.update(|s| {
            if let Some(bob) = s
                .dynamic
                .iter_mut()
                .find(|o| o.metadata.name.as_deref() == Some("bob"))
            {
                bob.metadata.resource_version = Some("2".to_owned());
            }
        });
        let (status, body) = send(
            &app,
            "POST",
            "/api/v1/members/apply",
            Some(&json!({"change": change, "writes": plan["writes"]})),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert_eq!(body["failed"]["object"]["kind"], "User", "{body}");
        assert_eq!(writes(&cluster), Vec::<String>::new());
    }

    #[tokio::test]
    async fn an_apply_refuses_to_remove_or_demote_the_person_who_sends_it() {
        let other = signed_in("zeabur:bob");
        let planner = TestApi::new(&other).with_settings(settings()).router();
        let cluster = signed_in("zeabur:ada");
        let app = TestApi::new(&cluster).with_settings(settings()).router();
        for (change, key) in [
            (
                json!({"op": "remove", "username": "ada"}),
                "members.removeSelf",
            ),
            (
                json!({"op": "access", "username": "ada", "admin": false, "projects": []}),
                "members.demoteSelf",
            ),
        ] {
            let (status, plan) =
                send(&planner, "POST", "/api/v1/members/plan", Some(&change)).await;
            assert_eq!(status, StatusCode::OK, "{plan}");
            let (status, body) = send(
                &app,
                "POST",
                "/api/v1/members/apply",
                Some(&json!({"change": change, "writes": plan["writes"]})),
            )
            .await;
            assert_eq!(status, StatusCode::CONFLICT, "{body}");
            assert_eq!(body["summary"]["key"], key);
        }
        assert_eq!(writes(&cluster).len(), 0);
    }

    #[tokio::test]
    async fn an_invitation_of_a_member_removed_since_the_plan_is_refused() {
        let cluster = signed_in("zeabur:ada");
        let app = TestApi::new(&cluster).with_settings(settings()).router();
        let invite = json!({"op": "invite", "username": "bob"});
        let (status, plan) = send(&app, "POST", "/api/v1/members/plan", Some(&invite)).await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        cluster.update(|s| {
            s.dynamic.retain(|o| {
                !(o.types.as_ref().is_some_and(|t| t.kind == "User")
                    && o.metadata.name.as_deref() == Some("bob"))
            });
        });
        let (status, body) = send(
            &app,
            "POST",
            "/api/v1/members/apply",
            Some(&json!({"change": invite, "writes": plan["writes"]})),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
        assert_eq!(writes(&cluster).len(), 0);
    }

    #[tokio::test]
    async fn an_invitation_planned_before_another_one_is_still_made() {
        let cluster = signed_in("zeabur:ada");
        let app = TestApi::new(&cluster).with_settings(settings()).router();
        let invite = json!({"op": "invite", "username": "bob"});
        let (_, first) = send(&app, "POST", "/api/v1/members/plan", Some(&invite)).await;
        let (_, second) = send(&app, "POST", "/api/v1/members/plan", Some(&invite)).await;
        let apply = |plan: &Value| json!({"change": invite, "writes": plan["writes"]});
        let (status, body) =
            send(&app, "POST", "/api/v1/members/apply", Some(&apply(&first))).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let (status, body) =
            send(&app, "POST", "/api/v1/members/apply", Some(&apply(&second))).await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }

    /// Plans an invitation of `username`, `count` times before any is applied.
    async fn plans(app: &Router, username: &str, count: usize) -> Vec<Value> {
        let invite = json!({"op": "invite", "username": username});
        let mut plans = Vec::new();
        for _ in 0..count {
            let (status, plan) = send(app, "POST", "/api/v1/members/plan", Some(&invite)).await;
            assert_eq!(status, StatusCode::OK, "{plan}");
            plans.push(plan);
        }
        plans
    }

    async fn apply_invitation(app: &Router, username: &str, plan: &Value) -> (StatusCode, Value) {
        let body = json!({"change": {"op": "invite", "username": username},
                          "writes": plan["writes"]});
        send(app, "POST", "/api/v1/members/apply", Some(&body)).await
    }

    #[tokio::test]
    async fn an_invitation_ends_the_older_link_even_when_the_request_ends() {
        let cluster = signed_in("zeabur:ada");
        let app = TestApi::new(&cluster).with_settings(settings()).router();
        let plan = plans(&app, "cy", 1).await.remove(0);
        let name = plan["link"]["name"].as_str().unwrap().to_owned();
        let gate = Arc::new(tokio::sync::Semaphore::new(0));
        let held = Recording::new(cluster.clone()).holding_writes_of(&name, &gate);
        let app = TestApi::new(&held).with_settings(settings()).router();
        let request = tokio::spawn(async move { apply_invitation(&app, "cy", &plan).await });
        let patience = std::time::Duration::from_secs(10);
        tokio::time::timeout(patience, async {
            while !writes(&cluster).iter().any(|w| w == "create User/cy") {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("the member is made");
        cluster.update(|s| {
            s.dynamic.push(object(
                "Invitation", "inv-cy",
                json!({"user": "cy", "tokenHash": format!("sha256:{}", "0".repeat(64)), "expiresAt": 4_000_000_000_i64}),
                json!({"identity.zeabur.com/user": "cy"}),
            ));
        });
        assert_eq!(invitations_of(&cluster, "cy"), ["inv-cy"]);
        request.abort();
        assert!(request.await.unwrap_err().is_cancelled());
        gate.add_permits(1);
        tokio::time::timeout(patience, async {
            while invitations_of(&cluster, "cy") != [name.as_str()] {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("only the new link works");
    }

    #[tokio::test]
    async fn of_two_links_planned_at_once_only_the_one_applied_last_works() {
        let cluster = signed_in("zeabur:ada");
        let app = TestApi::new(&cluster).with_settings(settings()).router();
        let plans = plans(&app, "bob", 2).await;
        // The first plan is applied again at the end: its link was ended, so it is made again.
        for plan in [&plans[0], &plans[1], &plans[0]] {
            let (status, body) = apply_invitation(&app, "bob", plan).await;
            assert_eq!(status, StatusCode::OK, "{body}");
            assert_eq!(
                invitations_of(&cluster, "bob"),
                [plan["link"]["name"].as_str().unwrap()]
            );
        }
        let (status, _) = apply_invitation(&app, "bob", &plans[0]).await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(
            invitations_of(&cluster, "bob"),
            [plans[0]["link"]["name"].as_str().unwrap()]
        );
    }

    /// Someone else can make a link for a member between the write of their `User` and that of
    /// their first link; a link of a removed member of the same name can be left too.
    #[tokio::test]
    async fn the_first_link_of_a_new_member_ends_any_other() {
        let cluster = signed_in("zeabur:ada");
        let app = TestApi::new(&cluster).with_settings(settings()).router();
        let plans = plans(&app, "cy", 1).await;
        cluster.update(|s| {
            s.dynamic.push(object(
                "Invitation",
                "inv-cy",
                json!({"user": "cy", "tokenHash": format!("sha256:{}", "0".repeat(64)), "expiresAt": 4_000_000_000_i64}),
                json!({"identity.zeabur.com/user": "cy"}),
            ));
        });
        let (status, body) = apply_invitation(&app, "cy", &plans[0]).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(
            invitations_of(&cluster, "cy"),
            [plans[0]["link"]["name"].as_str().unwrap()]
        );
    }

    #[tokio::test]
    async fn a_link_that_could_not_end_an_older_one_says_so() {
        let cluster = signed_in("zeabur:ada");
        let app = TestApi::new(&cluster).with_settings(settings()).router();
        let plans = plans(&app, "bob", 2).await;
        let (status, body) = apply_invitation(&app, "bob", &plans[0]).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let older = plans[0]["link"]["name"].as_str().unwrap();
        cluster.update(|s| {
            s.write_refusals.insert(
                format!("Invitation/{older}"),
                Status::new(500, "InternalError", "etcd is slow"),
            );
        });
        let (status, problem) = apply_invitation(&app, "bob", &plans[1]).await;
        assert!(status.is_server_error(), "{status}: {problem}");
        assert_eq!(problem["summary"]["key"], "members.olderLink");
        assert_eq!(problem["summary"]["params"]["name"], "bob");
        let made: Vec<AppliedObject> = serde_json::from_value(problem["applied"].clone()).unwrap();
        assert!(
            made.iter()
                .any(|o| o.verb == "create" && plans[1]["link"]["name"] == o.name.as_str())
        );

        let path = "/api/v1/members/bob/setup-links";
        let (status, problem) = send(&app, "POST", path, Some(&json!({}))).await;
        assert!(status.is_server_error(), "{status}: {problem}");
        assert_eq!(problem["summary"]["key"], "members.olderLink");
    }

    #[tokio::test]
    async fn a_deletion_of_an_object_already_gone_is_done_and_another_members_object_is_refused() {
        let cluster = signed_in("zeabur:ada");
        let app = TestApi::new(&cluster).with_settings(settings()).router();
        let invite = json!({"op": "invite", "username": "bob"});
        let (status, plan) = send(&app, "POST", "/api/v1/members/plan", Some(&invite)).await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        cluster.update(|s| {
            s.dynamic
                .retain(|o| o.metadata.name.as_deref() != Some("inv-bob"));
        });
        let (status, body) = send(
            &app,
            "POST",
            "/api/v1/members/apply",
            Some(&json!({"change": invite, "writes": plan["writes"]})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let made = writes(&cluster);
        assert_eq!(made.len(), 2, "{made:?}");
        assert!(made[1].starts_with("create Invitation/"), "{made:?}");

        let cluster = signed_in("zeabur:ada");
        let app = TestApi::new(&cluster).with_settings(settings()).router();
        let remove = json!({"op": "remove", "username": "bob"});
        let (status, plan) = send(&app, "POST", "/api/v1/members/plan", Some(&remove)).await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        let mut writes_sent = plan["writes"].clone();
        writes_sent.as_array_mut().unwrap().insert(
            0,
            json!({
                "target": {"apiVersion": "identity.zeabur.com/v1alpha1", "kind": "Credential",
                           "plural": "credentials", "namespace": NS, "name": "ada-1"},
                "write": {"type": "delete", "uid": "uid-ada-1"}
            }),
        );
        let (status, body) = send(
            &app,
            "POST",
            "/api/v1/members/apply",
            Some(&json!({"change": remove, "writes": writes_sent})),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
        assert_eq!(writes(&cluster).len(), 0);
    }

    /// Turning on AAL3 needs a device-bound passkey of your own, so you can still sign in after.
    #[tokio::test]
    async fn aal3_turns_on_only_for_an_admin_with_a_device_bound_passkey() {
        let aal3 = json!({"adminSignIn": "device-bound-passkey"});
        let uri = "/api/v1/settings/sign-in";
        let (status, problem) = call(&signed_in("zeabur:bob"), "PUT", uri, Some(&aal3)).await;
        assert_eq!(status, StatusCode::CONFLICT, "{problem}");
        assert_eq!(problem["summary"]["key"], "settings.signIn.noDeviceBound");

        let synced = signed_in("zeabur:ada");
        synced.update(|s| {
            for object in &mut s.dynamic {
                if object.metadata.name.as_deref() == Some("ada-1") {
                    object.data["spec"]["passkey"]["backupEligible"] = json!(true);
                }
            }
        });
        let (status, _) = call(&synced, "PUT", uri, Some(&aal3)).await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(writes(&synced), Vec::<String>::new());

        let bound = signed_in("zeabur:ada");
        let (_, before) = call(&bound, "GET", "/api/v1/settings/sign-in", None).await;
        assert_eq!(
            (
                &before["teams"],
                &before["adminSignIn"],
                &before["deviceBoundPasskey"]
            ),
            (&json!("single"), &json!("two-factor"), &json!(true))
        );
        let (status, after) = call(
            &bound,
            "PUT",
            "/api/v1/settings/sign-in",
            Some(&json!({"adminSignIn": "device-bound-passkey", "teams": "multiple"})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{after}");
        assert_eq!(
            (&after["teams"], &after["adminSignIn"]),
            (&json!("multiple"), &json!("device-bound-passkey"))
        );
        assert_eq!(after["storedIn"]["name"], "zeabur-identity-settings");
        assert_eq!(after["storedIn"]["namespace"], NS);
        assert_eq!(writes(&bound).len(), 1, "both settings in one write");

        let (status, off) = call(
            &bound,
            "PUT",
            uri,
            Some(&json!({"adminSignIn": "two-factor"})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{off}");
        assert_eq!(
            (&off["teams"], &off["adminSignIn"]),
            (&json!("multiple"), &json!("two-factor"))
        );
    }

    #[tokio::test]
    async fn a_sign_in_change_is_sent_and_a_refused_one_is_not() {
        let uri = "/api/v1/settings/sign-in";
        let cluster = signed_in("zeabur:bob");
        let (used, seen) = recorder();
        let app = TestApi::new(&cluster)
            .with_settings(settings())
            .with_used(used)
            .router();
        let (status, _) = send(
            &app,
            "PUT",
            uri,
            Some(&json!({"adminSignIn": "device-bound-passkey"})),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(taken(&seen), Vec::<Feature>::new());
        let (status, body) = send(&app, "PUT", uri, Some(&json!({"teams": "multiple"}))).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(taken(&seen), [Feature::SignInConfigured]);
    }
}
