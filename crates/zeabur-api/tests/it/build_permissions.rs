//! Builder permissions through the project and cluster plans.

#[cfg(test)]
mod tests {
    use axum::http::StatusCode;
    use serde_json::{Value, json};
    use zeabur_core::problem::Status;
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{DynamicObject, Identity, ServedResource};

    use crate::common::{app, apply_body, plan_and_apply, send};
    use crate::support::resume_of;

    const PLAN: &str = "/api/v1/cluster/build-permissions/plan";
    const APPLY: &str = "/api/v1/cluster/build-permissions/apply";
    const GAPS: &str = "/api/v1/cluster/gaps";
    const RBAC: &str = "rbac.authorization.k8s.io";
    const ROLE: &str = "not-a-release-name";

    fn role(name: &str) -> DynamicObject {
        serde_json::from_value(
            json!({"apiVersion":"rbac.authorization.k8s.io/v1","kind":"ClusterRole",
            "metadata":{"name":name,"labels":{"builder.zeabur.com/controller-namespace":"ci"}}}),
        )
        .unwrap()
    }

    fn binding(project: &str, name: &str, account: &str) -> DynamicObject {
        serde_json::from_value(
            json!({"apiVersion":"rbac.authorization.k8s.io/v1","kind":"RoleBinding",
            "metadata":{"name":name,"namespace":project,"uid":"binding-id","resourceVersion":"4"},
            "roleRef":{"kind":"ClusterRole","name":ROLE,"apiGroup":RBAC},
            "subjects":[{"kind":"ServiceAccount","name":account,"namespace":"ci"}]}),
        )
        .unwrap()
    }

    fn cluster() -> MemoryCluster {
        let namespaces = ["shop", "blog", "outside"].map(|name| {
            let labels = if name == "outside" {
                json!({})
            } else {
                json!({"zeabur.com/project": "true"})
            };
            serde_json::from_value(json!({
                "metadata": {"name": name, "resourceVersion": "1", "uid": name, "labels": labels}
            }))
            .unwrap()
        });
        MemoryCluster::new(State {
            identity: Identity {
                username: "alice".into(),
                ..Identity::default()
            },
            namespaces: namespaces.into(),
            served: vec![ServedResource::readable(
                RBAC,
                "v1",
                "rolebindings",
                "RoleBinding",
                true,
            )],
            dynamic: vec![role(ROLE)],
            ..State::default()
        })
    }

    async fn project(cluster: &MemoryCluster, name: &str, op: &str) -> Value {
        let path = format!("/api/v1/projects/{name}/plan");
        let (status, body) = send(
            &app(cluster),
            "POST",
            &path,
            Some(&json!({"changes":[{"op":op}]})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body
    }

    fn grant(plan: &Value) -> Option<&Value> {
        plan["objects"]
            .as_array()?
            .iter()
            .find(|o| o["target"]["kind"] == "RoleBinding")
    }

    #[tokio::test]
    async fn create_and_adopt_grant_the_discovered_role_unless_already_granted() {
        let cluster = cluster();
        for (name, op) in [("new", "createProject"), ("outside", "adopt")] {
            let plan = project(&cluster, name, op).await;
            let body = &grant(&plan).unwrap()["write"]["body"];
            assert_eq!(body["metadata"]["name"], "zeabur-builder");
            assert_eq!(body["metadata"]["namespace"], name);
            assert_eq!(body["roleRef"]["name"], ROLE);
            assert_eq!(
                body["subjects"],
                json!([{"kind":"ServiceAccount","name":"zeabur-builder","namespace":"ci"}])
            );
        }
        cluster.update(|s| {
            s.dynamic
                .push(binding("outside", "manual", "zeabur-builder"));
        });
        assert!(grant(&project(&cluster, "outside", "adopt").await).is_none());
        cluster.update(|s| {
            s.dynamic
                .push(binding("outside", "zeabur-builder", "other"));
        });
        assert!(grant(&project(&cluster, "outside", "adopt").await).is_none());
        cluster.update(|s| {
            s.dynamic
                .retain(|o| o.metadata.name.as_deref() != Some("manual"));
        });
        let (status, error) = send(
            &app(&cluster),
            "POST",
            "/api/v1/projects/outside/plan",
            Some(&json!({"changes":[{"op":"adopt"}]})),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{error}");
        assert!(error["detail"].as_str().unwrap().contains("zeabur-builder"));
    }

    #[tokio::test]
    async fn the_project_label_is_written_after_the_binding() {
        let cluster = cluster();
        cluster.update(|s| {
            s.dynamic
                .push(binding("shop", "zeabur-builder", "zeabur-builder"));
        });
        for (name, op) in [("outside", "adopt"), ("shop", "unadopt")] {
            let plan = project(&cluster, name, op).await;
            let kinds: Vec<_> = plan["objects"]
                .as_array()
                .unwrap()
                .iter()
                .map(|o| o["target"]["kind"].as_str().unwrap())
                .collect();
            assert_eq!(kinds, ["RoleBinding", "Namespace"], "{op}");
        }
    }

    #[tokio::test]
    async fn letting_go_pins_the_matching_binding_and_leaves_an_edited_subject_alone() {
        let cluster = cluster();
        cluster.update(|s| {
            s.dynamic.push(binding("shop", "manual", "zeabur-builder"));
            s.dynamic
                .push(binding("shop", "zeabur-builder", "zeabur-builder"));
        });
        let plan = project(&cluster, "shop", "unadopt").await;
        let deletion = grant(&plan).unwrap();
        assert_eq!(deletion["target"]["name"], "zeabur-builder");
        assert_eq!(deletion["write"]["type"], "delete");
        assert_eq!(deletion["write"]["uid"], "binding-id");
        cluster
            .update(|s| s.dynamic.last_mut().unwrap().data["subjects"][0]["name"] = json!("other"));
        assert!(grant(&project(&cluster, "shop", "unadopt").await).is_none());
    }

    #[tokio::test]
    async fn missing_rights_or_an_uncertain_role_never_stop_a_new_project() {
        for (denied, warning) in [
            ("create rolebindings", "buildsPermissionDenied"),
            ("bind clusterroles", "buildsPermissionDenied"),
            ("ambiguous", "builderRoleUnknown"),
            ("unreadable", "builderRoleUnknown"),
        ] {
            let cluster = cluster();
            cluster.update(|s| match denied {
                "ambiguous" => s.dynamic.push(role("another")),
                "unreadable" => {
                    s.forbidden_resources
                        .insert("clusterroles.rbac.authorization.k8s.io".into());
                }
                _ => {
                    s.refused_rights.insert(denied.into());
                }
            });
            let plan = project(&cluster, "new", "createProject").await;
            assert!(grant(&plan).is_none());
            assert!(
                plan["warnings"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|w| w["type"] == warning),
                "{plan}"
            );
            let (status, result) =
                plan_and_apply(&app(&cluster), "new", json!([{"op":"createProject"}])).await;
            assert_eq!(status, StatusCode::OK, "{result}");
            assert_eq!(result["applied"][0]["target"]["kind"], "Namespace");
        }
    }

    #[tokio::test]
    async fn resume_finishes_the_grant_in_the_namespace_already_created() {
        let cluster = cluster();
        cluster.update(|s| {
            s.namespace_lifecycle = true;
            s.write_refusals.insert(
                "RoleBinding/zeabur-builder".into(),
                Status::new(500, "InternalError", "retry"),
            );
        });
        let router = app(&cluster);
        let changes = json!([{"op":"createProject"}]);
        let plan = project(&cluster, "new", "createProject").await;
        let (_, problem) = send(
            &router,
            "POST",
            "/api/v1/projects/new/apply",
            Some(&apply_body(&changes, &plan)),
        )
        .await;
        assert_eq!(problem["applied"][0]["kind"], "Namespace", "{problem}");
        let resume = resume_of(&plan, &problem, &[]);
        cluster.update(|s| s.write_refusals.clear());
        let (_, left) = send(
            &router,
            "POST",
            "/api/v1/projects/new/plan",
            Some(&json!({"changes":changes,"resume":resume})),
        )
        .await;
        assert_eq!(
            left["objects"][0]["target"]["kind"], "RoleBinding",
            "{left}"
        );
        let mut body = apply_body(&changes, &left);
        body["resume"] = json!(resume);
        let (status, applied) =
            send(&router, "POST", "/api/v1/projects/new/apply", Some(&body)).await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        assert_eq!(applied["applied"][0]["target"]["name"], "zeabur-builder");
    }

    fn finding(answer: &Value) -> Option<&Value> {
        answer["items"]
            .as_array()?
            .iter()
            .find(|g| g["rule"] == "builds-permission")
    }

    #[tokio::test]
    async fn the_cluster_suggestion_and_plan_follow_grants_under_any_name() {
        let cluster = cluster();
        let router = app(&cluster);
        let (_, gaps) = send(&router, "GET", GAPS, None).await;
        let gap = finding(&gaps).unwrap();
        assert_eq!(gap["severity"], "warning");
        assert_eq!(gap["fix"]["type"], "allowBuilds");
        assert_eq!(
            gap["message"]["params"],
            json!({"count":"2","projects":"blog, shop"})
        );
        cluster.update(|s| {
            s.dynamic.push(binding("blog", "existing", "zeabur-builder"));
            let everywhere = json!({
                "kind": "ClusterRoleBinding", "apiVersion": "rbac.authorization.k8s.io/v1",
                "metadata": {"name": "old"},
                "roleRef": {"apiGroup": RBAC, "kind": "ClusterRole", "name": ROLE},
                "subjects": [{"kind": "ServiceAccount", "name": "zeabur-builder", "namespace": "ci"}]
            });
            s.dynamic.push(serde_json::from_value(everywhere).unwrap());
        });
        let (_, gaps) = send(&router, "GET", GAPS, None).await;
        let gap = finding(&gaps).unwrap();
        assert_eq!(gap["severity"], "advice");
        assert_eq!(gap["message"]["params"]["count"], "1");
        let (_, left) = send(&router, "POST", PLAN, None).await;
        assert_eq!(left["writes"][0]["target"]["namespace"], "shop", "{left}");
        let (status, body) = send(&router, "POST", APPLY, Some(&left)).await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
        let written = cluster
            .inspect(|s| {
                s.writes
                    .iter()
                    .map(|w| w.target.namespace.clone())
                    .collect::<Vec<_>>()
            })
            .unwrap();
        assert_eq!(written, ["shop"]);
        cluster.update(|s| {
            s.dynamic
                .push(binding("shop", "zeabur-builder", "zeabur-builder"));
        });
        let (_, gaps) = send(&router, "GET", GAPS, None).await;
        assert!(finding(&gaps).is_none());
        let (_, done) = send(&router, "POST", PLAN, None).await;
        assert_eq!(done["writes"], json!([]));
    }

    #[tokio::test]
    async fn apply_sends_what_was_reviewed_whatever_was_granted_meanwhile() {
        for (name, account, expected, written) in [
            (
                "existing",
                "zeabur-builder",
                StatusCode::NO_CONTENT,
                vec!["blog", "shop"],
            ),
            (
                "zeabur-builder",
                "zeabur-builder",
                StatusCode::CONFLICT,
                vec![],
            ),
            ("zeabur-builder", "other", StatusCode::CONFLICT, vec![]),
        ] {
            let cluster = cluster();
            let router = app(&cluster);
            let (_, plan) = send(&router, "POST", PLAN, None).await;
            cluster.update(|s| s.dynamic.push(binding("blog", name, account)));
            let (status, body) = send(&router, "POST", APPLY, Some(&plan)).await;
            assert_eq!(status, expected, "{body}");
            let made: Vec<_> = cluster
                .inspect(|s| {
                    s.writes
                        .iter()
                        .map(|w| w.target.namespace.clone())
                        .collect()
                })
                .unwrap();
            assert_eq!(made, written);
        }
    }

    #[tokio::test]
    async fn apply_refuses_a_grant_to_a_builder_that_is_gone_or_replaced() {
        for (now, expected) in [
            (vec![], StatusCode::CONFLICT),
            (vec![role("one"), role("two")], StatusCode::CONFLICT),
            (vec![role("another")], StatusCode::BAD_REQUEST),
        ] {
            let cluster = cluster();
            let router = app(&cluster);
            let (_, plan) = send(&router, "POST", PLAN, None).await;
            cluster.update(|s| s.dynamic = now);
            let (status, body) = send(&router, "POST", APPLY, Some(&plan)).await;
            assert_eq!(status, expected, "{body}");
            assert!(cluster.inspect(|s| s.writes.is_empty()).unwrap());
        }
    }

    #[tokio::test]
    async fn apply_refuses_another_role_or_a_non_project_before_any_write() {
        let cluster = cluster();
        let router = app(&cluster);
        let (_, plan) = send(&router, "POST", PLAN, None).await;
        for outside in [true, false] {
            let mut tampered = plan.clone();
            let write = &mut tampered["writes"][1];
            if outside {
                write["target"]["namespace"] = json!("outside");
                write["write"]["body"]["metadata"]["namespace"] = json!("outside");
            } else {
                write["write"]["body"]["roleRef"]["name"] = json!("other");
            }
            let (status, problem) = send(&router, "POST", APPLY, Some(&tampered)).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{problem}");
            assert!(cluster.inspect(|s| s.writes.is_empty()).unwrap());
        }
    }

    #[tokio::test]
    async fn a_developer_without_binding_reads_gets_no_suggestion_or_grant() {
        let cluster = cluster();
        cluster.update(|s| {
            s.forbidden_resources
                .insert("rolebindings.rbac.authorization.k8s.io".into());
            s.forbidden_in_namespaces
                .insert("rolebindings.rbac.authorization.k8s.io".into());
        });
        let router = app(&cluster);
        let (_, gaps) = send(&router, "GET", GAPS, None).await;
        assert!(finding(&gaps).is_none());
        assert!(
            gaps["errors"]
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e["details"]["kind"] == "rolebindings"),
            "{gaps}"
        );
        let plan = project(&cluster, "outside", "adopt").await;
        assert!(grant(&plan).is_none());
        assert_eq!(plan["warnings"][0]["type"], "builderRoleUnknown");
        assert_eq!(
            send(&router, "POST", PLAN, None).await.0,
            StatusCode::FORBIDDEN
        );
        cluster.update(|s| s.dynamic.clear());
        let (_, gaps) = send(&router, "GET", GAPS, None).await;
        assert!(
            gaps["errors"]
                .as_array()
                .unwrap()
                .iter()
                .all(|e| e["details"]["kind"] != "rolebindings")
        );
    }
}
