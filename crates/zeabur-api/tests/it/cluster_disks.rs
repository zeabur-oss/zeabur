//! The disks of the whole cluster and of each project against an in-memory cluster: whose each one
//! is, whether a Pod mounts it, where it is, and what is said when a list cannot be read.

#[cfg(test)]
mod tests {
    use axum::http::StatusCode;
    use serde_json::{Value, from_value, json};
    use zeabur_core::problem::Status;
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{Identity, NamespaceObjects, ServedResource};

    use crate::common::{app, send};

    /// Everything the page reads that says who uses a claim.
    const USERS: [(&str, &str, &str, &str); 12] = [
        ("", "v1", "pods", "Pod"),
        ("apps", "v1", "daemonsets", "DaemonSet"),
        ("apps", "v1", "deployments", "Deployment"),
        ("apps", "v1", "statefulsets", "StatefulSet"),
        ("batch", "v1", "cronjobs", "CronJob"),
        ("batch", "v1", "jobs", "Job"),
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

    async fn get(cluster: &MemoryCluster, path: &str) -> Value {
        let (status, body) = send(&app(cluster), "GET", path, None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body
    }

    /// The disks of the cluster, once each project has given the same ones for itself.
    async fn answer(cluster: &MemoryCluster) -> Value {
        let answer = get(cluster, "/api/v1/cluster/disks").await;
        for rows in rows(&answer).chunk_by(|a, b| a["namespace"] == b["namespace"]) {
            if rows[0]["project"] == false {
                continue;
            }
            let name = rows[0]["namespace"].as_str().unwrap();
            let of_cluster: Vec<Value> = rows.iter().map(disk).collect();
            let of_project = project_disks(cluster, name).await;
            let of_project: Vec<Value> = of_project.iter().map(disk).collect();
            assert_eq!(of_project, of_cluster, "{name}");
        }
        answer
    }

    async fn project_disks(cluster: &MemoryCluster, name: &str) -> Vec<Value> {
        let project = get(cluster, &format!("/api/v1/projects/{name}")).await;
        project["disks"].as_array().unwrap().clone()
    }

    /// What both lists say of a disk. Only a project's says which ones can be deleted.
    fn disk(row: &Value) -> Value {
        let mut used_by = row["usedBy"].clone();
        used_by.as_object_mut().unwrap().remove("removable");
        json!([
            row["key"],
            used_by,
            row["claims"],
            row["storageClass"],
            row["size"],
            row["node"]
        ])
    }

    /// The claims of the disks of `shop` that can be deleted.
    async fn removable(cluster: &MemoryCluster) -> Vec<String> {
        let disks = project_disks(cluster, "shop").await;
        (disks.iter())
            .filter(|disk| disk["usedBy"]["removable"] == true)
            .map(|disk| disk["claims"][0].as_str().unwrap().to_owned())
            .collect()
    }

    /// Refuses the lists of `resource`, of the cluster and of one namespace.
    fn refuse(cluster: &MemoryCluster, resource: &str) {
        cluster.update(|s| {
            s.forbidden_resources.insert(resource.to_owned());
            s.forbidden_in_namespaces.insert(resource.to_owned());
        });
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

    /// Whether a Pod mounts the first claim of the disk `at`; null when that is not known.
    fn mounted(answer: &Value, at: usize) -> Value {
        rows(answer)[at]["storage"][0]["mounted"].clone()
    }

    fn unread(answer: &Value) -> Vec<&str> {
        let errors = answer["errors"].as_array().unwrap();
        errors
            .iter()
            .map(|e| e["details"]["kind"].as_str().unwrap())
            .collect()
    }

    #[tokio::test]
    async fn a_claim_no_service_mounts_has_no_user_and_the_same_name_elsewhere_has_one() {
        let cluster = shop(&["data"]);
        project(&cluster, "blog", &["data"]);
        add(&cluster, deployment("web", "data", 1));
        let answer = answer(&cluster).await;
        assert_eq!(
            uses(&answer),
            found(&[("blog", "data", "other"), ("shop", "data", "service")])
        );
        assert_eq!(answer["errors"], json!([]));
    }

    #[tokio::test]
    async fn a_service_at_zero_replicas_is_the_user_of_its_disk() {
        let cluster = shop(&["files"]);
        add(&cluster, deployment("web", "files", 0));
        let answer = answer(&cluster).await;
        let row = &rows(&answer)[0];
        assert_eq!(row["usedBy"]["type"], "service");
        assert_eq!(row["usedBy"]["mountPath"], "/data");
        assert_eq!(row["usedBy"]["users"][0]["name"], "web");
        assert_eq!(row["size"], "5Gi");
        assert_eq!(mounted(&answer, 0), false);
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
    async fn the_runs_of_a_cron_job_are_not_users_of_its_disk() {
        let cluster = shop(&["now", "before"]);
        let run = |name: &str, claim: &str, owners: Value| {
            json!({"apiVersion": "batch/v1", "kind": "Job",
                "metadata": {"name": name, "namespace": "shop", "ownerReferences": owners},
                "spec": {"template": template(claim)}})
        };
        let nightly = json!([{"apiVersion": "batch/v1", "kind": "CronJob", "name": "nightly",
            "uid": "nightly", "controller": true}]);
        add(
            &cluster,
            json!({"apiVersion": "batch/v1", "kind": "CronJob",
                "metadata": {"name": "nightly", "namespace": "shop", "uid": "nightly"},
                "spec": {"schedule": "0 2 * * *",
                    "jobTemplate": {"spec": {"template": template("now")}}}}),
        );
        add(&cluster, run("nightly-2", "now", nightly.clone()));
        add(&cluster, run("nightly-1", "before", nightly));
        add(&cluster, run("import", "now", json!([])));
        let answer = answer(&cluster).await;
        assert_eq!(
            uses(&answer),
            found(&[("shop", "now", "service"), ("shop", "before", "other")])
        );
        let users = rows(&answer)[0]["usedBy"]["users"].as_array().unwrap();
        let names: Vec<_> = users.iter().map(|u| u["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["nightly", "import"]);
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
                ("shop", "data-other-0", "other"),
            ])
        );
        assert_eq!(
            rows(&answer)[0]["usedBy"]["users"][0]["dataStore"],
            "postgres"
        );
    }

    /// A mounted claim is that claim alone, and a claim template is its replicas' claims alone.
    #[tokio::test]
    async fn claims_with_similar_names_stay_separate_disks() {
        let cluster = shop(&["data", "data-db-0", "shared", "shared-web-0"]);
        add(&cluster, stateful_set("db", "postgres:18", None));
        let mut web = stateful_set("web", "nginx", None);
        web["spec"]["volumeClaimTemplates"] = json!([]);
        web["spec"]["template"] = template("shared");
        add(&cluster, web);
        assert_eq!(
            uses(&answer(&cluster).await),
            found(&[
                ("shop", "data-db-0", "service"),
                ("shop", "shared", "service"),
                ("shop", "data", "other"),
                ("shop", "shared-web-0", "other"),
            ])
        );
    }

    /// The StatefulSet mounts the claim `data` and makes claims from its template `data`.
    #[tokio::test]
    async fn a_claim_with_the_name_of_a_claim_template_is_a_disk_of_its_own() {
        let cluster = shop(&["data", "data-db-0"]);
        let mut db = stateful_set("db", "postgres:18", None);
        let pod = &mut db["spec"]["template"]["spec"];
        pod["volumes"] = json!([{"name": "seed", "persistentVolumeClaim": {"claimName": "data"}}]);
        pod["containers"][0]["volumeMounts"] = json!([{"name": "seed", "mountPath": "/seed"},
            {"name": "data", "mountPath": "/data"}]);
        add(&cluster, db);
        add(&cluster, deployment("web", "data", 1));
        let answer = answer(&cluster).await;
        assert_eq!(
            uses(&answer),
            found(&[
                ("shop", "data", "service"),
                ("shop", "data-db-0", "service")
            ])
        );
        let users = rows(&answer)[0]["usedBy"]["users"].as_array().unwrap();
        let names: Vec<_> = users.iter().map(|u| u["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["web", "db"]);
    }

    #[tokio::test]
    async fn a_disk_without_a_service_says_whether_an_unfinished_pod_mounts_it() {
        let cluster = shop(&["data"]);
        assert_eq!(mounted(&answer(&cluster).await, 0), false);

        let pod = |phase: &str| {
            let mut pod = template("data");
            pod["metadata"] = json!({"name": "shell", "namespace": "shop"});
            pod["status"] = json!({"phase": phase});
            from_value(pod).unwrap()
        };
        cluster.update(|s| s.objects.get_mut("shop").unwrap().pods = vec![pod("Running")]);
        let read = answer(&cluster).await;
        assert_eq!(uses(&read), found(&[("shop", "data", "other")]));
        assert_eq!(mounted(&read, 0), true);

        cluster.update(|s| s.objects.get_mut("shop").unwrap().pods = vec![pod("Succeeded")]);
        assert_eq!(mounted(&answer(&cluster).await, 0), false);
    }

    /// At zero replicas no Pod mounts it, and a claim an operator made is that operator's.
    #[tokio::test]
    async fn only_a_disk_that_nothing_uses_names_or_owns_can_be_deleted() {
        let cluster = shop(&["files", "imported", "old", "shell"]);
        add(&cluster, deployment("web", "files", 0));
        let mut init = deployment("seed", "none", 0);
        init["spec"]["template"]["spec"] = json!({"containers": [{"name": "c", "image": "nginx"}],
            "initContainers": [{"name": "i", "image": "nginx",
                "volumeMounts": [{"name": "d", "mountPath": "/data"}]}],
            "volumes": [{"name": "d", "persistentVolumeClaim": {"claimName": "imported"}}]});
        add(&cluster, init);
        let mut owned = claim_of("shop", "operator");
        owned["metadata"]["ownerReferences"] = json!([{"apiVersion": "example.com/v1",
            "kind": "Store", "name": "files", "uid": "1"}]);
        add(&cluster, owned);
        let mut pod = template("shell");
        pod["kind"] = json!("Pod");
        pod["metadata"] = json!({"name": "shell", "namespace": "shop"});
        add(&cluster, pod);
        assert_eq!(removable(&cluster).await, ["old"]);
    }

    #[tokio::test]
    async fn each_claim_template_without_a_claim_is_a_disk_of_the_size_it_asks_for() {
        let cluster = shop(&["old"]);
        add(&cluster, stateful_set("db", "postgres:18", None));
        add(&cluster, stateful_set("cache", "redis:8", None));
        let read = answer(&cluster).await;
        let keys: Vec<_> = rows(&read).iter().map(|row| row["key"].clone()).collect();
        assert_eq!(
            keys,
            ["StatefulSet/cache/data", "StatefulSet/db/data", "old"]
        );
        assert_eq!(rows(&read)[0]["size"], "8Gi");
        assert_eq!(rows(&read)[0]["claims"], json!([]));
    }

    #[tokio::test]
    async fn a_disk_says_since_when_no_pod_uses_it_until_one_mounts_it() {
        let cluster = shop(&["old"]);
        let mut unused = claim_of("shop", "unused");
        unused["status"]["conditions"] = json!([{"type": "Unused", "status": "True",
            "reason": "NoPodsUsingPVC", "lastTransitionTime": "2026-12-03T08:00:00Z"}]);
        add(&cluster, unused);
        let since = |answer: &Value| -> Vec<Value> {
            let disks = rows(answer).iter();
            disks
                .map(|row| row["storage"][0]["unusedSince"].clone())
                .collect()
        };
        let read = answer(&cluster).await;
        assert_eq!(since(&read), [Value::Null, json!("2026-12-03T08:00:00Z")]);

        let mut shell = template("unused");
        shell["apiVersion"] = json!("v1");
        shell["kind"] = json!("Pod");
        shell["metadata"] = json!({"name": "shell", "namespace": "shop"});
        shell["status"] = json!({"phase": "Running"});
        add(&cluster, shell);
        assert_eq!(since(&answer(&cluster).await), [Value::Null, Value::Null]);
    }

    #[tokio::test]
    async fn the_claims_of_a_paused_database_are_one_disk_with_its_name_and_engine() {
        let cluster = shop(&[]);
        serve_all(&cluster);
        add(
            &cluster,
            json!({"apiVersion": "postgresql.cnpg.io/v1", "kind": "Cluster",
                "metadata": {"name": "main", "namespace": "shop", "uid": "main",
                    "annotations": {"cnpg.io/hibernation": "on"}},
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
        assert_eq!(mounted(&answer, 0), false);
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
    async fn a_percona_postgresql_disk_is_shown_once_by_its_claims() {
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
    async fn the_disks_of_cluster_components_have_no_project() {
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
        refuse(&cluster, "persistentvolumeclaims");
        let answer = get(&cluster, "/api/v1/cluster/disks").await;
        assert_eq!(project_disks(&cluster, "shop").await, [Value::Null; 0]);
        assert_eq!(answer["disks"]["error"]["code"], 403);
        assert_eq!(
            answer["disks"]["error"]["denied"]["resource"],
            "persistentvolumeclaims"
        );
    }

    #[tokio::test]
    async fn a_refused_list_of_users_is_named_and_no_disk_is_offered_for_deletion() {
        for (group, _, plural, _) in USERS {
            let cluster = shop(&["data"]);
            serve_all(&cluster);
            assert_eq!(removable(&cluster).await, ["data"]);
            let resource = format!("{plural}.{group}");
            refuse(&cluster, resource.trim_end_matches('.'));
            let answer = answer(&cluster).await;
            assert_eq!(uses(&answer), found(&[("shop", "data", "other")]));
            assert_eq!(unread(&answer), [plural]);
            assert_eq!(removable(&cluster).await, [""; 0], "{plural}");
            let known = if plural == "pods" {
                Value::Null
            } else {
                json!(false)
            };
            assert_eq!(mounted(&answer, 0), known, "{plural}");
        }
    }

    #[tokio::test]
    async fn a_cut_list_of_pods_is_named_and_says_only_which_disks_have_one() {
        let cluster = shop(&["data", "work"]);
        for n in 0..=5_000 {
            let mut pod = template("data");
            pod["metadata"] = json!({"name": format!("a-{n}"), "namespace": "shop"});
            cluster.update(|s| {
                let shop = s.objects.get_mut("shop").unwrap();
                shop.pods.push(from_value(pod).unwrap());
            });
        }
        let answer = answer(&cluster).await;
        assert_eq!(unread(&answer), ["pods"]);
        assert_eq!(mounted(&answer, 0), true);
        assert_eq!(mounted(&answer, 1), Value::Null);
    }

    #[tokio::test]
    async fn a_cut_list_of_claims_says_so() {
        let cluster = shop(&[]);
        for n in 0..=5_000 {
            add(&cluster, claim_of("shop", &format!("data-{n}")));
        }
        let answer = get(&cluster, "/api/v1/cluster/disks").await;
        assert_eq!(answer["partial"], true);
    }

    /// These say where a disk is and what it is called, not who uses it.
    #[tokio::test]
    async fn a_refused_list_that_names_no_claim_is_named() {
        for (refused, kind) in [
            ("persistentvolumes", "persistentvolumes"),
            ("storageclasses.storage.k8s.io", "storageclasses"),
            ("namespaces", "namespaces"),
        ] {
            let cluster = shop(&["data"]);
            volume(&cluster, "data");
            refuse(&cluster, refused);
            let answer = answer(&cluster).await;
            assert_eq!(uses(&answer), found(&[("shop", "data", "other")]));
            assert_eq!(unread(&answer), [kind]);
            assert_eq!(removable(&cluster).await, ["data"], "{kind}");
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
