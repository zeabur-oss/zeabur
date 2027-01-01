//! An apply that stopped halfway goes on with the writes of the review that are left.

#[cfg(test)]
mod tests {
    use axum::Router;
    use axum::http::StatusCode;
    use serde_json::{Value, json};
    use zeabur_kube::k8s_openapi::api::apps::v1::Deployment;
    use zeabur_kube::k8s_openapi::api::core::v1::EnvVar;
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::recording::Recording;
    use zeabur_kube::{Cluster, ClusterExt as _, ObjectTarget, ServedResource, WriteBody};
    use zeabur_plan::Write;

    use crate::common::{apply_body, send};
    use crate::reviewed_is_sent::tests::comparable;
    use crate::support::{TestApi, planned_and_applied};
    use crate::{deploy_from_git, namespace, object_storage, templates, uptime, writes};

    fn app<C: Cluster + Clone + 'static>(cluster: &C) -> Router {
        let mut settings = templates::tests::settings();
        settings.builds.registry = Some("zot.zot.svc:5000".to_owned());
        TestApi::new(cluster).with_settings(settings).router()
    }

    async fn plan(cluster: &MemoryCluster, project: &str, changes: &Value) -> Value {
        let path = format!("/api/v1/projects/{project}/plan");
        let request = json!({"changes": changes});
        let (status, planned) = send(&app(cluster), "POST", &path, Some(&request)).await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        planned
    }

    async fn apply<C: Cluster + Clone + 'static>(
        cluster: &C,
        project: &str,
        body: &Value,
    ) -> (StatusCode, Value) {
        let path = format!("/api/v1/projects/{project}/apply");
        send(&app(cluster), "POST", &path, Some(body)).await
    }

    /// `body` with what an apply that answered `problem` made.
    fn rest(body: &Value, problem: &Value) -> Value {
        let mut rest = body.clone();
        rest["done"] = problem.get("applied").cloned().unwrap_or(json!([]));
        rest["lost"] = json!(problem["unknown"].is_object());
        rest
    }

    /// `kind/name` of each object written, in order.
    fn written(cluster: &MemoryCluster) -> Vec<String> {
        let name = |t: &ObjectTarget| format!("{}/{}", t.resource.kind, t.name);
        cluster
            .inspect(|s| s.writes.iter().map(|w| name(&w.target)).collect())
            .unwrap()
    }

    struct Case {
        name: &'static str,
        project: &'static str,
        cluster: fn() -> MemoryCluster,
        changes: Value,
        /// What becomes of the request to apply before it is sent.
        body: fn(Value) -> Value,
    }

    fn case(name: &'static str, cluster: fn() -> MemoryCluster, changes: Value) -> Case {
        Case {
            name,
            project: "shop",
            cluster,
            changes,
            body: |body| body,
        }
    }

    fn config_maps(names: &[&str]) -> Value {
        names
            .iter()
            .map(|name| {
                json!({"op": "create", "object": {"apiVersion": "v1", "kind": "ConfigMap",
                    "metadata": {"name": name}, "data": {"a": "b"}}})
            })
            .collect()
    }

    /// The second object is owned by the first, whose `uid` only its creation gives.
    fn owned_by_the_first(mut body: Value) -> Value {
        body["writes"][1]["write"]["body"]["metadata"]["ownerReferences"] =
            json!([{"apiVersion": "v1", "kind": "ConfigMap", "name": "first", "uid": ""}]);
        body["writes"][1]["fills"] = json!([{"type": "ownerUid"}]);
        body
    }

    fn with_catalog() -> MemoryCluster {
        let cluster = templates::tests::cluster();
        templates::tests::serve_cloudnative_pg(&cluster);
        cluster
    }

    fn with_flags() -> MemoryCluster {
        let cluster = writes::tests::cluster();
        writes::tests::with_flags(&cluster);
        cluster.update(|s| {
            s.served.push(ServedResource::readable(
                "gateway.networking.k8s.io",
                "v1",
                "httproutes",
                "HTTPRoute",
                true,
            ));
            let objects = s.objects.get_mut("shop").unwrap();
            objects.services = vec![service("web")];
            objects.http_routes = vec![route(&["web"])];
        });
        cluster
    }

    fn with_task() -> MemoryCluster {
        let cluster = writes::tests::cluster();
        cluster.update(|s| {
            let task = json!({"metadata": {"name": "backup", "namespace": "shop",
                    "uid": "u-backup", "resourceVersion": "4"},
                "spec": {"schedule": "@daily", "jobTemplate": {"spec": {"template": {"spec": {
                    "restartPolicy": "Never",
                    "containers": [{"name": "backup", "image": "backup:1"}]}}}}}});
            let objects = s.objects.get_mut("shop").unwrap();
            objects.cron_jobs = vec![serde_json::from_value(task).unwrap()];
        });
        cluster
    }

    fn service<T: serde::de::DeserializeOwned>(name: &str) -> T {
        serde_json::from_value(json!({"metadata": {"name": name, "namespace": "shop",
                "uid": format!("u-{name}-service"), "resourceVersion": "7"},
            "spec": {"selector": {"app": name}, "ports": [{"port": 80}]}}))
        .unwrap()
    }

    fn route<T: serde::de::DeserializeOwned>(services: &[&str]) -> T {
        let backends: Vec<Value> = services
            .iter()
            .map(|name| json!({"name": name, "port": 80}))
            .collect();
        serde_json::from_value(json!({
            "apiVersion": "gateway.networking.k8s.io/v1", "kind": "HTTPRoute",
            "metadata": {"name": "site", "namespace": "shop", "uid": "u-site",
                "resourceVersion": "5"},
            "spec": {"hostnames": ["shop.example.test"], "rules": [{"backendRefs": backends}]}
        }))
        .unwrap()
    }

    /// web with its Service, its route and flags, the ConfigMap only it reads.
    fn delete_web() -> Value {
        json!([{"op": "delete", "name": "web", "owned": true,
            "resource": {"group": "apps", "version": "v1", "resource": "deployments"},
            "with": [{"kind": "ConfigMap", "name": "flags"}, {"kind": "Service", "name": "web"},
                {"kind": "HTTPRoute", "name": "site"}]}])
    }

    /// Checks that `cluster` got the writes of `body`, each as the person reviewed it. A `uid` that
    /// the review leaves to the apply is that of the object in the cluster.
    async fn assert_reviewed_was_sent(what: &str, cluster: &MemoryCluster, body: &Value) {
        let sent = cluster.inspect(|s| s.writes.clone()).unwrap();
        let reviewed = body["writes"].as_array().unwrap();
        for (index, (request, reviewed)) in sent.iter().zip(reviewed).enumerate() {
            let what = format!("{what}, write {index}");
            let target = &request.target;
            assert_eq!(
                reviewed["target"],
                json!({"apiVersion": target.resource.api_version(), "kind": target.resource.kind,
                    "plural": target.resource.resource, "name": target.name}),
                "{what}"
            );
            let write: Write = serde_json::from_value(reviewed["write"].clone()).unwrap();
            let mut expected = comparable(&zeabur_apply::body(&write));
            let mut sends = comparable(&request.body);
            for path in ["/body/metadata/uid", "/body/metadata/ownerReferences/0/uid"] {
                let left_open = expected.pointer(path).is_none_or(|uid| uid == "");
                let Some(uid) = sends.pointer_mut(path).filter(|_| left_open) else {
                    continue;
                };
                let owner = &reviewed["write"]["body"]["metadata"]["ownerReferences"][0]["name"];
                let named = sent.iter().map(|r| &r.target).find(|t| {
                    if path.contains("owner") {
                        t.name == *owner
                    } else {
                        *t == target
                    }
                });
                let named = named.unwrap();
                let found = cluster
                    .find_object(&named.resource, named.namespace(), &named.name)
                    .await
                    .unwrap()
                    .unwrap();
                assert_eq!(json!(found.metadata.uid), *uid, "{what}");
                let empty = expected.pointer(path).cloned();
                *uid = empty.unwrap_or(Value::Null);
            }
            strip_nulls(&mut sends);
            strip_nulls(&mut expected);
            assert_eq!(sends, expected, "{what}");
        }
        assert_eq!(sent.len(), reviewed.len(), "{what}");
    }

    /// Takes a `metadata.uid` that was made `null` out.
    fn strip_nulls(sent: &mut Value) {
        if let Some(metadata) = sent
            .pointer_mut("/body/metadata")
            .and_then(Value::as_object_mut)
        {
            metadata.retain(|_, value| !value.is_null());
        }
    }

    /// Given an apply that stops after any number of its writes, when the same plan is sent with
    /// what was made, then the cluster has got each reviewed write once and in order.
    #[tokio::test]
    async fn the_rest_of_an_apply_is_what_was_reviewed() {
        let mut install = templates::tests::recording();
        install["changes"][0]["displayName"] = json!("News");
        let cases = [
            case("install", with_catalog, install["changes"].take()),
            Case {
                project: "my-app",
                ..case(
                    "new project",
                    namespace::tests::cluster_with_platform,
                    json!([{"op": "createProject", "displayName": "My app"}]),
                )
            },
            Case {
                body: owned_by_the_first,
                ..case(
                    "owned object",
                    writes::tests::cluster,
                    config_maps(&["first", "second", "third"]),
                )
            },
            case(
                "renamed domain",
                || {
                    uptime::tests::checked_shop(vec![uptime::tests::ingress(
                        "web",
                        &["shop.example.com"],
                    )])
                },
                json!([{"op": "renameDomain", "from": "shop.example.com",
                    "to": "store.example.com", "route": {"kind": "Ingress", "name": "web"}}]),
            ),
            case(
                "run of a task",
                with_task,
                json!([{"op": "runTask", "cronJob": "backup"}]),
            ),
            case(
                "build",
                deploy_from_git::tests::with_two_builds,
                json!([{"op": "chooseBuild", "workload": {"kind": "Deployment", "name": "site"},
                        "container": "site", "build": "nightly"},
                    {"op": "rebuild", "build": "nightly"}]),
            ),
            case(
                "build options",
                deploy_from_git::tests::with_build_variables,
                json!([{"op": "buildOptions", "build": "site", "env": [
                    {"op": "set", "name": "A", "value": "n3w"}, {"op": "remove", "name": "B"}]}]),
            ),
            case("deletion of a service", with_flags, delete_web()),
            // The database and its disk are both among the writes that are left.
            case(
                "deletion of a service and a database",
                || {
                    let cluster = writes::tests::cluster();
                    writes::tests::with_mongodb(&cluster, &json!([]));
                    cluster
                },
                json!([
                    {"op": "delete", "name": "web",
                        "resource": {"group": "apps", "version": "v1", "resource": "deployments"}},
                    {"op": "delete", "name": "mongo", "owned": true,
                        "resource": {"group": "psmdb.percona.com", "version": "v1",
                            "resource": "perconaservermongodbs"}}]),
            ),
        ];
        for case in cases {
            stop_after_every_write(&case, async || (case.cluster)()).await;
        }
    }

    /// The person confirmed that services lose the store, so their use of it stops nothing.
    #[tokio::test]
    async fn the_rest_of_the_deletion_of_a_store_in_use_is_what_was_reviewed() {
        let case = Case {
            project: "lab",
            ..case(
                "deletion of a store",
                object_storage::tests::store,
                object_storage::tests::planned("seaweeds", "files"),
            )
        };
        stop_after_every_write(&case, object_storage::tests::in_use).await;
    }

    async fn stop_after_every_write(case: &Case, in_cluster: impl AsyncFn() -> MemoryCluster) {
        let mut stop = 0;
        loop {
            let what = format!("{}, stopped after {stop}", case.name);
            let cluster = in_cluster().await;
            cluster.update(|s| s.writes.clear());
            let planned = plan(&cluster, case.project, &case.changes).await;
            let body = (case.body)(apply_body(&case.changes, &planned));
            let stopping = Recording::new(cluster.clone()).stopping_after(stop);
            let (status, problem) = apply(&stopping, case.project, &body).await;
            if stop == body["writes"].as_array().unwrap().len() {
                assert_eq!(status, StatusCode::OK, "{what}: {problem}");
                break;
            }
            assert_eq!(problem["failed"]["step"], stop, "{what}: {problem}");

            let rest = rest(&body, &problem);
            let (status, applied) = apply(&cluster, case.project, &rest).await;
            assert_eq!(status, StatusCode::OK, "{what}: {applied}");
            let targets = |list: &Value| -> Vec<Value> {
                let list = list.as_array().unwrap();
                list.iter().map(|o| o["target"].clone()).collect()
            };
            assert_eq!(
                targets(&applied["applied"]),
                targets(&body["writes"]),
                "{what}"
            );
            assert_reviewed_was_sent(&what, &cluster, &body).await;
            stop += 1;
        }
    }

    /// Given an apply that stops twice, then the second stop says all that was made.
    #[tokio::test]
    async fn an_apply_can_stop_again() {
        let cluster = writes::tests::cluster();
        let changes = config_maps(&["first", "second", "third"]);
        let body = apply_body(&changes, &plan(&cluster, "shop", &changes).await);
        let stopping = Recording::new(cluster.clone()).stopping_after(1);
        let (_, problem) = apply(&stopping, "shop", &body).await;
        let stopping = Recording::new(cluster.clone()).stopping_after(1);
        let (_, problem) = apply(&stopping, "shop", &rest(&body, &problem)).await;
        assert_eq!(problem["failed"]["step"], 2, "{problem}");
        assert_eq!(problem["applied"][0]["name"], "first", "{problem}");
        assert_eq!(problem["applied"][1]["name"], "second", "{problem}");
        apply(&cluster, "shop", &rest(&body, &problem)).await;
        assert_eq!(
            written(&cluster),
            ["ConfigMap/first", "ConfigMap/second", "ConfigMap/third"]
        );
    }

    fn scale(name: &str) -> Value {
        json!({"op": "scale", "workload": {"kind": "Deployment", "name": name}, "replicas": 3})
    }

    fn then_last(change: &Value) -> Value {
        json!([change, config_maps(&["last"])[0]])
    }

    fn web(s: &mut State) -> &mut Deployment {
        &mut s.objects.get_mut("shop").unwrap().deployments[0]
    }

    fn variables(service: &mut Deployment) -> &mut Vec<EnvVar> {
        let template = &mut service.spec.as_mut().unwrap().template;
        let container = &mut template.spec.as_mut().unwrap().containers[0];
        container.env.get_or_insert_default()
    }

    fn variable(name: &str, value: &str) -> EnvVar {
        EnvVar {
            name: name.to_owned(),
            value: Some(value.to_owned()),
            ..EnvVar::default()
        }
    }

    /// The variable is there, but in another container than the one reviewed.
    fn another_container_has_it(s: &mut State) {
        let web = web(s);
        variables(web).push(variable("MODE", "maintenance"));
        let template = &mut web.spec.as_mut().unwrap().template;
        template.spec.as_mut().unwrap().containers[0].name = "sidecar".to_owned();
        web.metadata.generation = Some(9);
        web.metadata.resource_version = Some("99".to_owned());
    }

    /// Given a write whose answer was lost, when the rest is sent, then one read of the object
    /// says whether the write is made. Someone who can't be told gets the question back.
    #[tokio::test]
    async fn a_lost_answer_is_settled_by_the_object() {
        #[derive(Debug, PartialEq)]
        enum Then {
            GoesOn,
            SendsAgain,
            Asks,
        }
        let delete_flags = then_last(&json!(
            {"op": "delete", "name": "flags",
                "resource": {"group": "", "version": "v1", "resource": "configmaps"}}));
        let edit = then_last(&scale("web"));
        let add = then_last(&json!(
            {"op": "env", "workload": {"kind": "Deployment", "name": "web"},
                "changes": [{"op": "set", "name": "MODE", "value": "maintenance"}]}));
        let removal = then_last(&json!(
            {"op": "env", "workload": {"kind": "Deployment", "name": "web"},
                "changes": [{"op": "remove", "name": "OLD"}]}));
        let create = config_maps(&["first", "last"]);
        let changed: fn(&mut State) = |s| {
            let web = web(s);
            web.spec.as_mut().unwrap().replicas = Some(7);
            web.metadata.generation = Some(9);
            web.metadata.resource_version = Some("99".to_owned());
        };
        let nothing: fn(&mut State) = |_| {};
        let first_variable_gone: fn(&mut State) = |s| {
            let web = web(s);
            variables(web).remove(0);
            web.metadata.generation = Some(9);
            web.metadata.resource_version = Some("99".to_owned());
        };
        let command = then_last(&json!(
            {"op": "startCommand", "workload": {"kind": "Deployment", "name": "web"},
                "set": {"type": "shell", "line": "exec web"}}));
        let another_object: fn(&mut State) =
            |s| web(s).metadata.uid = Some("u-web-again".to_owned());
        let another_container: fn(&mut State) = |s| {
            let web = web(s);
            let template = &mut web.spec.as_mut().unwrap().template;
            template.spec.as_mut().unwrap().containers[0].name = "sidecar".to_owned();
        };
        for (name, changes, arrived, meanwhile, then) in [
            ("web", &edit, true, another_object, Then::Asks),
            ("web", &command, true, nothing, Then::GoesOn),
            ("web", &command, true, another_container, Then::Asks),
            ("web", &edit, true, nothing, Then::GoesOn),
            ("web", &edit, false, nothing, Then::SendsAgain),
            ("web", &edit, true, changed, Then::Asks),
            ("web", &add, true, nothing, Then::GoesOn),
            ("web", &add, false, nothing, Then::SendsAgain),
            ("web", &add, false, another_container_has_it, Then::Asks),
            ("web", &removal, true, nothing, Then::Asks),
            ("web", &removal, false, nothing, Then::SendsAgain),
            ("web", &removal, false, first_variable_gone, Then::Asks),
            ("flags", &delete_flags, true, nothing, Then::GoesOn),
            ("flags", &delete_flags, false, nothing, Then::SendsAgain),
            ("first", &create, true, nothing, Then::Asks),
            ("first", &create, false, nothing, Then::SendsAgain),
        ] {
            let what = format!("{name}, arrived: {arrived}, {then:?}");
            let cluster = with_flags();
            cluster.update(|s| {
                let web = web(s);
                *variables(web) = ["KEPT", "OLD"].map(|name| variable(name, "1")).into();
            });
            let body = apply_body(changes, &plan(&cluster, "shop", changes).await);
            let mut rest = if arrived {
                let losing = Recording::new(cluster.clone()).losing_answers_to(name);
                let (_, problem) = apply(&losing, "shop", &body).await;
                assert_eq!(problem["unknown"]["name"], name, "{what}: {problem}");
                rest(&body, &problem)
            } else {
                rest(&body, &json!({"unknown": {}}))
            };
            cluster.update(|s| {
                s.writes.clear();
                meanwhile(s);
            });
            let (status, answer) = apply(&cluster, "shop", &rest).await;
            let sent = written(&cluster);
            if then != Then::Asks {
                assert_eq!(status, StatusCode::OK, "{what}: {answer}");
                assert_eq!(sent.len(), if arrived { 1 } else { 2 }, "{what}: {sent:?}");
                assert_eq!(sent.last().unwrap(), "ConfigMap/last", "{what}");
                continue;
            }
            assert_eq!(status, StatusCode::CONFLICT, "{what}: {answer}");
            assert_eq!(answer["unknown"]["name"], name, "{what}: {answer}");
            assert!(answer["unknown"]["uid"].is_string(), "{what}: {answer}");
            assert_eq!(sent, Vec::<String>::new(), "{what}");

            // The person says that it is made.
            rest["done"] = json!([answer["unknown"]]);
            rest["lost"] = json!(false);
            let (status, answer) = apply(&cluster, "shop", &rest).await;
            assert_eq!(status, StatusCode::OK, "{what}: {answer}");
            assert_eq!(written(&cluster), ["ConfigMap/last"], "{what}");
        }
    }

    /// Given an object that somebody changed after the apply stopped, when the rest is sent, then
    /// Kubernetes refuses the write of it and nothing after it is sent.
    #[tokio::test]
    async fn an_object_changed_in_the_meantime_is_not_overwritten() {
        let cluster = with_flags();
        let image = |name: &str| {
            json!({"op": "image", "workload": {"kind": "Deployment", "name": name},
                "image": "ghcr.io/acme/shop:next"})
        };
        let changes = json!([image("web"), image("worker"), config_maps(&["last"])[0]]);
        let body = apply_body(&changes, &plan(&cluster, "shop", &changes).await);
        let stopping = Recording::new(cluster.clone()).stopping_after(1);
        let (_, problem) = apply(&stopping, "shop", &body).await;
        let first = written(&cluster);
        cluster.update(|s| {
            for d in &mut s.objects.get_mut("shop").unwrap().deployments {
                d.spec.as_mut().unwrap().replicas = Some(7);
                d.metadata.generation = Some(9);
                d.metadata.resource_version = Some("99".to_owned());
            }
        });
        let (status, refused) = apply(&cluster, "shop", &rest(&body, &problem)).await;
        assert_eq!(status, StatusCode::CONFLICT, "{refused}");
        assert_eq!(refused["failed"]["step"], 1, "{refused}");
        assert_eq!(refused["applied"], problem["applied"], "{refused}");
        assert_eq!(written(&cluster), first);

        // Then the person reviews the changes again. The one that is made is left out.
        let again = plan(&cluster, "shop", &changes).await;
        let names: Vec<&Value> = again["objects"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| &o["target"]["name"])
            .collect();
        assert_eq!(names, ["worker", "last"]);
    }

    #[tokio::test]
    async fn what_somebody_deleted_since_is_not_made_again() {
        let cluster = writes::tests::cluster();
        let changes = config_maps(&["first", "second"]);
        let body = apply_body(&changes, &plan(&cluster, "shop", &changes).await);
        let stopping = Recording::new(cluster.clone()).stopping_after(1);
        let (_, problem) = apply(&stopping, "shop", &body).await;
        let first = json!([{"op": "delete", "name": "first",
            "resource": {"group": "", "version": "v1", "resource": "configmaps"}}]);
        planned_and_applied(&app(&cluster), "shop", first).await;
        cluster.update(|s| s.writes.clear());
        let (status, applied) = apply(&cluster, "shop", &rest(&body, &problem)).await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        assert_eq!(written(&cluster), ["ConfigMap/second"]);
    }

    /// A namespace someone made again under the name is not the project the person started.
    #[tokio::test]
    async fn the_rest_of_a_new_project_never_goes_into_another_namespace() {
        let cluster = namespace::tests::cluster_with_platform();
        let changes = json!([{"op": "createProject"}]);
        let body = apply_body(&changes, &plan(&cluster, "my-app", &changes).await);
        let stopping = Recording::new(cluster.clone()).stopping_after(1);
        let (_, problem) = apply(&stopping, "my-app", &body).await;
        cluster.update(|s| {
            for namespace in &mut s.namespaces {
                if namespace.metadata.name.as_deref() == Some("my-app") {
                    namespace.metadata.uid = Some("another".to_owned());
                }
            }
        });
        let (status, refused) = apply(&cluster, "my-app", &rest(&body, &problem)).await;
        assert_eq!(status, StatusCode::CONFLICT, "{refused}");
        assert_eq!(written(&cluster), ["Namespace/my-app"]);
    }

    #[tokio::test]
    async fn finished_writes_of_another_plan_are_refused() {
        let cluster = writes::tests::cluster();
        let changes = config_maps(&["first", "second"]);
        let mut body = apply_body(&changes, &plan(&cluster, "shop", &changes).await);
        body["done"] = json!([{"apiVersion": "v1", "kind": "ConfigMap", "name": "other"}]);
        let (status, refused) = apply(&cluster, "shop", &body).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{refused}");
        assert_eq!(written(&cluster), Vec::<String>::new());
    }

    fn gone(s: &mut State, name: &str) {
        let deployments = &mut s.objects.get_mut("shop").unwrap().deployments;
        deployments.retain(|d| d.metadata.name.as_deref() != Some(name));
    }

    /// The names that the rest of `changes` deletes once its first write is made and `meanwhile`
    /// happened, or the object it is refused for.
    async fn left_deletions(
        cluster: &MemoryCluster,
        changes: &Value,
        meanwhile: impl FnOnce(&mut State),
    ) -> Result<Vec<String>, String> {
        let body = apply_body(changes, &plan(cluster, "shop", changes).await);
        let stopping = Recording::new(cluster.clone()).stopping_after(1);
        let (_, problem) = apply(&stopping, "shop", &body).await;
        assert_eq!(problem["failed"]["step"], 1, "{problem}");
        cluster.update(|s| {
            s.writes.clear();
            meanwhile(s);
        });
        let (status, answer) = apply(cluster, "shop", &rest(&body, &problem)).await;
        let deleted = written(cluster);
        if status == StatusCode::OK {
            let only_deletes = |s: &State| {
                let mut writes = s.writes.iter();
                writes.all(|w| matches!(w.body, WriteBody::Delete(_)))
            };
            assert!(cluster.inspect(only_deletes).unwrap());
            return Ok(deleted);
        }
        assert_eq!(status, StatusCode::CONFLICT, "{answer}");
        assert_eq!(deleted, Vec::<String>::new(), "{answer}");
        assert_eq!(answer["failed"]["dryRun"], true, "{answer}");
        assert_eq!(answer["applied"], problem["applied"], "{answer}");
        Err(answer["failed"]["object"]["name"]
            .as_str()
            .unwrap()
            .to_owned())
    }

    /// Given a service that is gone and what only it used still there, when the rest is sent, then
    /// nothing is deleted once something else uses one of those objects.
    #[tokio::test]
    async fn what_a_deleted_service_used_goes_only_while_nothing_else_uses_it() {
        let deleted = left_deletions(&with_flags(), &delete_web(), |_| {}).await;
        assert_eq!(deleted.unwrap().len(), 3);

        let refused = left_deletions(&with_flags(), &delete_web(), |s| {
            let deployments = &mut s.objects.get_mut("shop").unwrap().deployments;
            deployments.iter_mut().for_each(writes::tests::reads_flags);
        })
        .await;
        assert_eq!(refused, Err("flags".to_owned()));

        let refused = left_deletions(&with_flags(), &delete_web(), |s| {
            let objects = s.objects.get_mut("shop").unwrap();
            objects.services.push(service("worker"));
            objects.http_routes = vec![route(&["web", "worker"])];
        })
        .await;
        assert_eq!(refused, Err("site".to_owned()));
    }

    /// Given web gone with a pod of it still there, then flags goes while the pod's ReplicaSet
    /// leads to web, and stays when that can't be read.
    #[tokio::test]
    async fn only_a_pod_known_to_be_of_the_deleted_service_does_not_keep_what_it_used() {
        for read in [true, false] {
            let cluster = with_flags();
            let deleted = left_deletions(&cluster, &delete_web(), |s| {
                let set = json!({"metadata": {"name": "web-5d8f", "namespace": "shop",
                    "uid": "u-web-5d8f", "ownerReferences": [{"apiVersion": "apps/v1",
                        "kind": "Deployment", "name": "web", "uid": "u-web",
                        "controller": true}]}});
                let pod = json!({"metadata": {"name": "web-5d8f-a", "namespace": "shop",
                        "ownerReferences": [{"apiVersion": "apps/v1", "kind": "ReplicaSet",
                            "name": "web-5d8f", "uid": "u-web-5d8f", "controller": true}]},
                    "spec": {"containers": [{"name": "app",
                        "envFrom": [{"configMapRef": {"name": "flags"}}]}]}});
                let pods = &mut s.objects.get_mut("shop").unwrap().pods;
                pods.push(serde_json::from_value(pod).unwrap());
                if read {
                    let sets = vec![serde_json::from_value(set).unwrap()];
                    s.replica_sets.insert("shop".to_owned(), sets);
                }
            })
            .await;
            assert_eq!(deleted.is_ok(), read, "{deleted:?}");
        }
    }

    /// Given a service gone and its Ingress and certificate still there, then the certificate stays
    /// once another Ingress serves it, though that one leads to no workload.
    #[tokio::test]
    async fn a_certificate_another_ingress_serves_stays() {
        fn ingress<T: serde::de::DeserializeOwned>(name: &str, service: &str) -> T {
            serde_json::from_value(json!({
                "metadata": {"name": name, "namespace": "shop", "uid": format!("u-{name}"),
                    "resourceVersion": "7"},
                "spec": {"tls": [{"hosts": ["shop.example.com"], "secretName": "shop-tls"}],
                    "rules": [{"host": "shop.example.com", "http": {"paths": [{"path": "/",
                        "pathType": "Prefix",
                        "backend": {"service": {"name": service, "port": {"number": 80}}}}]}}]}
            }))
            .unwrap()
        }
        let mut changes = delete_web();
        changes[0]["with"] = json!([{"kind": "Ingress", "name": "site"},
            {"kind": "Secret", "name": "shop-tls"}, {"kind": "Service", "name": "web"}]);
        for served in [false, true] {
            let cluster = with_flags();
            cluster.update(|s| {
                let objects = s.objects.get_mut("shop").unwrap();
                objects.http_routes.clear();
                objects.ingresses = vec![ingress("site", "web")];
                objects.secrets.push(zeabur_kube::SecretSummary {
                    secret: serde_json::from_value(json!({"type": "kubernetes.io/tls",
                        "metadata": {"name": "shop-tls", "namespace": "shop", "uid": "u-tls",
                            "resourceVersion": "7"}}))
                    .unwrap(),
                    key_count: 2,
                });
            });
            let deleted = left_deletions(&cluster, &changes, |s| {
                if served {
                    let ingresses = &mut s.objects.get_mut("shop").unwrap().ingresses;
                    ingresses.push(ingress("elsewhere", "external"));
                }
            })
            .await;
            if served {
                assert_eq!(deleted, Err("shop-tls".to_owned()));
            } else {
                assert!(deleted.unwrap().contains(&"Secret/shop-tls".to_owned()));
            }
        }
    }

    /// Given a database gone and one of its claims made again since, then Kubernetes refuses the
    /// deletion of the new claim: its `uid` is not the reviewed one.
    #[tokio::test]
    async fn an_object_made_again_is_not_deleted_for_the_one_reviewed() {
        let cluster = writes::tests::cluster();
        writes::tests::with_mongodb(&cluster, &json!([]));
        let changes = json!([{"op": "delete", "name": "mongo", "resource": {
            "group": "psmdb.percona.com", "version": "v1", "resource": "perconaservermongodbs"}}]);
        let body = apply_body(&changes, &plan(&cluster, "shop", &changes).await);
        let stopping = Recording::new(cluster.clone()).stopping_after(1);
        let (_, problem) = apply(&stopping, "shop", &body).await;
        cluster.update(|s| {
            s.writes.clear();
            let claims = &mut s.objects.get_mut("shop").unwrap().persistent_volume_claims;
            claims[1].metadata.uid = Some("u-later".to_owned());
        });
        let (status, refused) = apply(&cluster, "shop", &rest(&body, &problem)).await;
        assert_eq!(status, StatusCode::CONFLICT, "{refused}");
        assert_eq!(
            written(&cluster),
            ["PersistentVolumeClaim/mongod-data-mongo-rs0-0"]
        );
    }

    /// Given an object to delete that is gone already, as when the garbage collector was first,
    /// then the deletions after it are still sent.
    #[tokio::test]
    async fn an_object_that_is_gone_counts_as_deleted() {
        let cluster = with_flags();
        let deleted = left_deletions(&cluster, &delete_web(), |s| {
            s.objects.get_mut("shop").unwrap().services.clear();
            gone(s, "web");
        })
        .await
        .unwrap();
        assert!(
            deleted.contains(&"ConfigMap/flags".to_owned()),
            "{deleted:?}"
        );
    }

    /// Given a merge patch for one version of its object, when its answer was lost, then it is sent
    /// again only at that version. Made or not, another version is for the person to review: a new
    /// plan goes on from there, unless the record of the upgrade is made, which refuses it.
    #[tokio::test]
    async fn a_write_for_one_version_is_not_sent_again_at_another() {
        const SECRET: &str = "miniflux-secrets";
        for (recorded, arrived) in [(false, true), (false, false), (true, true)] {
            let what = format!("recorded: {recorded}, arrived: {arrived}");
            let cluster = with_catalog();
            let (mut install, mut upgrade) =
                (templates::tests::miniflux(), templates::tests::upgrade(&[]));
            if recorded {
                install = templates::tests::recording();
                upgrade = templates::tests::next_release(1);
            }
            planned_and_applied(&app(&cluster), "shop", install["changes"].take()).await;
            let changes = upgrade["changes"].take();
            let body = apply_body(&changes, &plan(&cluster, "shop", &changes).await);
            let losing = Recording::new(cluster.clone()).losing_answers_to(SECRET);
            let before = body["writes"].as_array().unwrap().iter();
            let before = before.take_while(|w| w["target"]["name"] != SECRET).count();
            let stopping = Recording::new(cluster.clone()).stopping_after(before);
            let mut rest = if arrived {
                let (_, problem) = apply(&losing, "shop", &body).await;
                assert_eq!(problem["unknown"]["name"], SECRET, "{what}: {problem}");
                rest(&body, &problem)
            } else {
                rest(&body, &apply(&stopping, "shop", &body).await.1)
            };
            rest["lost"] = json!(true);
            cluster.update(|s| s.writes.clear());
            let (status, answer) = apply(&cluster, "shop", &rest).await;
            if !arrived {
                assert_eq!(status, StatusCode::OK, "{what}: {answer}");
                assert_eq!(written(&cluster)[0], format!("Secret/{SECRET}"), "{what}");
                continue;
            }
            assert_eq!(status, StatusCode::CONFLICT, "{what}: {answer}");
            assert!(answer["unknown"]["uid"].is_string(), "{what}: {answer}");
            assert_eq!(written(&cluster), Vec::<String>::new(), "{what}");

            let path = "/api/v1/projects/shop/plan";
            let request = json!({"changes": changes});
            let (again, problem) = send(&app(&cluster), "POST", path, Some(&request)).await;
            if recorded {
                assert_eq!(again, StatusCode::CONFLICT, "{what}: {problem}");
            } else {
                assert_eq!(again, StatusCode::OK, "{what}: {problem}");
            }
        }
    }

    /// Given an upgrade whose record is made, though its answer was lost, when the rest is sent,
    /// then it is of the version that was recorded.
    #[tokio::test]
    async fn a_lost_answer_to_a_record_finishes_the_recorded_upgrade() {
        let cluster = with_catalog();
        let install = templates::tests::recording()["changes"].take();
        planned_and_applied(&app(&cluster), "shop", install).await;
        let index = templates::tests::release_index();
        let mut changes = templates::tests::next_release(1)["changes"].take();
        changes[0]["domain"] = json!("new.example.com");
        let body = apply_body(&changes, &plan(&cluster, "shop", &changes).await);
        cluster.update(|s| s.writes.clear());
        let losing = Recording::new(cluster.clone()).losing_answers_to(&index);
        let (_, problem) = apply(&losing, "shop", &body).await;
        assert_eq!(problem["unknown"]["name"], index, "{problem}");
        let (status, applied) = apply(&cluster, "shop", &rest(&body, &problem)).await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        assert_reviewed_was_sent("upgrade", &cluster, &body).await;
        let path = "/api/v1/projects/shop/templates";
        let (_, installed) = send(&app(&cluster), "GET", path, None).await;
        assert_eq!(installed["items"][0]["workloadRevision"], 2);
        assert_eq!(installed["items"][0]["domain"], "new.example.com");
    }
}
