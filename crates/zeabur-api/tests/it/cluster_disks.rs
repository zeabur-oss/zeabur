//! The disks of the whole cluster against an in-memory cluster: whose each one is, where it is,
//! and what is said when a list cannot be read. "Unused" leads people to delete data, so most of
//! these tests hold it back.

#[cfg(test)]
mod tests {
    use axum::http::StatusCode;
    use serde_json::{Value, from_value, json};
    use zeabur_core::problem::Status;
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{Identity, NamespaceObjects, ServedResource};

    use crate::common::{app, send};

    /// Everything the page reads that can name a claim, but for the claims.
    const USERS: [(&str, &str, &str, &str); 13] = [
        ("", "v1", "pods", "Pod"),
        ("apps", "v1", "daemonsets", "DaemonSet"),
        ("apps", "v1", "deployments", "Deployment"),
        ("apps", "v1", "statefulsets", "StatefulSet"),
        ("batch", "v1", "cronjobs", "CronJob"),
        ("batch", "v1", "jobs", "Job"),
        ("keda.sh", "v1alpha1", "scaledjobs", "ScaledJob"),
        ("postgresql.cnpg.io", "v1", "clusters", "Cluster"),
        (
            "psmdb.percona.com",
            "v1",
            "perconaservermongodbs",
            "PerconaServerMongoDB",
        ),
        (
            "mongodbcommunity.mongodb.com",
            "v1",
            "mongodbcommunity",
            "MongoDBCommunity",
        ),
        (
            "moco.cybozu.com",
            "v1beta2",
            "mysqlclusters",
            "MySQLCluster",
        ),
        ("k8s.mariadb.com", "v1alpha1", "mariadbs", "MariaDB"),
        ("dragonflydb.io", "v1alpha1", "dragonflies", "Dragonfly"),
    ];

    /// The project `shop`, with the empty claims `claims`.
    fn shop(claims: &[&str]) -> MemoryCluster {
        let cluster = MemoryCluster::new(State {
            identity: Identity {
                username: "alice".to_owned(),
                ..Identity::default()
            },
            storage_classes: Some(Vec::new()),
            ..State::default()
        });
        project(&cluster, "shop", claims);
        cluster
    }

    fn project(cluster: &MemoryCluster, name: &str, claims: &[&str]) {
        namespace(
            cluster,
            &json!({"name": name, "labels": {"zeabur.com/project": name}}),
            claims,
        );
    }

    fn namespace(cluster: &MemoryCluster, metadata: &Value, claims: &[&str]) {
        let name = metadata["name"].as_str().unwrap().to_owned();
        cluster.update(|s| {
            s.namespaces
                .push(from_value(json!({"metadata": metadata})).unwrap());
            s.objects.insert(
                name.clone(),
                NamespaceObjects {
                    namespace: name.clone(),
                    ..NamespaceObjects::default()
                },
            );
        });
        for claim in claims {
            add(cluster, claim_of(&name, claim));
        }
    }

    fn claim_of(namespace: &str, name: &str) -> Value {
        json!({"apiVersion": "v1", "kind": "PersistentVolumeClaim",
            "metadata": {"name": name, "namespace": namespace},
            "spec": {"storageClassName": "fast", "volumeName": format!("pv-{name}"),
                "resources": {"requests": {"storage": "5Gi"}}},
            "status": {"phase": "Bound", "capacity": {"storage": "5Gi"}}})
    }

    /// Puts `object` where the in-memory cluster keeps its kind.
    fn add(cluster: &MemoryCluster, object: Value) {
        let kind = object["kind"].as_str().unwrap().to_owned();
        let namespace = object["metadata"]["namespace"].as_str().map(str::to_owned);
        cluster.update(|s| {
            let held = namespace.and_then(|n| s.objects.get_mut(&n));
            match (kind.as_str(), held) {
                ("Pod", Some(o)) => o.pods.push(from_value(object).unwrap()),
                ("Deployment", Some(o)) => o.deployments.push(from_value(object).unwrap()),
                ("StatefulSet", Some(o)) => o.stateful_sets.push(from_value(object).unwrap()),
                ("DaemonSet", Some(o)) => o.daemon_sets.push(from_value(object).unwrap()),
                ("Job", Some(o)) => o.jobs.push(from_value(object).unwrap()),
                ("CronJob", Some(o)) => o.cron_jobs.push(from_value(object).unwrap()),
                ("PersistentVolumeClaim", Some(o)) => {
                    o.persistent_volume_claims.push(from_value(object).unwrap());
                }
                _ => s.dynamic.push(from_value(object).unwrap()),
            }
        });
    }

    fn serve(cluster: &MemoryCluster, (group, version, plural, kind): (&str, &str, &str, &str)) {
        cluster.update(|s| {
            s.served
                .push(ServedResource::readable(group, version, plural, kind, true));
        });
    }

    /// Lets the cluster serve every kind in [`USERS`].
    fn serve_all(cluster: &MemoryCluster) {
        for user in USERS {
            if user.0.contains('.') {
                serve(cluster, user);
            }
        }
    }

    /// A pod template that keeps `claim` at `/data`.
    fn template(claim: &str) -> Value {
        json!({"metadata": {"labels": {"app": "a"}}, "spec": {
            "containers": [{"name": "c", "image": "nginx",
                "volumeMounts": [{"name": "d", "mountPath": "/data"}]}],
            "volumes": [{"name": "d", "persistentVolumeClaim": {"claimName": claim}}]}})
    }

    fn deployment(name: &str, claim: &str, replicas: u32) -> Value {
        json!({"apiVersion": "apps/v1", "kind": "Deployment",
            "metadata": {"name": name, "namespace": "shop"},
            "spec": {"replicas": replicas, "selector": {"matchLabels": {"app": "a"}},
                "template": template(claim)}})
    }

    /// A StatefulSet whose template `data` makes its claims, controlled by `owner`.
    fn stateful_set(name: &str, image: &str, owner: Option<(&str, &str, &str)>) -> Value {
        let owners: Vec<Value> = owner
            .into_iter()
            .map(|(version, kind, name)| {
                json!({"apiVersion": version, "kind": kind, "name": name, "uid": name,
                    "controller": true})
            })
            .collect();
        json!({"apiVersion": "apps/v1", "kind": "StatefulSet",
            "metadata": {"name": name, "namespace": "shop", "uid": name,
                "ownerReferences": owners},
            "spec": {"replicas": 2, "serviceName": name,
                "selector": {"matchLabels": {"app": "a"}},
                "template": {"metadata": {"labels": {"app": "a"}}, "spec": {"containers": [
                    {"name": "c", "image": image,
                        "volumeMounts": [{"name": "data", "mountPath": "/data"}]}]}},
                "volumeClaimTemplates": [{"metadata": {"name": "data"},
                    "spec": {"accessModes": ["ReadWriteOnce"], "storageClassName": "fast",
                        "resources": {"requests": {"storage": "8Gi"}}}}]}})
    }

    async fn answer(cluster: &MemoryCluster) -> Value {
        let (status, body) = send(&app(cluster), "GET", "/api/v1/cluster/disks", None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body
    }

    fn rows(answer: &Value) -> &Vec<Value> {
        answer["disks"]["items"].as_array().unwrap()
    }

    /// Each disk as its namespace, its claims and what uses it.
    fn uses(answer: &Value) -> Vec<(String, String, String)> {
        let text = |v: &Value| v.as_str().unwrap().to_owned();
        rows(answer)
            .iter()
            .map(|row| {
                let claims: Vec<_> = row["claims"].as_array().unwrap().iter().map(text).collect();
                (
                    text(&row["namespace"]),
                    claims.join(" "),
                    text(&row["usedBy"]["type"]),
                )
            })
            .collect()
    }

    fn found(uses: &[(&str, &str, &str)]) -> Vec<(String, String, String)> {
        uses.iter()
            .map(|(a, b, c)| ((*a).to_owned(), (*b).to_owned(), (*c).to_owned()))
            .collect()
    }

    fn unread(answer: &Value) -> Vec<&str> {
        let errors = answer["errors"].as_array().unwrap();
        errors
            .iter()
            .map(|e| e["details"]["kind"].as_str().unwrap())
            .collect()
    }

    #[tokio::test]
    async fn a_claim_nothing_refers_to_is_unused_and_the_same_name_elsewhere_is_not() {
        let cluster = shop(&["data"]);
        project(&cluster, "blog", &["data"]);
        add(&cluster, deployment("web", "data", 1));
        let answer = answer(&cluster).await;
        assert_eq!(
            uses(&answer),
            found(&[("blog", "data", "unused"), ("shop", "data", "service")])
        );
        assert_eq!(answer["unusedKnown"], true);
        assert_eq!(answer["errors"], json!([]));
    }

    #[tokio::test]
    async fn a_service_at_zero_replicas_keeps_its_disk() {
        let cluster = shop(&["files"]);
        add(&cluster, deployment("web", "files", 0));
        let answer = answer(&cluster).await;
        let row = &rows(&answer)[0];
        assert_eq!(row["usedBy"]["type"], "service");
        assert_eq!(row["usedBy"]["mountPath"], "/data");
        assert_eq!(row["usedBy"]["users"][0]["name"], "web");
        assert_eq!(row["size"], "5Gi");
    }

    #[tokio::test]
    async fn services_that_share_a_claim_are_the_users_of_one_disk() {
        let cluster = shop(&["files"]);
        add(&cluster, deployment("worker", "files", 1));
        add(&cluster, deployment("web", "files", 1));
        let answer = answer(&cluster).await;
        assert_eq!(uses(&answer), found(&[("shop", "files", "service")]));
        let users = rows(&answer)[0]["usedBy"]["users"].as_array().unwrap();
        let names: Vec<_> = users.iter().map(|u| u["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["web", "worker"]);
    }

    #[tokio::test]
    async fn the_claims_of_a_stateful_set_are_one_disk() {
        let cluster = shop(&["data-db-0", "data-db-1", "data-other-0"]);
        add(&cluster, stateful_set("db", "postgres:18", None));
        let answer = answer(&cluster).await;
        assert_eq!(
            uses(&answer),
            found(&[
                ("shop", "data-db-0 data-db-1", "service"),
                ("shop", "data-other-0", "unused"),
            ])
        );
        assert_eq!(
            rows(&answer)[0]["usedBy"]["users"][0]["dataStore"],
            "postgres"
        );
    }

    #[tokio::test]
    async fn a_scaled_job_without_pods_uses_its_disk() {
        let cluster = shop(&["work"]);
        serve_all(&cluster);
        add(
            &cluster,
            json!({"apiVersion": "keda.sh/v1alpha1", "kind": "ScaledJob",
                "metadata": {"name": "import", "namespace": "shop"},
                "spec": {"jobTargetRef": {"template": template("work")}, "triggers": []}}),
        );
        let answer = answer(&cluster).await;
        assert_eq!(uses(&answer), found(&[("shop", "work", "other")]));
        assert_eq!(answer["unusedKnown"], true);
    }

    #[tokio::test]
    async fn a_claim_only_a_pod_an_init_container_or_an_owner_names_is_in_use() {
        let cluster = shop(&["by-pod", "by-init"]);
        let mut pod = template("by-pod");
        pod["apiVersion"] = json!("v1");
        pod["kind"] = json!("Pod");
        pod["metadata"] = json!({"name": "shell", "namespace": "shop"});
        add(&cluster, pod);
        let mut cron = template("by-init");
        let containers = cron["spec"]["containers"].take();
        cron["spec"]["initContainers"] = containers;
        cron["spec"]["containers"] = json!([{"name": "main", "image": "nginx"}]);
        add(
            &cluster,
            json!({"apiVersion": "batch/v1", "kind": "CronJob",
                "metadata": {"name": "nightly", "namespace": "shop"},
                "spec": {"schedule": "@daily", "jobTemplate": {"spec": {"template": cron}}}}),
        );
        let mut owned = claim_of("shop", "by-owner");
        owned["metadata"]["ownerReferences"] =
            json!([{"apiVersion": "example.com/v1", "kind": "Store", "name": "s", "uid": "1"}]);
        add(&cluster, owned);
        assert_eq!(
            uses(&answer(&cluster).await),
            found(&[
                ("shop", "by-init", "other"),
                ("shop", "by-owner", "other"),
                ("shop", "by-pod", "other"),
            ])
        );
    }

    #[tokio::test]
    async fn a_databases_claims_are_one_disk_with_its_name_and_engine() {
        let cluster = shop(&[]);
        serve_all(&cluster);
        add(
            &cluster,
            json!({"apiVersion": "postgresql.cnpg.io/v1", "kind": "Cluster",
                "metadata": {"name": "main", "namespace": "shop", "uid": "main"},
                "spec": {"instances": 2, "storage": {"size": "20Gi", "storageClass": "fast"}}}),
        );
        for name in ["main-1", "main-2"] {
            let mut claim = claim_of("shop", name);
            claim["metadata"]["ownerReferences"] = json!([{"apiVersion": "postgresql.cnpg.io/v1",
                "kind": "Cluster", "name": "main", "uid": "main", "controller": true}]);
            add(&cluster, claim);
        }
        let answer = answer(&cluster).await;
        assert_eq!(
            uses(&answer),
            found(&[("shop", "main-1 main-2", "database")])
        );
        let row = &rows(&answer)[0];
        assert_eq!(row["usedBy"]["name"], "main");
        assert_eq!(row["usedBy"]["engine"], "postgresql");
        assert_eq!(row["size"], "20Gi");
    }

    /// Percona's operator for MongoDB runs a StatefulSet, and its claims have no owner.
    #[tokio::test]
    async fn a_disk_behind_a_databases_stateful_set_is_the_databases_once() {
        let cluster = shop(&["data-orders-rs0-0", "data-orders-rs0-1"]);
        serve_all(&cluster);
        let version = "psmdb.percona.com/v1";
        add(
            &cluster,
            json!({"apiVersion": version, "kind": "PerconaServerMongoDB",
                "metadata": {"name": "orders", "namespace": "shop", "uid": "orders"},
                "spec": {"image": "percona/percona-server-mongodb:8.0",
                    "replsets": [{"name": "rs0", "size": 2}]}}),
        );
        let owner = Some((version, "PerconaServerMongoDB", "orders"));
        let set = stateful_set("orders-rs0", "percona/percona-server-mongodb:8.0", owner);
        add(&cluster, set);
        assert_eq!(
            uses(&answer(&cluster).await),
            found(&[("shop", "data-orders-rs0-0 data-orders-rs0-1", "database")])
        );
    }

    /// Zeabur has no page for this operator's databases, so their disks go by their claims.
    #[tokio::test]
    async fn a_percona_postgresql_disk_is_shown_once_and_never_as_unused() {
        let cluster = shop(&["data-orders-instance1-0"]);
        let version = "upstream.pgv2.percona.com/v1beta1";
        let owner = Some((version, "PostgresCluster", "orders"));
        let set = stateful_set("orders-instance1", "percona/percona-postgresql:17", owner);
        add(&cluster, set);
        let mut claim = claim_of("shop", "orders-instance1-abcd-pgdata");
        claim["metadata"]["ownerReferences"] = json!([{"apiVersion": version,
            "kind": "PostgresCluster", "name": "orders", "uid": "orders", "controller": true}]);
        add(&cluster, claim);
        assert_eq!(
            uses(&answer(&cluster).await),
            found(&[
                ("shop", "data-orders-instance1-0", "other"),
                ("shop", "orders-instance1-abcd-pgdata", "other"),
            ])
        );
    }

    #[tokio::test]
    async fn the_disks_of_cluster_components_have_no_project_and_are_never_unused() {
        let cluster = shop(&[]);
        let named = |name: &str| json!({"name": name});
        namespace(&cluster, &named("kube-system"), &["a"]);
        namespace(
            &cluster,
            &json!({"name": "observability", "labels": {"zeabur.com/platform": "true"}}),
            &["b"],
        );
        namespace(&cluster, &named("legacy"), &["c"]);
        let answer = answer(&cluster).await;
        assert_eq!(
            uses(&answer),
            found(&[
                ("kube-system", "a", "other"),
                ("legacy", "c", "other"),
                ("observability", "b", "other"),
            ])
        );
        let titles: Vec<_> = rows(&answer).iter().map(|r| r["title"].clone()).collect();
        assert_eq!(titles, [Value::Null, json!("legacy"), Value::Null]);
        assert!(rows(&answer).iter().all(|row| row["project"] == false));
    }

    #[tokio::test]
    async fn without_the_right_to_list_claims_there_are_no_rows() {
        let cluster = shop(&["data"]);
        cluster.update(|s| {
            s.forbidden_resources
                .insert("persistentvolumeclaims".to_owned());
        });
        let answer = answer(&cluster).await;
        assert_eq!(answer["disks"]["error"]["code"], 403);
        assert_eq!(
            answer["disks"]["error"]["denied"]["resource"],
            "persistentvolumeclaims"
        );
        assert_eq!(answer["unusedKnown"], false);
    }

    #[tokio::test]
    async fn no_disk_is_called_unused_when_a_list_of_users_is_refused() {
        for (group, _, plural, _) in USERS {
            let cluster = shop(&["data"]);
            serve_all(&cluster);
            let key = if group.is_empty() {
                plural.to_owned()
            } else {
                format!("{plural}.{group}")
            };
            cluster.update(|s| {
                s.forbidden_resources.insert(key);
            });
            let answer = answer(&cluster).await;
            assert_eq!(
                uses(&answer),
                found(&[("shop", "data", "other")]),
                "{plural}"
            );
            assert_eq!(answer["unusedKnown"], false, "{plural}");
            assert_eq!(unread(&answer), [plural]);
        }
    }

    #[tokio::test]
    async fn no_disk_is_called_unused_when_a_list_of_users_is_cut() {
        for (group, version, plural, kind) in USERS {
            let cluster = shop(&["data"]);
            serve_all(&cluster);
            let api = if group.is_empty() {
                version.to_owned()
            } else {
                format!("{group}/{version}")
            };
            for n in 0..=5_000 {
                add(
                    &cluster,
                    json!({"apiVersion": api, "kind": kind,
                        "metadata": {"name": format!("a-{n}"), "namespace": "shop"}}),
                );
            }
            let answer = answer(&cluster).await;
            assert_eq!(
                uses(&answer),
                found(&[("shop", "data", "other")]),
                "{plural}"
            );
            assert_eq!(answer["unusedKnown"], false, "{plural}");
            assert_eq!(unread(&answer), [plural]);
        }
    }

    #[tokio::test]
    async fn a_cut_list_of_claims_says_so_and_calls_no_disk_unused() {
        let cluster = shop(&[]);
        for n in 0..=5_000 {
            add(&cluster, claim_of("shop", &format!("data-{n}")));
        }
        let answer = answer(&cluster).await;
        assert_eq!(answer["partial"], true);
        assert_eq!(answer["unusedKnown"], false);
        assert!(uses(&answer).iter().all(|(.., kind)| kind == "other"));
    }

    /// These say where a disk is and what it is called, not who uses it.
    #[tokio::test]
    async fn a_refused_list_that_names_no_claim_is_named_and_unused_is_still_said() {
        for (refused, kind) in [
            ("persistentvolumes", "persistentvolumes"),
            ("storageclasses.storage.k8s.io", "storageclasses"),
            ("namespaces", "namespaces"),
        ] {
            let cluster = shop(&["data"]);
            volume(&cluster, "data");
            cluster.update(|s| {
                s.forbidden_resources.insert(refused.to_owned());
            });
            let answer = answer(&cluster).await;
            assert_eq!(uses(&answer), found(&[("shop", "data", "unused")]));
            assert_eq!(unread(&answer), [kind]);
            assert_eq!(answer["unusedKnown"], true);
        }
    }

    /// The PersistentVolume of `claim`, on Longhorn.
    fn volume(cluster: &MemoryCluster, claim: &str) {
        serve(cluster, ("", "v1", "persistentvolumes", "PersistentVolume"));
        let name = format!("pv-{claim}");
        add(
            cluster,
            json!({"apiVersion": "v1", "kind": "PersistentVolume", "metadata": {"name": name},
                "spec": {"csi": {"driver": "driver.longhorn.io", "volumeHandle": name}}}),
        );
    }

    #[tokio::test]
    async fn a_longhorn_disk_counts_its_healthy_copies_and_an_unread_one_is_named() {
        let cluster = shop(&["data"]);
        volume(&cluster, "data");
        serve(&cluster, ("longhorn.io", "v1beta2", "volumes", "Volume"));
        serve(&cluster, ("longhorn.io", "v1beta2", "replicas", "Replica"));
        let version = "longhorn.io/v1beta2";
        add(
            &cluster,
            json!({"apiVersion": version, "kind": "Volume",
                "metadata": {"name": "pv-data", "namespace": "longhorn-system"},
                "spec": {"numberOfReplicas": 2},
                "status": {"state": "attached", "robustness": "degraded"}}),
        );
        for (name, failed) in [("r-1", ""), ("r-2", "2026-12-08T01:00:00Z")] {
            add(
                &cluster,
                json!({"apiVersion": version, "kind": "Replica",
                    "metadata": {"name": name, "namespace": "longhorn-system",
                        "labels": {"longhornvolume": "pv-data"}},
                    "spec": {"active": true, "healthyAt": "2026-12-08T00:00:00Z",
                        "failedAt": failed, "nodeID": "vps-1"}}),
            );
        }
        let read = answer(&cluster).await;
        let longhorn = &rows(&read)[0]["storage"][0]["longhorn"];
        assert_eq!(longhorn["readyReplicas"], 1);
        assert_eq!(longhorn["nodes"], json!(["vps-1"]));

        cluster.update(|s| {
            s.forbidden_in_namespaces
                .insert("replicas.longhorn.io".to_owned());
        });
        let read = answer(&cluster).await;
        assert!(rows(&read)[0]["storage"][0].get("longhorn").is_none());
        assert_eq!(unread(&read), ["replicas"]);
        assert_eq!(read["unusedKnown"], true);
    }

    #[expect(clippy::unnecessary_wraps, reason = "a `ProxyAnswer`, which may fail")]
    fn store(_: &str) -> Result<Value, Status> {
        let series = |namespace: &str, name: &str, value: &str| {
            json!({"metric": {"__name__": format!("kubelet_volume_stats_{name}_bytes"),
                "namespace": namespace, "persistentvolumeclaim": "data"},
                "value": [1_760_000_000, value]})
        };
        Ok(
            json!({"status": "success", "data": {"resultType": "vector", "result": [
                series("blog", "capacity", "10"), series("blog", "used", "1"),
                series("blog", "available", "9"), series("shop", "capacity", "10"),
                series("shop", "used", "9"), series("shop", "available", "1"),
            ]}}),
        )
    }

    #[tokio::test]
    async fn how_full_each_disk_is_comes_from_one_query_or_says_why_not() {
        let cluster = shop(&["data"]);
        project(&cluster, "blog", &["data"]);
        assert_eq!(answer(&cluster).await["usageError"]["code"], 404);
        cluster.update(|s| {
            s.proxied.insert(
                "observability/vmsingle-vm-victoria-metrics-k8s-stack:8428".to_owned(),
                store,
            );
        });
        let answer = answer(&cluster).await;
        let used: Vec<_> = rows(&answer)
            .iter()
            .map(|row| row["usage"][0]["usedBytes"].clone())
            .collect();
        assert_eq!(used, [json!(1), json!(9)]);
        assert!(answer.get("usageError").is_none());
    }
}
