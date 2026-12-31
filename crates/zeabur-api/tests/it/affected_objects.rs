//! Which related objects a change reaches, against an in-memory cluster: by uid and owner
//! references, so an object that only has the same name stays; and what the plan says when the
//! person cannot see all of them.

#[cfg(test)]
mod tests {
    use axum::http::StatusCode;
    use serde_json::{Value, json};
    use zeabur_kube::memory::MemoryCluster;
    use zeabur_kube::{SecretSummary, ServedResource};

    use crate::common::{app, apply_body, send};
    use crate::support::planned_and_applied;
    use crate::volume_restores::tests as disks;
    use crate::writes::tests::{
        cluster, delete_web_with_flags, with_flags, with_mongodb, with_postgres,
    };

    async fn plan(cluster: &MemoryCluster, changes: &Value) -> (StatusCode, Value) {
        let body = json!({"changes": changes});
        send(
            &app(cluster),
            "POST",
            "/api/v1/projects/shop/plan",
            Some(&body),
        )
        .await
    }

    async fn planned(cluster: &MemoryCluster, changes: &Value) -> Value {
        let (status, body) = plan(cluster, changes).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body
    }

    fn delete(group: &str, version: &str, resource: &str, name: &str) -> Value {
        json!([{"op": "delete", "name": name, "owned": true,
            "resource": {"group": group, "version": version, "resource": resource}}])
    }

    fn serve(cluster: &MemoryCluster, group: &str, version: &str, resource: &str, kind: &str) {
        cluster.update(|s| {
            s.served.push(ServedResource::readable(
                group, version, resource, kind, true,
            ));
        });
    }

    fn add(cluster: &MemoryCluster, object: Value) {
        cluster.update(|s| s.dynamic.push(serde_json::from_value(object).unwrap()));
    }

    fn claim(cluster: &MemoryCluster, name: &str) {
        cluster.update(|s| {
            s.objects
                .get_mut("shop")
                .unwrap()
                .persistent_volume_claims
                .push(
                    serde_json::from_value(json!({
                        "metadata": {"name": name, "namespace": "shop",
                            "uid": format!("u-{name}"), "resourceVersion": "20"},
                        "spec": {"accessModes": ["ReadWriteOnce"],
                            "resources": {"requests": {"storage": "1Gi"}}}
                    }))
                    .unwrap(),
                );
        });
    }

    /// A StatefulSet of two replicas with one claim for each of `templates`.
    fn stateful_set(
        cluster: &MemoryCluster,
        name: &str,
        owner: Option<(&str, &str, &str, &str)>,
        templates: &[&str],
    ) {
        let owners: Vec<Value> = owner
            .iter()
            .map(|(api, kind, name, uid)| {
                json!({"apiVersion": api, "kind": kind, "name": name, "uid": uid,
                    "controller": true})
            })
            .collect();
        let templates: Vec<Value> = templates
            .iter()
            .map(|t| {
                json!({"metadata": {"name": t}, "spec": {"accessModes": ["ReadWriteOnce"],
                    "resources": {"requests": {"storage": "1Gi"}}}})
            })
            .collect();
        cluster.update(|s| {
            s.objects.get_mut("shop").unwrap().stateful_sets.push(
                serde_json::from_value(json!({
                    "metadata": {"name": name, "namespace": "shop", "uid": format!("u-{name}"),
                        "resourceVersion": "8", "ownerReferences": owners},
                    "spec": {"replicas": 2, "serviceName": name,
                        "selector": {"matchLabels": {"app": name}},
                        "template": {"metadata": {"labels": {"app": name}},
                            "spec": {"containers": [{"name": "app", "image": "example/app:1"}]}},
                        "volumeClaimTemplates": templates}
                }))
                .unwrap(),
            );
        });
    }

    /// The `(kind, name)` of each object that `planned` deletes.
    fn deletes(planned: &Value) -> Vec<(&str, &str)> {
        planned["objects"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|o| o["write"]["type"] == "delete")
            .map(|o| {
                let text = |key: &str| o["target"][key].as_str().unwrap();
                (text("kind"), text("name"))
            })
            .collect()
    }

    fn warnings<'a>(planned: &'a Value, kind: &str) -> Vec<&'a Value> {
        planned["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|w| w["type"] == kind)
            .collect()
    }

    fn claims_left(cluster: &MemoryCluster) -> Vec<String> {
        cluster
            .inspect(|s| {
                s.objects["shop"]
                    .persistent_volume_claims
                    .iter()
                    .filter_map(|c| c.metadata.name.clone())
                    .collect()
            })
            .unwrap()
    }

    /// The names of the custom resources that are left.
    fn left(cluster: &MemoryCluster) -> Vec<String> {
        cluster
            .inspect(|s| {
                s.dynamic
                    .iter()
                    .filter_map(|o| o.metadata.name.clone())
                    .collect()
            })
            .unwrap()
    }

    /// Given a PostgreSQL and a MySQL database that are both named pg, so their
    /// backup settings have one name too, when the MySQL one is deleted, then the backup schedule
    /// and the backup storage of the PostgreSQL one stay, and a Secret that nothing leads to stays
    /// by name.
    #[tokio::test]
    async fn a_database_does_not_take_what_was_made_for_one_of_the_same_name() {
        let cluster = cluster();
        with_postgres(&cluster);
        for (group, version, resource, kind) in [
            (
                "moco.cybozu.com",
                "v1beta2",
                "mysqlclusters",
                "MySQLCluster",
            ),
            (
                "moco.cybozu.com",
                "v1beta2",
                "backuppolicies",
                "BackupPolicy",
            ),
            ("barmancloud.cnpg.io", "v1", "objectstores", "ObjectStore"),
            ("", "v1", "secrets", "Secret"),
        ] {
            serve(&cluster, group, version, resource, kind);
        }
        let labels = json!({"zeabur.com/database": "pg"});
        for (api, kind, name, labels, spec) in [
            (
                "moco.cybozu.com/v1beta2",
                "MySQLCluster",
                "pg",
                json!({}),
                json!({"backupPolicyName": "pg-backups"}),
            ),
            (
                "moco.cybozu.com/v1beta2",
                "BackupPolicy",
                "pg-backups",
                labels.clone(),
                json!({"jobConfig": {"env": [{"secretKeyRef": {"name": "pg-backup-keys"}}]}}),
            ),
            (
                "barmancloud.cnpg.io/v1",
                "ObjectStore",
                "pg-backups",
                labels.clone(),
                json!({"configuration": {"s3Credentials": {"accessKeyId": {"name": "pg-s3"}}}}),
            ),
            ("v1", "Secret", "pg-backup-keys", labels.clone(), json!({})),
            ("v1", "Secret", "pg-s3", labels.clone(), json!({})),
            ("v1", "Secret", "pg-notes", labels, json!({})),
        ] {
            add(
                &cluster,
                json!({"apiVersion": api, "kind": kind, "spec": spec, "metadata": {
                    "name": name, "namespace": "shop", "uid": format!("u-{kind}-{name}"),
                    "resourceVersion": "9", "labels": labels}}),
            );
        }
        cluster.update(|s| {
            let postgres = s.dynamic.iter_mut().find(|o| {
                o.metadata.name.as_deref() == Some("pg")
                    && o.types.as_ref().is_some_and(|t| t.kind == "Cluster")
            });
            postgres.unwrap().data["spec"]["plugins"] =
                json!([{"parameters": {"barmanObjectName": "pg-backups"}}]);
        });

        let request = delete("moco.cybozu.com", "v1beta2", "mysqlclusters", "pg");
        let planned = planned_and_applied(&app(&cluster), "shop", request).await;
        assert_eq!(
            deletes(&planned),
            [
                ("MySQLCluster", "pg"),
                ("Secret", "pg-backup-keys"),
                ("BackupPolicy", "pg-backups"),
            ]
        );
        let mut left = left(&cluster);
        left.sort_unstable();
        assert_eq!(left, ["pg", "pg-backups", "pg-daily", "pg-notes", "pg-s3"]);
        let stays = warnings(&planned, "stays");
        let notes = stays.iter().any(|w| w["object"]["name"] == "pg-notes");
        assert!(notes, "{planned}");
    }

    fn with_mariadb(cluster: &MemoryCluster) {
        for (resource, kind) in [("mariadbs", "MariaDB"), ("maxscales", "MaxScale")] {
            serve(cluster, "k8s.mariadb.com", "v1alpha1", resource, kind);
        }
        add(
            cluster,
            json!({"apiVersion": "k8s.mariadb.com/v1alpha1", "kind": "MariaDB",
                "metadata": {"name": "db", "namespace": "shop", "uid": "u-mariadb",
                    "resourceVersion": "9"}, "spec": {}}),
        );
        add(
            cluster,
            json!({"apiVersion": "k8s.mariadb.com/v1alpha1", "kind": "MaxScale",
                "metadata": {"name": "db-maxscale", "namespace": "shop", "uid": "u-maxscale",
                    "resourceVersion": "9", "ownerReferences": [{
                        "apiVersion": "k8s.mariadb.com/v1alpha1", "kind": "MariaDB", "name": "db",
                        "uid": "u-mariadb", "controller": true}]}, "spec": {}}),
        );
        let api = "k8s.mariadb.com/v1alpha1";
        let owner = Some((api, "MariaDB", "db", "u-mariadb"));
        stateful_set(cluster, "db", owner, &["storage"]);
        let owner = Some((api, "MaxScale", "db-maxscale", "u-maxscale"));
        stateful_set(cluster, "db-maxscale", owner, &["storage"]);
    }

    /// Given a MariaDB with a `MaxScale`, whose StatefulSet the `MaxScale` owns, when the MariaDB
    /// is deleted, then the claims of both go, each named, and no other.
    #[tokio::test]
    async fn a_mariadb_takes_the_claims_of_its_maxscale() {
        let cluster = cluster();
        with_mariadb(&cluster);
        for name in [
            "storage-db-0",
            "storage-db-1",
            "storage-db-maxscale-0",
            "storage-db-maxscale-1",
            "storage-other-maxscale-0",
        ] {
            claim(&cluster, name);
        }
        let request = delete("k8s.mariadb.com", "v1alpha1", "mariadbs", "db");
        let planned = planned_and_applied(&app(&cluster), "shop", request).await;
        let lost: Vec<&Value> = warnings(&planned, "claimDataMayBeLost")
            .into_iter()
            .map(|w| &w["claim"])
            .collect();
        assert_eq!(
            lost,
            [
                "storage-db-0",
                "storage-db-1",
                "storage-db-maxscale-0",
                "storage-db-maxscale-1"
            ]
        );
        assert_eq!(claims_left(&cluster), ["storage-other-maxscale-0"]);
    }

    /// Given a person who may not list claims, when they delete a MariaDB or a StatefulSet, then
    /// the plan names the claims that stay.
    #[tokio::test]
    async fn a_person_who_cannot_list_claims_is_told_which_stay() {
        let cluster = cluster();
        with_mariadb(&cluster);
        stateful_set(&cluster, "queue", None, &["data", "logs"]);
        cluster.update(|s| {
            s.forbidden_in_namespaces
                .insert("persistentvolumeclaims".to_owned());
        });
        let request = delete("k8s.mariadb.com", "v1alpha1", "mariadbs", "db");
        let body = planned(&cluster, &request).await;
        assert_eq!(
            warnings(&body, "claimsUnlisted"),
            [
                &json!({"type": "claimsUnlisted", "target": {"kind": "MariaDB", "name": "db"},
                "claims": ["storage-db-0", "storage-db-1", "storage-db-maxscale-0",
                    "storage-db-maxscale-1"]})
            ]
        );
        let body = planned(&cluster, &delete("apps", "v1", "statefulsets", "queue")).await;
        assert_eq!(
            warnings(&body, "claimsUnlisted"),
            [
                &json!({"type": "claimsUnlisted", "target": {"kind": "StatefulSet", "name": "queue"},
                "claims": ["data-queue-0", "data-queue-1", "logs-queue-0", "logs-queue-1"]})
            ]
        );
        let body = planned(&cluster, &delete("apps", "v1", "deployments", "web")).await;
        assert!(warnings(&body, "claimsUnlisted").is_empty(), "{body}");
    }

    /// Given a person who may not list claims, when they delete a MOCO MySQL, which owns its
    /// claims, then the plan does not say that they stay.
    #[tokio::test]
    async fn the_claims_that_a_database_owns_are_not_said_to_stay() {
        let cluster = cluster();
        let api = "moco.cybozu.com/v1beta2";
        serve(
            &cluster,
            "moco.cybozu.com",
            "v1beta2",
            "mysqlclusters",
            "MySQLCluster",
        );
        add(
            &cluster,
            json!({"apiVersion": api, "kind": "MySQLCluster",
                "metadata": {"name": "my", "namespace": "shop", "uid": "u-my",
                    "resourceVersion": "9"}, "spec": {}}),
        );
        let owner = Some((api, "MySQLCluster", "my", "u-my"));
        stateful_set(&cluster, "moco-my", owner, &["mysql-data"]);
        cluster.update(|s| {
            s.forbidden_in_namespaces
                .insert("persistentvolumeclaims".to_owned());
        });
        let request = delete("moco.cybozu.com", "v1beta2", "mysqlclusters", "my");
        let body = planned(&cluster, &request).await;
        assert!(warnings(&body, "claimsUnlisted").is_empty(), "{body}");
    }

    /// Given a StatefulSet with two claims for each replica, when one claim grows, then only it
    /// changes; when the StatefulSet is deleted with one claim, then the others stay and are named.
    #[tokio::test]
    async fn each_of_two_claims_of_a_stateful_set_is_changed_alone() {
        let cluster = cluster();
        stateful_set(&cluster, "queue", None, &["data", "logs"]);
        for name in [
            "data-queue-0",
            "data-queue-1",
            "logs-queue-0",
            "logs-queue-1",
        ] {
            claim(&cluster, name);
        }
        let grow = json!([{"op": "expandVolume", "claim": "data-queue-0", "size": "2Gi"}]);
        let body = planned(&cluster, &grow).await;
        assert_eq!(body["objects"].as_array().unwrap().len(), 1, "{body}");
        assert_eq!(body["objects"][0]["target"]["name"], "data-queue-0");

        let mut request = delete("apps", "v1", "statefulsets", "queue");
        request[0]["with"] = json!([{"kind": "PersistentVolumeClaim", "name": "logs-queue-1"}]);
        let body = planned_and_applied(&app(&cluster), "shop", request).await;
        assert_eq!(
            claims_left(&cluster),
            ["data-queue-0", "data-queue-1", "logs-queue-0"]
        );
        let stays: Vec<&Value> = warnings(&body, "stays")
            .into_iter()
            .map(|w| &w["object"]["name"])
            .collect();
        assert_eq!(stays, ["data-queue-0", "data-queue-1", "logs-queue-0"]);
    }

    /// Given web reviewed for deletion with the ConfigMap flags, when flags is deleted and made
    /// again before the apply, then the apply is refused before web is deleted.
    #[tokio::test]
    async fn a_dependent_made_again_after_the_review_stops_the_deletion_before_it_starts() {
        let cluster = cluster();
        with_flags(&cluster);
        let request = delete_web_with_flags();
        let body = planned(&cluster, &request["changes"]).await;
        cluster.update(|s| {
            let maps = &mut s.objects.get_mut("shop").unwrap().config_maps;
            maps[0].metadata.uid = Some("u-later".to_owned());
        });
        let (status, problem) = send(
            &app(&cluster),
            "POST",
            "/api/v1/projects/shop/apply",
            Some(&apply_body(&request["changes"], &body)),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{problem}");
        assert_eq!(cluster.inspect(|s| s.writes.len()), Some(0));
    }

    /// Given a row that shows web as it was, when web was deleted and made again, then its
    /// deletion is refused and says so.
    #[tokio::test]
    async fn a_row_of_a_replaced_object_does_not_delete_the_new_one() {
        let cluster = cluster();
        with_flags(&cluster);
        let mut request = delete("apps", "v1", "deployments", "web");
        request[0]["uid"] = json!("u-web");
        planned(&cluster, &request).await;
        request[0]["uid"] = json!("u-web-before");
        let (status, problem) = plan(&cluster, &request).await;
        assert_eq!(status, StatusCode::CONFLICT, "{problem}");
        assert_eq!(problem["summary"]["key"], "problem.summary.delete.replaced");

        // The page has the uid to send.
        let (_, project) = send(&app(&cluster), "GET", "/api/v1/projects/shop", None).await;
        let mut services = project["services"].as_array().unwrap().iter();
        let web = services.find(|s| s["name"] == "web").unwrap();
        assert_eq!(web["origin"]["uid"], "u-web");
    }

    fn with_certificates(cluster: &MemoryCluster) {
        serve(
            cluster,
            "cert-manager.io",
            "v1",
            "certificates",
            "Certificate",
        );
        let ingress = |secrets: [&str; 2]| {
            let tls =
                secrets.map(|s| json!({"hosts": [format!("{s}.example.com")], "secretName": s}));
            json!({"apiVersion": "networking.k8s.io/v1", "kind": "Ingress",
                "metadata": {"name": "web", "namespace": "shop", "uid": "u-ingress",
                    "resourceVersion": "5"},
                "spec": {"tls": tls, "rules": []}})
        };
        cluster.update(|s| {
            let objects = s.objects.get_mut("shop").unwrap();
            let ingress = serde_json::from_value(ingress(["issued", "by-hand"])).unwrap();
            objects.ingresses.push(ingress);
            for name in ["issued", "by-hand"] {
                objects.secrets.push(SecretSummary {
                    secret: serde_json::from_value(json!({"metadata": {"name": name,
                        "namespace": "shop", "uid": format!("u-{name}-secret"),
                        "resourceVersion": "6", "ownerReferences": [{
                            "apiVersion": "cert-manager.io/v1", "kind": "Certificate",
                            "name": name, "uid": format!("u-{name}"), "controller": true}]}}))
                    .unwrap(),
                    key_count: 2,
                });
            }
        });
        for (name, owners) in [
            (
                "issued",
                json!([{"apiVersion": "networking.k8s.io/v1", "kind": "Ingress", "name": "web",
                    "uid": "u-ingress", "controller": true}]),
            ),
            ("by-hand", json!([])),
        ] {
            add(
                cluster,
                json!({"apiVersion": "cert-manager.io/v1", "kind": "Certificate",
                    "metadata": {"name": name, "namespace": "shop", "uid": format!("u-{name}"),
                        "resourceVersion": "7", "ownerReferences": owners},
                    "spec": {"secretName": name}}),
            );
        }
    }

    /// Given an Ingress with a Certificate that cert-manager made for it and one that a person
    /// made, when the Ingress is deleted, then only the first and its Secret go with it; when the
    /// Ingress was made again since, neither does.
    #[tokio::test]
    async fn an_ingress_takes_only_the_certificates_it_owns() {
        let cluster = cluster();
        with_certificates(&cluster);
        let request = json!([{"op": "delete", "name": "web", "resource": {
            "group": "networking.k8s.io", "version": "v1", "resource": "ingresses"}}]);
        let body = planned(&cluster, &request).await;
        let went = warnings(&body, "deletesDependents");
        assert_eq!(
            went[0]["dependents"],
            json!([{"kind": "Certificate", "name": "issued"}, {"kind": "Secret", "name": "issued"}])
        );
        cluster.update(|s| {
            let ingresses = &mut s.objects.get_mut("shop").unwrap().ingresses;
            ingresses[0].metadata.uid = Some("u-again".to_owned());
        });
        let body = planned(&cluster, &request).await;
        assert!(warnings(&body, "deletesDependents").is_empty(), "{body}");
    }

    /// Given an Ingress, when its password and its allowed addresses are set in one plan, then it
    /// uses both; when it is made again under its name, then its deletion takes neither what the
    /// earlier one owned nor its maintenance Ingress.
    #[tokio::test]
    async fn several_edits_of_an_ingress_stay_together_and_belong_to_it_alone() {
        let cluster = cluster();
        serve(
            &cluster,
            "traefik.io",
            "v1alpha1",
            "middlewares",
            "Middleware",
        );
        cluster.update(|s| {
            let ingresses = &mut s.objects.get_mut("shop").unwrap().ingresses;
            for (name, uid, owners) in [
                ("web", "u-ingress", json!([])),
                (
                    "web-maintenance",
                    "u-maintenance",
                    json!([{"apiVersion": "networking.k8s.io/v1", "kind": "Ingress",
                        "name": "web", "uid": "u-ingress", "controller": true}]),
                ),
            ] {
                ingresses.push(
                    serde_json::from_value(json!({
                        "metadata": {"name": name, "namespace": "shop", "uid": uid,
                            "resourceVersion": "5", "ownerReferences": owners},
                        "spec": {"ingressClassName": "traefik", "rules": [{
                            "host": format!("{name}.example.com"),
                            "http": {"paths": [{"path": "/", "pathType": "Prefix", "backend": {
                                "service": {"name": "web", "port": {"number": 80}}}}]}}]}
                    }))
                    .unwrap(),
                );
            }
        });
        let route = json!({"kind": "Ingress", "name": "web"});
        let edits = json!([
            {"op": "basicAuth", "route": route,
                "user": {"username": "ops", "password": "correct horse"}},
            {"op": "ipAllow", "route": route, "enabled": true, "cidrs": ["192.0.2.0/24"]}
        ]);
        planned_and_applied(&app(&cluster), "shop", edits).await;
        let used = cluster
            .inspect(|s| {
                let ingress = &s.objects["shop"].ingresses[0].metadata;
                let all = ingress.annotations.clone().unwrap_or_default();
                all["traefik.ingress.kubernetes.io/router.middlewares"].clone()
            })
            .unwrap();
        for made in left(&cluster) {
            assert!(used.contains(&made), "{made} is not in {used}");
        }
        assert_eq!(used.split(',').count(), 2, "{used}");

        let request = json!([{"op": "delete", "name": "web", "resource": {
            "group": "networking.k8s.io", "version": "v1", "resource": "ingresses"}}]);
        let went = |body: &Value| {
            warnings(body, "deletesDependents")
                .iter()
                .any(|w| w.to_string().contains("web-maintenance"))
        };
        assert!(went(&planned(&cluster, &request).await));
        cluster.update(|s| {
            let ingresses = &mut s.objects.get_mut("shop").unwrap().ingresses;
            ingresses[0].metadata.uid = Some("u-again".to_owned());
        });
        assert!(!went(&planned(&cluster, &request).await));
    }

    /// Given a CronJob made again under the name of one whose run still ends, when it is deleted,
    /// then the plan lists its own run alone.
    #[tokio::test]
    async fn a_cron_job_made_again_does_not_take_the_runs_of_the_earlier_one() {
        let cluster = cluster();
        let spec = json!({"template": {"spec": {"restartPolicy": "Never",
            "containers": [{"name": "app", "image": "example/app:1"}]}}});
        cluster.update(|s| {
            let objects = s.objects.get_mut("shop").unwrap();
            objects.cron_jobs.push(
                serde_json::from_value(json!({
                    "metadata": {"name": "nightly", "namespace": "shop", "uid": "u-second",
                        "resourceVersion": "8"},
                    "spec": {"schedule": "0 3 * * *", "jobTemplate": {"spec": spec}}
                }))
                .unwrap(),
            );
            for (name, owner) in [("nightly-1", "u-first"), ("nightly-2", "u-second")] {
                objects.jobs.push(
                    serde_json::from_value(json!({
                        "metadata": {"name": name, "namespace": "shop", "uid": format!("u-{name}"),
                            "ownerReferences": [{"apiVersion": "batch/v1", "kind": "CronJob",
                                "name": "nightly", "uid": owner, "controller": true}]},
                        "spec": spec
                    }))
                    .unwrap(),
                );
            }
        });
        let body = planned(&cluster, &delete("batch", "v1", "cronjobs", "nightly")).await;
        assert_eq!(
            warnings(&body, "deletesDependents")[0]["dependents"],
            json!([{"kind": "Job", "name": "nightly-2"}])
        );
    }

    /// Given a MongoDB whose claims the operator deletes, by their labels, when it is deleted, then
    /// the plan lists a claim of a replica set that is no longer in its spec, and the Secret of its
    /// users.
    #[tokio::test]
    async fn a_mongodb_lists_all_that_its_operator_deletes() {
        let cluster = cluster();
        with_mongodb(&cluster, &json!(["percona.com/delete-psmdb-pvc"]));
        cluster.update(|s| {
            s.dynamic[0].data["spec"]["secrets"] = json!({"users": "mongo-users"});
            let objects = s.objects.get_mut("shop").unwrap();
            let mut old = objects.persistent_volume_claims[0].clone();
            old.metadata.name = Some("mongod-data-mongo-rs1-0".to_owned());
            old.metadata.uid = Some("u-old".to_owned());
            objects.persistent_volume_claims.push(old);
            objects.secrets.push(SecretSummary {
                secret: serde_json::from_value(json!({"metadata": {"name": "mongo-users",
                    "namespace": "shop", "uid": "u-users", "resourceVersion": "4"}}))
                .unwrap(),
                key_count: 2,
            });
        });
        let request = delete("psmdb.percona.com", "v1", "perconaservermongodbs", "mongo");
        let body = planned(&cluster, &request).await;
        let went = &warnings(&body, "deletesDependents")[0]["dependents"];
        for object in [
            json!({"kind": "PersistentVolumeClaim", "name": "mongod-data-mongo-rs1-0"}),
            json!({"kind": "Secret", "name": "mongo-users"}),
        ] {
            assert!(went.as_array().unwrap().contains(&object), "{went}");
        }
    }

    /// Given a service with scratch space, when it is paused, then the plan says the scratch space
    /// is emptied; a StatefulSet that deletes the claims of removed replicas says that too.
    #[tokio::test]
    async fn a_pause_says_which_data_goes() {
        let cluster = cluster();
        stateful_set(&cluster, "queue", None, &["data"]);
        cluster.update(|s| {
            let objects = s.objects.get_mut("shop").unwrap();
            let spec = objects.deployments[0]
                .spec
                .as_mut()
                .and_then(|s| s.template.spec.as_mut())
                .unwrap();
            spec.volumes = Some(vec![
                serde_json::from_value(json!({"name": "cache", "emptyDir": {}})).unwrap(),
            ]);
            spec.containers[0].volume_mounts = Some(vec![
                serde_json::from_value(json!({"name": "cache", "mountPath": "/cache"})).unwrap(),
            ]);
        });
        let pause = |kind: &str, name: &str| {
            json!([{"op": "scale", "replicas": 0,
            "workload": {"kind": kind, "name": name}}])
        };
        let body = planned(&cluster, &pause("Deployment", "web")).await;
        assert_eq!(
            body["preview"]["dataLoss"],
            json!([{"kind": "emptyDir", "workload": {"kind": "Deployment", "name": "web"},
                "volume": "cache", "mountPaths": ["/cache"]}])
        );

        let body = planned(&cluster, &pause("StatefulSet", "queue")).await;
        assert_eq!(body["preview"]["dataLoss"], json!([]), "{body}");
        cluster.update(|s| {
            let sets = &mut s.objects.get_mut("shop").unwrap().stateful_sets;
            sets[0]
                .spec
                .as_mut()
                .unwrap()
                .persistent_volume_claim_retention_policy =
                Some(serde_json::from_value(json!({"whenScaled": "Delete"})).unwrap());
        });
        let body = planned(&cluster, &pause("StatefulSet", "queue")).await;
        assert_eq!(
            body["preview"]["dataLoss"][0]["kind"],
            "claimsOfStatefulSet"
        );
    }

    /// Given a claim made again under the name of a deleted one, when its backups are read, then
    /// the backups of the earlier claim do not count as its own, and stay offered as what they are.
    #[tokio::test]
    async fn a_claim_made_again_does_not_count_the_backups_of_the_earlier_one() {
        let endpoint = "http://seaweedfs:8333";
        let repository = format!("s3:{endpoint}/backups/shop/data");
        let snapshot = |id: &str, date: &str| disks::snapshot(id, date, &repository, "/data/data");
        let cluster = disks::k8up(vec![
            disks::schedule(endpoint),
            serde_json::from_value(json!({
                "apiVersion": "k8up.io/v1", "kind": "Backup",
                "metadata": {"name": "data-backup-1", "namespace": "shop",
                    "creationTimestamp": "2026-10-24T03:00:00Z"},
                "spec": {"backend": {"s3": {"endpoint": endpoint, "bucket": "backups/shop/data"}}},
                "status": {"conditions": [{"type": "Completed", "status": "True",
                    "reason": "Succeeded", "message": "",
                    "lastTransitionTime": "2026-10-24T03:01:00Z"}]}
            }))
            .unwrap(),
            snapshot("aaaaaaaa1111", "2026-10-24T03:00:00Z"),
        ]);
        cluster.update(|s| {
            let meta = &mut s.objects.get_mut("shop").unwrap().persistent_volume_claims[0].metadata;
            meta.creation_timestamp =
                Some(serde_json::from_value(json!("2026-10-25T00:00:00Z")).unwrap());
            meta.annotations = Some([("k8up.io/backup".to_owned(), "true".to_owned())].into());
            meta.labels = Some([("zeabur.com/backup-volume".to_owned(), "data".to_owned())].into());
        });
        let coverage = async || {
            let (_, body) =
                send(&app(&cluster), "GET", "/api/v1/projects/shop/backups", None).await;
            body["coverage"]
                .as_array()
                .unwrap()
                .iter()
                .find(|c| c["target"]["name"] == "data")
                .unwrap()
                .clone()
        };
        let before = coverage().await;
        assert_eq!(before["backedUp"], false, "{before}");
        assert_eq!(before["restorableTo"], Value::Null, "{before}");

        cluster.update(|s| {
            s.dynamic
                .push(snapshot("bbbbbbbb2222", "2026-10-26T03:00:00Z"));
        });
        let after = coverage().await;
        assert_eq!(after["restorableTo"], "2026-10-26T03:00:00Z", "{after}");
        let (_, read) = send(
            &app(&cluster),
            "GET",
            "/api/v1/projects/shop/volumes/data/restores",
            None,
        )
        .await;
        let listed: Vec<(&Value, &Value)> = read["snapshots"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| (&s["id"], &s["beforeClaim"]))
            .collect();
        assert_eq!(
            listed,
            [
                (&json!("bbbbbbbb2222"), &Value::Null),
                (&json!("aaaaaaaa1111"), &json!(true))
            ]
        );
    }

    /// Given a disk with a backup schedule and pod settings that a person made, when the service is
    /// deleted with the disk, then both stay.
    #[tokio::test]
    async fn a_deleted_disk_leaves_the_backup_settings_a_person_made() {
        let cluster = disks::with_snapshot();
        add(
            &cluster,
            json!({"apiVersion": "k8up.io/v1", "kind": "PodConfig",
                "metadata": {"name": "nightly", "namespace": "shop", "uid": "u-pod-config"},
                "spec": {}}),
        );
        cluster.update(|s| {
            let objects = s.objects.get_mut("shop").unwrap();
            objects.deployments[0].metadata.uid = Some("u-web".to_owned());
            objects.deployments[0].metadata.resource_version = Some("3".to_owned());
            objects.persistent_volume_claims[0]
                .metadata
                .resource_version = Some("4".to_owned());
            let spec = objects.deployments[0]
                .spec
                .as_mut()
                .and_then(|s| s.template.spec.as_mut())
                .unwrap();
            spec.volumes = Some(vec![
                serde_json::from_value(
                    json!({"name": "data", "persistentVolumeClaim": {"claimName": "data"}}),
                )
                .unwrap(),
            ]);
        });
        let mut request = delete("apps", "v1", "deployments", "web");
        request[0]["with"] = json!([{"kind": "PersistentVolumeClaim", "name": "data"}]);
        planned_and_applied(&app(&cluster), "shop", request).await;
        assert_eq!(claims_left(&cluster), Vec::<String>::new());
        assert_eq!(left(&cluster), ["data-backup", "aaaaaaaa", "nightly"]);
    }

    /// Given a person who may not list claims or StatefulSets, when they delete the project, then
    /// the plan names both rights: what it lists is not all that goes.
    #[tokio::test]
    async fn a_project_deletion_names_the_lists_it_could_not_read() {
        let cluster = cluster();
        cluster.update(|s| {
            s.namespaces[0].metadata.uid = Some("u-shop".to_owned());
            s.namespaces[0].metadata.resource_version = Some("5".to_owned());
            for list in ["persistentvolumeclaims", "statefulsets.apps"] {
                s.forbidden_in_namespaces.insert(list.to_owned());
            }
        });
        let body = planned(&cluster, &json!([{"op": "deleteProject"}])).await;
        let missing: Vec<&Value> = warnings(&body, "rightsMissing")
            .into_iter()
            .flat_map(|w| w["rights"].as_array().unwrap())
            .map(|r| &r["resource"])
            .collect();
        for list in ["persistentvolumeclaims", "statefulsets"] {
            assert!(missing.contains(&&json!(list)), "{body}");
        }
    }
}
