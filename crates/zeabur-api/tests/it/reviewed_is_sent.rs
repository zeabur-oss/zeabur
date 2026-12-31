//! What a person reviews is what their apply sends, for each kind of action, and a value that
//! someone else changes after the review stays.
//!
//! kube-apiserver's own answers to these writes, a conflict of a server-side apply or a failed
//! `test`, are in `crates/zeabur-kube/tests/contract`.

#[cfg(test)]
mod tests {
    use axum::Router;
    use axum::http::StatusCode;
    use serde_json::{Value, json};
    use zeabur_graph::manifest::clean;
    use zeabur_kube::memory::MemoryCluster;
    use zeabur_kube::{Cluster as _, ClusterExt as _, ObjectTarget, WriteBody, WriteRequest};
    use zeabur_plan::Write;

    use crate::common::{apply_body, send};
    use crate::support::{TestApi, planned_and_applied, resume_of};
    use crate::{
        backups, connected_apps, database_restores, maintenance, members, notifications, releases,
        s3_destinations, templates, volume_restores, writes,
    };

    fn app(cluster: &MemoryCluster) -> Router {
        TestApi::new(cluster)
            .with_settings(templates::tests::settings())
            .router()
    }

    fn target(api_version: &str, kind: &str, plural: &str, name: &str) -> ObjectTarget {
        ObjectTarget {
            api_version: api_version.to_owned(),
            kind: kind.to_owned(),
            plural: plural.to_owned(),
            namespace: "shop".to_owned(),
            name: name.to_owned(),
        }
    }

    fn deployment(name: &str) -> ObjectTarget {
        target("apps/v1", "Deployment", "deployments", name)
    }

    fn secret(name: &str) -> ObjectTarget {
        target("v1", "Secret", "secrets", name)
    }

    /// The object at `target`, as the YAML view shows it.
    async fn stored(cluster: &MemoryCluster, target: &ObjectTarget) -> Option<Value> {
        cluster
            .find_object(&target.resource(), target.namespace(), &target.name)
            .await
            .unwrap()
            .map(|object| clean(&serde_json::to_value(object).unwrap()))
    }

    /// `body` as JSON: the verb, the field manager, whether it is forced, the preconditions and the
    /// fields. The values the apply fills in are left out.
    fn comparable(body: &WriteBody) -> Value {
        let (verb, manager, force, mut sent) = match body {
            WriteBody::Create(object) => ("create", "zeabur", false, object.clone()),
            WriteBody::CreateAs {
                field_manager,
                object,
            } => ("createAs", *field_manager, false, object.clone()),
            WriteBody::JsonPatch(operations) => ("patch", "zeabur", false, json!(operations)),
            WriteBody::MergePatch(object) => ("mergePatch", "zeabur", false, object.clone()),
            WriteBody::Apply(object) => ("apply", "zeabur", false, object.clone()),
            WriteBody::ApplyAs {
                field_manager,
                object,
                force,
            } => ("apply", *field_manager, *force, object.clone()),
            WriteBody::EphemeralContainers(operations) => {
                ("ephemeralContainers", "zeabur", false, json!(operations))
            }
            WriteBody::Delete(preconditions) => (
                "delete",
                "",
                preconditions.foreground,
                json!([
                    preconditions.uid,
                    preconditions.resource_version,
                    preconditions.grace_period_seconds
                ]),
            ),
        };
        if let Some(values) = sent.get_mut("stringData").and_then(Value::as_object_mut) {
            values.values_mut().for_each(|value| *value = Value::Null);
        }
        if let Some(hash) = sent.pointer_mut("/spec/secretHash") {
            *hash = Value::Null;
        }
        for operation in sent.as_array_mut().into_iter().flatten() {
            if operation["path"] == "/spec/secretHash" {
                operation["value"] = Value::Null;
            }
        }
        json!({"verb": verb, "manager": manager, "force": force, "body": sent})
    }

    /// Plans `request` and applies the plan. Each write that was sent is a write of the review, and
    /// was tried by it. Each object is then as the review showed it.
    async fn assert_reviewed_is_sent(case: &str, cluster: &MemoryCluster, request: Value) {
        let app = app(cluster);
        cluster.update(|s| {
            s.tried.clear();
            s.writes.clear();
        });
        let (status, planned) =
            send(&app, "POST", "/api/v1/projects/shop/plan", Some(&request)).await;
        assert_eq!(status, StatusCode::OK, "{case}: {planned}");
        let tried = cluster.inspect(|s| s.tried.clone()).unwrap();
        let mut body = apply_body(&request["changes"], &planned);
        body["resume"] = request.get("resume").cloned().unwrap_or_else(|| json!([]));
        let (status, applied) =
            send(&app, "POST", "/api/v1/projects/shop/apply", Some(&body)).await;
        assert_eq!(status, StatusCode::OK, "{case}: {applied}");

        // Only the deletion of a service is reviewed again, with what only it uses.
        if case != "deletion of a service" {
            let after = cluster.inspect(|s| s.tried.len());
            assert_eq!(after, Some(tried.len()), "{case}: the apply tries nothing");
        }
        let sent = cluster.inspect(|s| s.writes.clone()).unwrap();
        let objects = planned["objects"].as_array().unwrap();
        assert_eq!(sent.len(), objects.len(), "{case}");
        assert!(!sent.is_empty(), "{case}");
        for (index, (request, object)) in sent.iter().zip(objects).enumerate() {
            let target = &request.target;
            let what = format!("{case}: {} {}", target.kind, target.name);
            assert_eq!(
                object["target"],
                json!({"apiVersion": target.api_version, "kind": target.kind,
                    "plural": target.plural, "name": target.name}),
                "{what}"
            );
            let write: Write = serde_json::from_value(object["write"].clone()).unwrap();
            let sends = comparable(&request.body);
            assert_eq!(sends, comparable(&zeabur_apply::body(&write)), "{what}");
            // The second write of one object only shares the ownership of fields the first wrote.
            if sent
                .iter()
                .take(index)
                .all(|earlier| earlier.target != *target)
            {
                assert!(
                    tried
                        .iter()
                        .any(|t| t.target == *target && comparable(&t.body) == sends),
                    "{what} was not tried in the review"
                );
            }
            assert_eq!(
                stored(cluster, target).await,
                object.get("after").cloned(),
                "{what}"
            );
        }
    }

    /// [`assert_reviewed_is_sent`] for a plan of the cluster: `request` is the field `named` of the
    /// apply.
    async fn assert_reviewed_writes_are_sent(
        case: &str,
        (cluster, app): (&MemoryCluster, &Router),
        base: &str,
        (named, request): (&str, Value),
    ) {
        cluster.update(|s| {
            s.tried.clear();
            s.writes.clear();
        });
        let (status, planned) = send(app, "POST", &format!("{base}/plan"), Some(&request)).await;
        assert_eq!(status, StatusCode::OK, "{case}: {planned}");
        let tried = cluster.inspect(|s| s.tried.clone()).unwrap();
        let body = json!({(named): request, "writes": planned["writes"]});
        let (status, applied) = send(app, "POST", &format!("{base}/apply"), Some(&body)).await;
        assert_eq!(status, StatusCode::OK, "{case}: {applied}");
        let after = cluster.inspect(|s| s.tried.len());
        assert_eq!(after, Some(tried.len()), "{case}: the apply tries nothing");

        let sent = cluster.inspect(|s| s.writes.clone()).unwrap();
        let writes = planned["writes"].as_array().unwrap();
        assert_eq!(sent.len(), writes.len(), "{case}");
        assert!(!sent.is_empty(), "{case}");
        for (index, (request, planned)) in sent.iter().zip(writes).enumerate() {
            let what = format!("{case}: {} {}", request.target.kind, request.target.name);
            assert_eq!(planned["target"]["name"], request.target.name, "{what}");
            let write: Write = serde_json::from_value(planned["write"].clone()).unwrap();
            let sends = comparable(&request.body);
            assert_eq!(sends, comparable(&zeabur_apply::body(&write)), "{what}");
            let was_tried = tried
                .iter()
                .any(|t| t.target == request.target && comparable(&t.body) == sends);
            // kube-apiserver has no Namespace to try it in before an earlier write makes one.
            let waits = sent.iter().take(index).any(|earlier| {
                earlier.target.kind == "Namespace"
                    && earlier.target.name == request.target.namespace
            });
            assert_eq!(was_tried, !waits, "{what}");
        }
    }

    fn web() -> Value {
        json!({"kind": "Deployment", "name": "web"})
    }

    fn apps(resource: &str) -> Value {
        json!({"group": "apps", "version": "v1", "resource": resource})
    }

    #[tokio::test]
    async fn an_apply_sends_what_the_review_showed() {
        for (case, changes) in [
            (
                "edit of a service",
                json!([{"op": "env", "workload": web(),
                    "changes": [{"op": "set", "name": "MODE", "value": "maintenance"}]}]),
            ),
            (
                "edit of a Secret",
                json!([{"op": "data", "kind": "Secret", "name": "web-secret",
                    "changes": [{"op": "set", "key": "user", "value": "root"},
                                {"op": "remove", "key": "password"}]}]),
            ),
            (
                "restart of a service",
                json!([{"op": "restart", "workload": web()}]),
            ),
            (
                "rollback of a service",
                json!([{"op": "rollback", "workload": web(), "revision": 1}]),
            ),
            (
                "new object",
                json!([{"op": "create",
                    "yaml": "apiVersion: v1\nkind: ConfigMap\nmetadata: {name: new}\ndata: {a: b}"}]),
            ),
            (
                "deletion of a service",
                json!([{"op": "delete", "resource": apps("deployments"), "name": "web",
                    "owned": true}]),
            ),
        ] {
            let request = json!({"changes": changes});
            assert_reviewed_is_sent(case, &releases::tests::cluster(), request).await;
        }

        let cluster = s3_destinations::tests::cluster();
        s3_destinations::tests::register(&app(&cluster)).await;
        for case in ["new Secret with copied keys", "keys copied into a Secret"] {
            let copy = s3_destinations::tests::copy("backups");
            assert_reviewed_is_sent(case, &cluster, copy).await;
        }

        let cluster = writes::tests::cluster();
        writes::tests::with_postgres(&cluster);
        let databases = json!({"group": "postgresql.cnpg.io", "version": "v1",
            "resource": "clusters"});
        for (case, op) in [
            ("restart of a database", "restartRoot"),
            ("deletion of a database", "delete"),
        ] {
            let request = json!({"changes": [{"op": op, "resource": databases, "name": "pg"}]});
            assert_reviewed_is_sent(case, &cluster, request).await;
        }
    }

    #[tokio::test]
    async fn a_template_sends_what_the_review_showed() {
        let cluster = templates::tests::cluster();
        templates::tests::serve_cloudnative_pg(&cluster);
        let mut restore = templates::tests::next_release(2);
        restore["changes"][0]["restoreRevision"] = json!(1);
        for (case, request) in [
            ("install", templates::tests::recording()),
            ("upgrade", templates::tests::next_release(1)),
            ("restore of a release", restore),
        ] {
            assert_reviewed_is_sent(case, &cluster, request).await;
        }
    }

    #[tokio::test]
    async fn a_plan_of_the_cluster_sends_what_the_review_showed() {
        let cluster = maintenance::tests::cluster();
        let on = (&cluster, &app(&cluster));
        let base = "/api/v1/cluster/nodes/vps-3/maintenance";
        for action in ["cordon", "uncordon", "remove"] {
            let request = ("request", json!({"action": action}));
            assert_reviewed_writes_are_sent(action, on, base, request).await;
        }

        let cluster = s3_destinations::tests::cluster();
        let on = (&cluster, &app(&cluster));
        let base = "/api/v1/cluster/s3-destinations";
        for (case, request) in [
            ("new destination", s3_destinations::tests::destination()),
            ("destination again", s3_destinations::tests::destination()),
            ("destination removed", json!({"op": "remove", "name": "r2"})),
        ] {
            assert_reviewed_writes_are_sent(case, on, base, ("request", request)).await;
        }

        let cluster = notifications::tests::alerting();
        let on = (&cluster, &app(&cluster));
        let base = "/api/v1/projects/shop/notifications";
        for (case, request) in [
            ("new channel", notifications::tests::add()),
            ("channel removed", json!({"op": "remove", "name": "ops"})),
        ] {
            assert_reviewed_writes_are_sent(case, on, base, ("request", request)).await;
        }

        let schedule = backups::tests::schedule();
        let cluster = backups::tests::velero(vec![backups::tests::location(), schedule]);
        let on = (&cluster, &app(&cluster));
        let pause = ("request", json!({"op": "pause", "paused": true}));
        assert_reviewed_writes_are_sent("pause", on, "/api/v1/cluster/backups", pause).await;
    }

    #[tokio::test]
    async fn a_change_of_a_member_or_an_app_sends_what_the_review_showed() {
        let base = "/api/v1/members";
        let cluster = members::tests::signed_in("zeabur:ada");
        let app = TestApi::new(&cluster)
            .with_settings(members::tests::settings())
            .router();
        for (case, change) in [
            (
                "access",
                json!({"op": "access", "username": "bob", "admin": true}),
            ),
            ("removal", json!({"op": "remove", "username": "bob"})),
        ] {
            assert_reviewed_writes_are_sent(case, (&cluster, &app), base, ("change", change)).await;
        }

        let cluster = connected_apps::tests::cluster_of(vec![connected_apps::tests::grafana()]);
        let app = connected_apps::tests::app(&cluster);
        for (case, change) in [
            ("new app", connected_apps::tests::connect("Wiki")),
            (
                "new secret",
                json!({"op": "replaceAppSecret", "clientId": "grafana-8f3a1c2b"}),
            ),
        ] {
            assert_reviewed_writes_are_sent(case, (&cluster, &app), base, ("change", change)).await;
        }
    }

    /// The review of what is left leaves out what the stopped apply made.
    #[tokio::test]
    async fn what_is_left_of_an_install_sends_what_its_review_showed() {
        let cluster = templates::tests::cluster();
        templates::tests::serve_cloudnative_pg(&cluster);
        let app = app(&cluster);
        let mut request = templates::tests::recording();
        let (status, planned) =
            send(&app, "POST", "/api/v1/projects/shop/plan", Some(&request)).await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        templates::tests::refuse_writes_of(&cluster, "Deployment/miniflux");
        let body = apply_body(&request["changes"], &planned);
        let (_, problem) = send(&app, "POST", "/api/v1/projects/shop/apply", Some(&body)).await;
        assert!(problem["applied"].is_array(), "{problem}");
        cluster.update(|s| s.write_refusals.clear());
        request["resume"] = json!(resume_of(&planned, &problem, &[]));
        assert_reviewed_is_sent("what is left", &cluster, request).await;
    }

    #[tokio::test]
    async fn a_restore_sends_what_the_review_showed() {
        let database = database_restores::tests::postgresql(true);
        let (status, draft) = database_restores::tests::draft(
            &database,
            "postgresql/pg",
            database_restores::tests::backup("pg-1"),
            "copy",
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{draft}");
        assert_reviewed_is_sent("database", &database, json!({"changes": draft["changes"]})).await;

        let disk = volume_restores::tests::with_snapshot();
        let form = json!({"snapshot": "aaaaaaaa1111",
            "into": {"type": "newClaim", "name": "data-copy"}});
        let (status, draft) = volume_restores::tests::draft(&disk, &form).await;
        assert_eq!(status, StatusCode::OK, "{draft}");
        assert_reviewed_is_sent("disk", &disk, json!({"changes": draft["changes"]})).await;
    }

    /// Someone else's write between the review and the apply, and what comes of it.
    struct Between {
        case: &'static str,
        changes: Value,
        target: ObjectTarget,
        body: WriteBody,
        /// Where the other person's value is in the object, and the value.
        value: (&'static str, Value),
        apply: StatusCode,
    }

    /// Reviews the changes, makes the other person's write, then applies the review.
    async fn assert_the_other_value_stays(cluster: &MemoryCluster, between: Between) {
        let Between {
            case,
            changes,
            target,
            body,
            value: (at, value),
            apply,
        } = between;
        let app = app(cluster);
        let (status, planned) = send(
            &app,
            "POST",
            "/api/v1/projects/shop/plan",
            Some(&json!({"changes": changes})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{case}: {planned}");
        cluster
            .write(&WriteRequest {
                target: target.clone(),
                body,
                dry_run: false,
            })
            .await
            .unwrap();
        let before = cluster.inspect(|s| s.writes.len()).unwrap();
        let (status, applied) = send(
            &app,
            "POST",
            "/api/v1/projects/shop/apply",
            Some(&apply_body(&changes, &planned)),
        )
        .await;
        assert_eq!(status, apply, "{case}: {applied}");
        let written = cluster.inspect(|s| s.writes.len()).unwrap() - before;
        let said = applied["applied"].as_array().map_or(0, Vec::len);
        assert_eq!(written, said, "{case}: {applied}");
        let object = stored(cluster, &target).await.unwrap();
        assert_eq!(object.pointer(at), Some(&value), "{case}: {object}");
    }

    fn sets(path: &str, value: &Value) -> WriteBody {
        WriteBody::JsonPatch(
            serde_json::from_value(json!([{"op": "add", "path": path, "value": value}])).unwrap(),
        )
    }

    /// kube-apiserver raises the `generation` only for a change of the spec. A label that changes
    /// after the review lets the apply go on. Another field of the spec does not.
    #[tokio::test]
    async fn a_value_changed_after_the_review_of_an_edit_stays() {
        let team = || ("/metadata/labels", json!({"team": "core"}), StatusCode::OK);
        let replicas = || ("/spec/replicas", json!(5), StatusCode::CONFLICT);
        let name = "/metadata/annotations/zeabur.com~1display-name";
        let scale = json!([{"op": "scale", "workload": web(), "replicas": 3}]);
        let restart = json!([{"op": "restart", "workload": web()}]);
        let rename = json!([writes::tests::rename("web", "Shop")]);
        let delete = json!([{"op": "delete", "resource": apps("deployments"), "name": "web"}]);
        for (case, changes, (at, value, apply)) in [
            ("edit, other field", scale.clone(), team()),
            ("edit, same field", scale, replicas()),
            ("restart, other field", restart.clone(), team()),
            ("restart, another field of the spec", restart, replicas()),
            (
                "name, same field",
                rename.clone(),
                (name, json!("Store"), StatusCode::CONFLICT),
            ),
            (
                "first name, same field",
                rename,
                (name, json!("Store"), StatusCode::CONFLICT),
            ),
            ("deletion", delete, replicas()),
        ] {
            let cluster = releases::tests::cluster();
            cluster.update(|s| {
                let web = &mut s.objects.get_mut("shop").unwrap().deployments[0].metadata;
                web.generation = Some(3);
                let annotations = web.annotations.get_or_insert_default();
                annotations.insert("note".to_owned(), "a".to_owned());
                if case != "first name, same field" {
                    annotations.insert("zeabur.com/display-name".to_owned(), "Web".to_owned());
                }
            });
            let between = Between {
                case,
                changes,
                target: deployment("web"),
                body: sets(at, &value),
                value: (at, value),
                apply,
            };
            assert_the_other_value_stays(&cluster, between).await;
        }
    }

    /// The review shows no value of the Secret, so it can't tell which key the other person
    /// changed.
    #[tokio::test]
    async fn a_key_changed_after_the_review_of_a_copy_stays() {
        let cluster = s3_destinations::tests::cluster();
        let app = app(&cluster);
        s3_destinations::tests::register(&app).await;
        let copy = || s3_destinations::tests::copy("backups")["changes"].take();
        planned_and_applied(&app, "shop", copy()).await;
        let source = "/metadata/labels/zeabur.com~1s3-destination";
        let between = Between {
            case: "copied keys",
            changes: copy(),
            target: secret("backups"),
            body: WriteBody::MergePatch(json!({
                "metadata": {"labels": {"zeabur.com/s3-destination": "mine"}},
                "stringData": {"ACCESS_KEY_ID": "mine"}
            })),
            value: (source, json!("mine")),
            apply: StatusCode::CONFLICT,
        };
        assert_the_other_value_stays(&cluster, between).await;
        let key = cluster
            .inspect(|s| s.secret_values["shop/backups"]["ACCESS_KEY_ID"].clone())
            .unwrap();
        assert_eq!(key, b"mine");
    }

    #[tokio::test]
    async fn a_value_changed_after_the_review_of_an_upgrade_stays() {
        let replicas = |count: u32| WriteBody::ApplyAs {
            field_manager: "kubectl",
            object: json!({"apiVersion": "apps/v1", "kind": "Deployment",
                "metadata": {"name": "miniflux", "namespace": "shop"},
                "spec": {"replicas": count}}),
            force: true,
        };
        let miniflux = || deployment("miniflux");
        let label = "templates.zeabur.com/template";
        for (case, take, target, body, value, apply) in [
            (
                "field the template leaves out",
                &[][..],
                miniflux(),
                sets("/metadata/labels/team", &json!("core")),
                ("/metadata/labels/team", json!("core")),
                StatusCode::OK,
            ),
            (
                "field that stays the person's",
                &[],
                miniflux(),
                replicas(5),
                ("/spec/replicas", json!(5)),
                StatusCode::OK,
            ),
            (
                "field the upgrade takes over",
                &[".spec.replicas"],
                miniflux(),
                replicas(5),
                ("/spec/replicas", json!(5)),
                StatusCode::CONFLICT,
            ),
            (
                "label of the generated Secret",
                &[],
                secret("miniflux-secrets"),
                WriteBody::MergePatch(json!({"metadata": {"labels": {(label): "mine"}}})),
                (
                    "/metadata/labels/templates.zeabur.com~1template",
                    json!("mine"),
                ),
                StatusCode::CONFLICT,
            ),
        ] {
            let cluster = templates::tests::cluster();
            templates::tests::serve_cloudnative_pg(&cluster);
            let mut install = templates::tests::miniflux();
            planned_and_applied(&app(&cluster), "shop", install["changes"].take()).await;
            cluster
                .write(&WriteRequest {
                    target: miniflux(),
                    body: replicas(3),
                    dry_run: false,
                })
                .await
                .unwrap();
            let between = Between {
                case,
                changes: templates::tests::upgrade(take)["changes"].take(),
                target,
                body,
                value,
                apply,
            };
            assert_the_other_value_stays(&cluster, between).await;
        }
    }
}
