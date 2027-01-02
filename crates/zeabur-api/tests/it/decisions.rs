//! What the server answers to a plan: apply it at once or ask, the name to type, and the changes
//! that take it back.

#[cfg(test)]
mod tests {
    use axum::http::StatusCode;
    use serde_json::{Value, json};
    use zeabur_kube::ServedResource;
    use zeabur_kube::memory::MemoryCluster;

    use crate::common::{app, send};
    use crate::namespace::tests::cluster_with_platform;
    use crate::support::planned_and_applied;
    use crate::volume_restores::tests as disks;
    use crate::writes::tests::{cluster, with_flags, with_mongodb};

    async fn plan(cluster: &MemoryCluster, changes: &Value) -> Value {
        let path = "/api/v1/projects/shop/plan";
        let body = json!({"changes": changes});
        let (status, planned) = send(&app(cluster), "POST", path, Some(&body)).await;
        assert_eq!(status, StatusCode::OK, "{planned}");
        planned
    }

    async fn decision(cluster: &MemoryCluster, changes: &Value) -> Value {
        plan(cluster, changes).await["decision"].clone()
    }

    fn reasons(decision: &Value) -> Vec<&str> {
        let reasons = decision["reasons"].as_array().unwrap();
        reasons
            .iter()
            .map(|r| r["reason"].as_str().unwrap())
            .collect()
    }

    fn resource(group: &str, version: &str, resource: &str) -> Value {
        json!({"group": group, "version": version, "resource": resource})
    }

    fn web() -> Value {
        json!({"kind": "Deployment", "name": "web"})
    }

    fn delete_web(with: &Value) -> Value {
        json!([{"op": "delete", "name": "web", "owned": true, "with": with,
            "resource": resource("apps", "v1", "deployments")}])
    }

    fn delete_disk(name: &str) -> Value {
        json!([{"op": "delete", "name": name, "resource": resource("", "v1", "persistentvolumeclaims")}])
    }

    /// web mounts the disk data.
    fn with_disk(cluster: &MemoryCluster) {
        cluster.update(|s| {
            let objects = s.objects.get_mut("shop").unwrap();
            let web = &mut objects.deployments[0];
            web.metadata.uid = Some("u-web".to_owned());
            web.metadata.resource_version = Some("3".to_owned());
            let pod = web.spec.as_mut().unwrap().template.spec.as_mut().unwrap();
            pod.volumes = serde_json::from_value(json!([{"name": "data",
                "persistentVolumeClaim": {"claimName": "data"}}]))
            .unwrap();
            pod.containers[0].volume_mounts =
                serde_json::from_value(json!([{"name": "data", "mountPath": "/data"}])).unwrap();
            objects.persistent_volume_claims[0]
                .metadata
                .resource_version = Some("4".to_owned());
        });
    }

    /// The image of web now.
    fn image(cluster: &MemoryCluster) -> String {
        cluster
            .inspect(|s| {
                let web = &s.objects["shop"].deployments[0];
                let pod = web.spec.as_ref().unwrap().template.spec.as_ref().unwrap();
                pod.containers[0].image.clone().unwrap()
            })
            .unwrap()
    }

    #[tokio::test]
    async fn a_name_is_typed_only_when_data_goes() {
        let cluster = disks::with_snapshot();
        with_disk(&cluster);
        let disk = json!([{"kind": "PersistentVolumeClaim", "name": "data"}]);
        let keeps = decision(&cluster, &delete_web(&json!([]))).await;
        assert_eq!(keeps["answer"], "ask");
        assert_eq!(keeps["typeName"], Value::Null, "{keeps}");
        let takes = decision(&cluster, &delete_web(&disk)).await;
        assert_eq!(takes["typeName"], "data", "{takes}");
        let alone = decision(&cluster, &delete_disk("data")).await;
        assert_eq!(alone["typeName"], "data", "{alone}");
    }

    #[tokio::test]
    async fn a_database_and_a_project_are_named_and_a_config_is_not() {
        let cluster = cluster();
        with_mongodb(&cluster, &json!([]));
        with_flags(&cluster);
        let mongo = json!([{"op": "delete", "name": "mongo", "owned": true,
            "resource": resource("psmdb.percona.com", "v1", "perconaservermongodbs")}]);
        assert_eq!(decision(&cluster, &mongo).await["typeName"], "mongo");
        let flags = json!([{"op": "delete", "name": "flags",
            "resource": resource("", "v1", "configmaps")}]);
        let flags = decision(&cluster, &flags).await;
        assert_eq!(flags["answer"], "ask");
        assert_eq!(flags["typeName"], Value::Null, "{flags}");
        let project = decision(&cluster, &json!([{"op": "deleteProject"}])).await;
        assert_eq!(project["typeName"], "shop", "{project}");
        assert_eq!(project["undo"], Value::Null, "{project}");
    }

    #[tokio::test]
    async fn a_deleted_database_names_the_services_that_use_it() {
        let cluster = cluster();
        with_mongodb(&cluster, &json!([]));
        cluster.update(|s| {
            let web = &mut s.objects.get_mut("shop").unwrap().deployments[0];
            let pod = web.spec.as_mut().unwrap().template.spec.as_mut().unwrap();
            pod.containers[0].env = serde_json::from_value(json!([{"name": "MONGO_URL",
                "value": "mongodb://mongo-rs0.shop.svc.cluster.local:27017/app"}]))
            .unwrap();
        });
        let mongo = json!([{"op": "delete", "name": "mongo", "owned": true,
            "resource": resource("psmdb.percona.com", "v1", "perconaservermongodbs")}]);
        let read = decision(&cluster, &mongo).await;
        assert_eq!(read["deletion"]["affected"], json!([web()]), "{read}");
    }

    /// The disk shows with its size and backup also while it is only offered.
    #[tokio::test]
    async fn a_backup_that_did_not_read_is_not_no_backup() {
        let last = async |cluster: &MemoryCluster, changes: &Value| {
            let decision = decision(cluster, changes).await;
            let disk = decision["deletion"]["data"][0].clone();
            assert_eq!(disk["size"], "5Gi", "{decision}");
            disk["lastBackup"].clone()
        };
        let stored = disks::with_snapshot();
        with_disk(&stored);
        let found = json!({"type": "restorable", "at": "2026-10-24T03:00:00Z"});
        assert_eq!(last(&stored, &delete_web(&json!([]))).await, found);

        let never = disks::k8up(Vec::new());
        with_disk(&never);
        assert_eq!(
            last(&never, &delete_disk("data")).await,
            json!({"type": "none"})
        );
        never.update(|s| {
            s.forbidden_resources.insert("snapshots.k8up.io".to_owned());
            s.forbidden_in_namespaces
                .insert("snapshots.k8up.io".to_owned());
        });
        assert_eq!(
            last(&never, &delete_disk("data")).await,
            json!({"type": "unread"})
        );
    }

    #[tokio::test]
    async fn an_undo_restores_the_earlier_value_and_keeps_what_changed_since() {
        let cluster = cluster();
        with_flags(&cluster);
        let app = app(&cluster);
        let before = image(&cluster);
        let change = json!([{"op": "image", "workload": web(), "container": "app",
            "image": "example/app:2"}]);
        let applied = planned_and_applied(&app, "shop", change).await;
        assert_eq!(applied["decision"]["answer"], "apply", "{applied}");
        assert_eq!(image(&cluster), "example/app:2");
        let scale = json!([{"op": "scale", "workload": web(), "replicas": 3}]);
        planned_and_applied(&app, "shop", scale).await;

        let undo = applied["decision"]["undo"].clone();
        let undone = planned_and_applied(&app, "shop", undo).await;
        assert_eq!(undone["decision"]["answer"], "apply", "{undone}");
        assert_eq!(image(&cluster), before);
        let replicas = cluster
            .inspect(|s| {
                s.objects["shop"].deployments[0]
                    .spec
                    .as_ref()
                    .unwrap()
                    .replicas
            })
            .unwrap();
        assert_eq!(replicas, Some(3));
    }

    #[tokio::test]
    async fn a_deleted_config_comes_back_with_its_values() {
        let cluster = cluster();
        with_flags(&cluster);
        let app = app(&cluster);
        let delete = json!([{"op": "delete", "name": "flags",
            "resource": resource("", "v1", "configmaps")}]);
        let deleted = planned_and_applied(&app, "shop", delete).await;
        planned_and_applied(&app, "shop", deleted["decision"]["undo"].clone()).await;
        let data = cluster
            .inspect(|s| s.objects["shop"].config_maps[0].data.clone().unwrap())
            .unwrap();
        assert_eq!(data["beta"], "on");
    }

    /// The old value of a Secret is not kept, so neither the change nor its undo may hold it.
    #[tokio::test]
    async fn a_secret_value_has_no_undo() {
        let cluster = cluster();
        let app = app(&cluster);
        let create = json!([{"op": "create", "object": {"apiVersion": "v1", "kind": "Secret",
            "metadata": {"name": "keys"}, "stringData": {"TOKEN": "0ld-value"}}}]);
        planned_and_applied(&app, "shop", create).await;
        let set = json!([{"op": "data", "kind": "Secret", "name": "keys",
            "changes": [{"op": "set", "key": "TOKEN", "value": "n3w-value"}]}]);
        let decision = plan(&cluster, &set).await["decision"].clone();
        assert_eq!(decision["answer"], "apply", "{decision}");
        assert_eq!(decision["undo"], Value::Null, "{decision}");
    }

    #[tokio::test]
    async fn a_restart_has_no_undo() {
        let cluster = cluster();
        let decision = decision(&cluster, &json!([{"op": "restart", "workload": web()}])).await;
        assert_eq!(decision["undo"], Value::Null, "{decision}");
    }

    /// A hostname that leaves one route for another keeps working.
    #[tokio::test]
    async fn a_new_hostname_opens_and_a_removed_one_closes() {
        let cluster = cluster();
        let ingress = |name: &str, host: &str| {
            json!({"apiVersion": "networking.k8s.io/v1", "kind": "Ingress",
                "metadata": {"name": name, "namespace": "shop", "uid": format!("u-{name}"),
                    "resourceVersion": "5"},
                "spec": {"rules": [{"host": host, "http": {"paths": [{"path": "/",
                    "pathType": "Prefix", "backend": {"service": {"name": "web",
                        "port": {"number": 80}}}}]}}]}})
        };
        let create = json!([{"op": "create", "object": ingress("new", "a.test")}]);
        let opens = decision(&cluster, &create).await;
        assert_eq!(reasons(&opens), ["makesPublic"]);
        assert_eq!(opens["undo"][0]["op"], "delete", "{opens}");
        cluster.update(|s| {
            let objects = s.objects.get_mut("shop").unwrap();
            objects
                .ingresses
                .push(serde_json::from_value(ingress("old", "a.test")).unwrap());
        });
        let delete = json!({"op": "delete", "name": "old",
            "resource": resource("networking.k8s.io", "v1", "ingresses")});
        let closes = decision(&cluster, &json!([delete])).await;
        assert_eq!(reasons(&closes), ["deletes", "removesDomain"]);
    }

    /// The form that opens the port says so; the warning that comes with every port adds no
    /// second question.
    #[tokio::test]
    async fn an_open_port_is_one_reason() {
        let cluster = cluster();
        let service = json!([{"op": "create", "object": {"apiVersion": "v1", "kind": "Service",
            "metadata": {"name": "web"},
            "spec": {"selector": {"app": "web"}, "ports": [{"port": 8080}]}}}]);
        planned_and_applied(&app(&cluster), "shop", service).await;
        let opens = decision(
            &cluster,
            &json!([{"op": "publicPort", "workload": web(), "service": "web", "port": 8080,
                "protocol": "TCP"}]),
        )
        .await;
        assert_eq!(reasons(&opens), ["opensPort"]);
    }

    /// A restore into a new disk loses nothing; one into a disk that is there does.
    #[tokio::test]
    async fn a_restore_over_a_disk_asks() {
        let cluster = cluster();
        cluster.update(|s| {
            s.served.push(ServedResource::readable(
                "k8up.io", "v1", "restores", "Restore", true,
            ));
        });
        let restore = json!({"op": "create", "object": {"apiVersion": "k8up.io/v1",
            "kind": "Restore", "metadata": {"name": "back"},
            "spec": {"snapshot": "abc", "restoreMethod": {"folder": {"claimName": "copy"}}}}});
        let claim = json!({"op": "create", "object": {"apiVersion": "v1",
            "kind": "PersistentVolumeClaim", "metadata": {"name": "copy"},
            "spec": {"accessModes": ["ReadWriteOnce"],
                "resources": {"requests": {"storage": "1Gi"}}}}});
        let fresh = decision(&cluster, &json!([claim, restore])).await;
        assert_eq!(fresh["answer"], "apply", "{fresh}");
        let over = decision(&cluster, &json!([restore])).await;
        assert_eq!(reasons(&over), ["losesData"]);
    }

    /// A rule that lets one service in also keeps the others out, unless the service is new.
    #[tokio::test]
    async fn a_rule_that_lets_one_in_keeps_others_out() {
        let cluster = cluster();
        let rule = |app: &str, from: &Value| {
            json!({"op": "create", "object": {"apiVersion": "networking.k8s.io/v1",
                "kind": "NetworkPolicy", "metadata": {"name": format!("only-{app}")},
                "spec": {"podSelector": {"matchLabels": {"app": app}}, "ingress": [from]}}})
        };
        let one = json!({"from": [{"podSelector": {"matchLabels": {"app": "api"}}}]});
        let shuts = decision(&cluster, &json!([rule("web", &one)])).await;
        assert_eq!(reasons(&shuts), ["isolates"]);
        let all = decision(&cluster, &json!([rule("web", &json!({}))])).await;
        assert_eq!(all["answer"], "apply", "{all}");
        let pods = json!({"metadata": {"labels": {"app": "new"}},
            "spec": {"containers": [{"name": "new", "image": "new:1"}]}});
        let new = json!({"op": "create", "object": {"apiVersion": "apps/v1",
            "kind": "Deployment", "metadata": {"name": "new"},
            "spec": {"selector": {"matchLabels": {"app": "new"}}, "template": pods}}});
        let made = decision(&cluster, &json!([new, rule("new", &one)])).await;
        assert_eq!(made["answer"], "apply", "{made}");
        // The new service does not stand for the one that is there.
        let both = decision(&cluster, &json!([new, rule("web", &one)])).await;
        assert_eq!(reasons(&both), ["isolates"]);
        cluster.update(|s| {
            let pod = json!({"metadata": {"name": "debug", "namespace": "shop",
                "labels": {"app": "debug"}}});
            s.objects.get_mut("shop").unwrap().pods = vec![serde_json::from_value(pod).unwrap()];
        });
        let alone = decision(&cluster, &json!([new, rule("debug", &one)])).await;
        assert_eq!(reasons(&alone), ["isolates"]);
    }

    /// A ReplicaSet makes its pod again. Nothing does so for a pod on its own, or for a Job's.
    #[tokio::test]
    async fn a_pod_that_does_not_come_back_is_deleted() {
        let pod = |name: &str, owner: Option<&str>| {
            let owners = owner.map(|kind| {
                json!([{"apiVersion": "v1", "kind": kind, "name": "of", "uid": format!("u-{kind}"),
                    "controller": true}])
            });
            serde_json::from_value(json!({
                "metadata": {"name": name, "namespace": "shop", "uid": format!("u-{name}"),
                    "resourceVersion": "5", "ownerReferences": owners},
                "status": {"conditions": [{"type": "Ready", "status": "True"}]}}))
            .unwrap()
        };
        let cluster = cluster();
        cluster.update(|s| {
            s.objects.get_mut("shop").unwrap().pods = vec![
                pod("web-1", Some("ReplicaSet")),
                pod("web-2", Some("ReplicaSet")),
                pod("run-1", Some("Job")),
                pod("run-2", Some("Job")),
                pod("alone", None),
            ];
        });
        let delete = async |name: &str| {
            let change = json!([{"op": "delete", "name": name,
                "resource": resource("", "v1", "pods")}]);
            decision(&cluster, &change).await
        };
        let back = delete("web-1").await;
        assert_eq!(back["answer"], "apply", "{back}");
        assert_eq!(reasons(&delete("run-1").await), ["deletes"]);
        assert_eq!(reasons(&delete("alone").await), ["deletes"]);
    }

    /// The deletion of one ConfigMap does not hide the key that another one loses.
    #[tokio::test]
    async fn a_deleted_object_does_not_hide_the_keys_of_another() {
        let cluster = cluster();
        with_flags(&cluster);
        cluster.update(|s| {
            let maps = &mut s.objects.get_mut("shop").unwrap().config_maps;
            let mut old = maps[0].clone();
            old.metadata.name = Some("old".to_owned());
            maps.push(old);
        });
        let delete = json!({"op": "delete", "name": "old",
            "resource": resource("", "v1", "configmaps")});
        let only = decision(&cluster, &json!([delete])).await;
        assert_eq!(reasons(&only), ["deletes"]);
        let key = json!({"op": "data", "kind": "ConfigMap", "name": "flags",
            "changes": [{"op": "remove", "key": "beta"}]});
        let both = decision(&cluster, &json!([delete, key])).await;
        assert_eq!(reasons(&both), ["deletes", "deletesKeys"]);
    }

    /// A run that is going is lost, so a task that replaces it asks; the first run does not.
    #[tokio::test]
    async fn a_run_that_replaces_another_asks() {
        let cluster = cluster();
        let task = json!({"metadata": {"name": "report", "namespace": "shop", "uid": "u-report",
                "resourceVersion": "4"},
            "spec": {"schedule": "@daily", "concurrencyPolicy": "Replace",
                "jobTemplate": {"spec": {"template": {"spec": {"restartPolicy": "Never",
                    "containers": [{"name": "report", "image": "report:1"}]}}}}}});
        let run = json!({"metadata": {"name": "report-1", "namespace": "shop", "uid": "u-run",
            "resourceVersion": "5", "ownerReferences": [{"apiVersion": "batch/v1",
                "kind": "CronJob", "name": "report", "uid": "u-report", "controller": true}]}});
        cluster.update(|s| {
            s.objects.get_mut("shop").unwrap().cron_jobs =
                vec![serde_json::from_value(task).unwrap()];
        });
        let now = json!([{"op": "runTask", "cronJob": "report"}]);
        assert_eq!(decision(&cluster, &now).await["answer"], "apply");
        cluster.update(|s| {
            s.objects.get_mut("shop").unwrap().jobs = vec![serde_json::from_value(run).unwrap()];
        });
        assert_eq!(reasons(&decision(&cluster, &now).await), ["deletes"]);
    }

    /// The policy that keeps other projects out shuts nobody off in a project that is new.
    #[tokio::test]
    async fn a_new_project_is_made_at_once() {
        let cluster = cluster_with_platform();
        let body = json!({"changes": [{"op": "createProject", "displayName": "Bakery"}]});
        let (status, made) = send(
            &app(&cluster),
            "POST",
            "/api/v1/projects/bakery/plan",
            Some(&body),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{made}");
        assert_eq!(made["decision"]["answer"], "apply", "{made}");
    }

    /// The plan is only an answer: nothing is written before the apply.
    #[tokio::test]
    async fn a_plan_that_applies_at_once_still_writes_nothing() {
        let cluster = cluster();
        let change = json!([{"op": "scale", "workload": web(), "replicas": 3}]);
        assert_eq!(decision(&cluster, &change).await["answer"], "apply");
        assert_eq!(cluster.inspect(|s| s.writes.len()), Some(0));
    }
}
