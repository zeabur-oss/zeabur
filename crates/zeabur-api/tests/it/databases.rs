//! A project's databases of MOCO, mariadb-operator and the Dragonfly Operator: their backup Jobs,
//! Dragonfly's master, and exporting a dump: refused without `pods/exec`, a failed dump as a
//! problem, and MOCO's password kept out of the command. A `MongoDBCommunity` of MongoDB
//! Controllers for Kubernetes is unmanaged, and a refused read of it is named. A database is in
//! the group its labels name, and the projects list counts it as a service.

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use http_body_util::BodyExt as _;
    use serde_json::{Value, json};
    use tower::ServiceExt as _;
    use zeabur_api::views::ProjectList;
    use zeabur_kube::k8s_openapi::api::apps::v1::{Deployment, ReplicaSet};
    use zeabur_kube::k8s_openapi::api::core::v1::Pod;
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{DynamicObject, NamespaceObjects, ServedResource};
    use zeabur_model::Loaded;
    use zeabur_modules::databases::{DatabaseProvider, PROVIDERS};
    use zeabur_telemetry::Feature;

    use crate::common::{app, send};
    use crate::support::{TestApi, recorder, taken};

    const PASSWORD: &str = "writable-password-3f9a";

    const MYSQL: (&str, &str, &str) = ("moco.cybozu.com/v1beta2", "MySQLCluster", "mysql");
    const MARIA: (&str, &str, &str) = ("k8s.mariadb.com/v1alpha1", "MariaDB", "maria");
    const CACHE: (&str, &str, &str) = ("dragonflydb.io/v1alpha1", "Dragonfly", "cache");
    const EVENTS: (&str, &str, &str) = (
        "mongodbcommunity.mongodb.com/v1",
        "MongoDBCommunity",
        "events",
    );

    const PROXY: (&str, &str, &str) = ("apps/v1", "Deployment", "maria-proxy");
    const PROXY_SET: (&str, &str, &str) = ("apps/v1", "ReplicaSet", "maria-proxy-6d");

    /// A `Deployment` or `ReplicaSet` called `name` that `owner` controls, with the uid `pod`
    /// gives its owner.
    fn owned<K: serde::de::DeserializeOwned>(
        (api_version, kind, owner): (&str, &str, &str),
        name: &str,
    ) -> K {
        serde_json::from_value(json!({
            "metadata": {"name": name, "namespace": "shop", "uid": format!("uid-{name}"),
                         "ownerReferences": [{"apiVersion": api_version, "kind": kind,
                                              "name": owner, "uid": format!("uid-{owner}"),
                                              "controller": true}]}
        }))
        .unwrap()
    }

    fn object(value: Value) -> DynamicObject {
        serde_json::from_value(value).unwrap()
    }

    /// A running pod that `owner`, a database object (`apiVersion`, `kind`, `name`), controls.
    fn pod(name: &str, labels: &Value, (api_version, kind, owner): (&str, &str, &str)) -> Pod {
        let containers = if kind == "Dragonfly" {
            let image = if name == "cache-1" {
                "dragonfly:v2.0.2@sha256:abc"
            } else {
                "dragonfly:v2.1.0"
            };
            json!([{"name":"metrics","image":"sidecar"}, {"name":"dragonfly","image":image}])
        } else {
            json!([{"name":"server","image":"x"}])
        };
        serde_json::from_value(json!({
            "metadata": {"name": name, "namespace": "shop", "labels": labels,
                         "ownerReferences": [{"apiVersion": api_version, "kind": kind,
                                              "name": owner, "uid": format!("uid-{owner}"),
                                              "controller": true}]},
            "spec": {"containers": containers},
            "status": {"phase": "Running"}
        }))
        .unwrap()
    }

    /// A `MongoDBCommunity` made outside Zeabur, running, with one user.
    fn mongodb_community() -> DynamicObject {
        object(json!({
            "apiVersion": "mongodbcommunity.mongodb.com/v1", "kind": "MongoDBCommunity",
            "metadata": {"name": "events", "namespace": "shop", "uid": "uid-events"},
            "spec": {"members": 1, "type": "ReplicaSet", "version": "8.0.4",
                     "security": {"authentication": {"modes": ["SCRAM"]}},
                     "users": [{"name": "app", "db": "admin",
                                "passwordSecretRef": {"name": "app-password"},
                                "roles": [{"name": "readWrite", "db": "events"}],
                                "scramCredentialsSecretName": "app"}]},
            "status": {"phase": "Running", "version": "8.0.4", "mongoUri": "mongodb://x",
                       "currentMongoDBMembers": 1, "currentStatefulSetReplicas": 1}
        }))
    }

    /// A ready database of the operator `module`.
    fn ready(module: &str) -> DynamicObject {
        let conditions = |kinds: &[&str]| {
            kinds
                .iter()
                .map(|kind| {
                    json!({"type": kind, "status": "True", "reason": "R", "message": "",
                           "lastTransitionTime": "2026-10-20T00:00:00Z"})
                })
                .collect::<Vec<_>>()
        };
        let of = |api_version: &str, kind: &str, spec: Value, status: Value| {
            object(json!({
                "apiVersion": api_version, "kind": kind,
                "metadata": {"name": "db", "namespace": "shop", "uid": "uid-db"},
                "spec": spec, "status": status
            }))
        };
        match module {
            "cloudnative-pg" => of(
                "postgresql.cnpg.io/v1",
                "Cluster",
                json!({"instances": 1, "storage": {"size": "1Gi"}}),
                json!({"instances": 1, "readyInstances": 1, "currentPrimary": "db-1",
                       "phase": "Cluster in healthy state", "conditions": conditions(&["Ready"])}),
            ),
            "percona-server-mongodb" => of(
                "psmdb.percona.com/v1",
                "PerconaServerMongoDB",
                json!({"image": "percona/percona-server-mongodb:8.0.4",
                       "replsets": [{"name": "rs0", "size": 1}]}),
                json!({"state": "ready", "replsets": {"rs0": {"ready": 1, "size": 1}}}),
            ),
            "moco" => of(
                "moco.cybozu.com/v1beta2",
                "MySQLCluster",
                json!({"replicas": 1,
                       "podTemplate": {"spec": {"containers": [{"name": "mysqld", "image": "m:8.4.10"}]}},
                       "volumeClaimTemplates": [{"metadata": {"name": "mysql-data"}, "spec": {}}]}),
                json!({"conditions": conditions(&["Initialized", "Available", "Healthy"]),
                       "currentPrimaryIndex": 0, "syncedReplicas": 1}),
            ),
            "mariadb-operator" => of(
                "k8s.mariadb.com/v1alpha1",
                "MariaDB",
                json!({"image": "mariadb:11.8.3"}),
                json!({"conditions": conditions(&["Ready"])}),
            ),
            "dragonfly-operator" => of(
                "dragonflydb.io/v1alpha1",
                "Dragonfly",
                json!({"replicas": 1}),
                json!({"phase": "Ready"}),
            ),
            _ => mongodb_community(),
        }
    }

    /// The operators' resources this cluster serves.
    fn served() -> Vec<ServedResource> {
        [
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
            ("k8s.mariadb.com", "v1alpha1", "mariadbs", "MariaDB"),
            ("k8s.mariadb.com", "v1alpha1", "backups", "Backup"),
            ("dragonflydb.io", "v1alpha1", "dragonflies", "Dragonfly"),
            ("batch", "v1", "jobs", "Job"),
            (
                "mongodbcommunity.mongodb.com",
                "v1",
                "mongodbcommunity",
                "MongoDBCommunity",
            ),
        ]
        .into_iter()
        .map(|(group, version, resource, kind)| {
            ServedResource::readable(group, version, resource, kind, true)
        })
        .collect()
    }

    fn cluster() -> MemoryCluster {
        let served = served();
        let dynamic = vec![
            object(json!({
                "apiVersion": "moco.cybozu.com/v1beta2", "kind": "MySQLCluster",
                "metadata": {"name": "mysql", "namespace": "shop", "uid": "uid-mysql"},
                "spec": {"replicas": 1, "backupPolicyName": "mysql-backups",
                         "podTemplate": {"spec": {"containers": [{"name": "mysqld", "image": "m:8.4.10"}]}},
                         "volumeClaimTemplates": [{"metadata": {"name": "mysql-data"}, "spec": {}}]},
                "status": {"conditions": [{"type": "Initialized", "status": "True", "reason": "R", "message": "", "lastTransitionTime": "2026-10-20T00:00:00Z"},
                                          {"type": "Available", "status": "True", "reason": "R", "message": "", "lastTransitionTime": "2026-10-20T00:00:00Z"},
                                          {"type": "Healthy", "status": "True", "reason": "R", "message": "", "lastTransitionTime": "2026-10-20T00:00:00Z"}],
                           "currentPrimaryIndex": 0, "syncedReplicas": 1}
            })),
            object(json!({
                "apiVersion": "moco.cybozu.com/v1beta2", "kind": "BackupPolicy",
                "metadata": {"name": "mysql-backups", "namespace": "shop"},
                "spec": {"schedule": "0 3 * * *", "jobConfig": {"serviceAccountName": "b", "workVolume": {"emptyDir": {}}, "bucketConfig": {"bucketName": "b"}}}
            })),
            object(json!({
                "apiVersion": "batch/v1", "kind": "Job",
                "metadata": {"name": "moco-backup-mysql-1", "namespace": "shop",
                             "ownerReferences": [{"apiVersion": "batch/v1", "kind": "CronJob",
                                                  "name": "moco-backup-mysql", "uid": "c", "controller": true}]},
                "status": {"startTime": "2026-10-22T03:00:00Z", "completionTime": "2026-10-22T03:01:00Z"}
            })),
            object(json!({
                "apiVersion": "k8s.mariadb.com/v1alpha1", "kind": "MariaDB",
                "metadata": {"name": "maria", "namespace": "shop", "uid": "uid-maria"},
                "spec": {"image": "mariadb:11.8.3"},
                "status": {"conditions": [{"type": "Ready", "status": "True", "reason": "R", "message": "", "lastTransitionTime": "2026-10-20T00:00:00Z"}]}
            })),
            object(json!({
                "apiVersion": "dragonflydb.io/v1alpha1", "kind": "Dragonfly",
                "metadata": {"name": "cache", "namespace": "shop", "uid": "uid-cache"},
                "spec": {"replicas": 2},
                "status": {"phase": "Ready"}
            })),
            mongodb_community(),
        ];
        let pods = vec![
            pod(
                "moco-mysql-0",
                &json!({"app.kubernetes.io/name": "mysql",
                "app.kubernetes.io/instance": "mysql", "app.kubernetes.io/created-by": "moco"}),
                MYSQL,
            ),
            pod(
                "maria-0",
                &json!({"app.kubernetes.io/name": "mariadb",
                "app.kubernetes.io/instance": "maria"}),
                MARIA,
            ),
            pod(
                "cache-0",
                &json!({"app.kubernetes.io/name": "dragonfly",
                "app": "cache", "app.kubernetes.io/part-of": "cache", "role": "replica"}),
                CACHE,
            ),
            pod("events-0", &json!({"app": "events-svc"}), EVENTS),
            pod("maria-proxy-6d-x", &json!({}), PROXY_SET),
            pod(
                "cache-1",
                &json!({"app.kubernetes.io/name": "dragonfly",
                "app": "cache", "app.kubernetes.io/part-of": "cache", "role": "master"}),
                CACHE,
            ),
        ];
        MemoryCluster::new(State {
            served,
            dynamic,
            objects: BTreeMap::from([(
                "shop".to_owned(),
                NamespaceObjects {
                    namespace: "shop".to_owned(),
                    deployments: vec![owned::<Deployment>(MARIA, "maria-proxy")],
                    pods,
                    ..NamespaceObjects::default()
                },
            )]),
            replica_sets: BTreeMap::from([(
                "shop".to_owned(),
                vec![owned::<ReplicaSet>(PROXY, "maria-proxy-6d")],
            )]),
            secret_values: BTreeMap::from([(
                "shop/moco-mysql".to_owned(),
                BTreeMap::from([("WRITABLE_PASSWORD".to_owned(), PASSWORD.as_bytes().to_vec())]),
            )]),
            ..State::default()
        })
    }

    fn named<'a>(answer: &'a Value, name: &str) -> &'a Value {
        answer["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["name"] == name)
            .unwrap()
    }

    /// A project with one ready Dragonfly in the `shop` application.
    fn database_only() -> MemoryCluster {
        MemoryCluster::new(State {
            namespaces: vec![
                serde_json::from_value(json!({"metadata": {"name": "shop",
                    "labels": {"zeabur.com/project": "true"}}}))
                .unwrap(),
            ],
            served: served(),
            dynamic: vec![object(json!({
                "apiVersion": "dragonflydb.io/v1alpha1", "kind": "Dragonfly",
                "metadata": {"name": "cache", "namespace": "shop", "uid": "uid-cache",
                             "labels": {"app.kubernetes.io/part-of": "shop"}},
                "spec": {"replicas": 1},
                "status": {"phase": "Ready"}
            }))],
            objects: BTreeMap::from([(
                "shop".to_owned(),
                NamespaceObjects {
                    stateful_sets: vec![
                        serde_json::from_value(json!({
                            "metadata": {"name": "cache", "namespace": "shop", "uid": "sts-cache",
                                "ownerReferences": [{"apiVersion": "dragonflydb.io/v1alpha1",
                                    "kind": "Dragonfly", "name": "cache", "uid": "uid-cache",
                                    "controller": true}]},
                            "spec": {"serviceName": "cache",
                                "selector": {"matchLabels": {"app": "cache"}},
                                "template": {"metadata": {"labels": {"app": "cache"}},
                                    "spec": {"containers": [{"name": "dragonfly",
                                        "image": "docker.dragonflydb.io/dragonflydb/dragonfly"}]}}}
                        }))
                        .unwrap(),
                    ],
                    pods: vec![
                        serde_json::from_value(json!({
                            "metadata": {"name": "cache-0", "namespace": "shop",
                                "labels": {"app": "cache"},
                                "ownerReferences": [{"apiVersion": "apps/v1",
                                    "kind": "StatefulSet", "name": "cache", "uid": "sts-cache",
                                    "controller": true}]},
                            "spec": {"containers": [{"name": "dragonfly", "image": "dragonfly"}]},
                            "status": {"phase": "Running", "containerStatuses": [{
                                "name": "dragonfly", "image": "dragonfly", "imageID": "",
                                "ready": true, "restartCount": 3, "state": {"running": {}}
                            }]}
                        }))
                        .unwrap(),
                    ],
                    ..NamespaceObjects::default()
                },
            )]),
            ..State::default()
        })
    }

    /// The Dragonfly's own StatefulSet counts as the database, not as a second service.
    #[tokio::test]
    async fn the_projects_list_counts_a_database_as_a_service() {
        let app = app(&database_only());
        let (status, list) = send(&app, "GET", "/api/v1/projects", None).await;
        assert_eq!(status, StatusCode::OK, "{list}");
        assert_eq!(
            list["items"][0]["workloads"]["health"],
            json!({"services": 1, "healthy": 1, "progressing": 0, "warning": 0, "failing": 0, "worst": "ok"})
        );
    }

    #[tokio::test]
    async fn the_projects_list_says_databases_it_could_not_read() {
        let cluster = database_only();
        cluster.update(|s| {
            s.forbidden_in_namespaces
                .insert("dragonflies.dragonflydb.io".to_owned());
        });
        let (_, list) = send(&app(&cluster), "GET", "/api/v1/projects", None).await;
        assert_eq!(
            list["items"][0]["workloads"]["errors"][0]["denied"]["resource"], "dragonflies",
            "{list}"
        );
    }

    #[tokio::test]
    async fn the_projects_list_preserves_database_pod_restarts() {
        let app = app(&database_only());
        let (status, list) = send(&app, "GET", "/api/v1/projects", None).await;
        assert_eq!(status, StatusCode::OK, "{list}");
        let list: ProjectList = serde_json::from_value(list).unwrap();
        let shop = list.items.iter().find(|item| item.name == "shop").unwrap();
        let restarts: i32 = shop
            .workloads
            .as_ref()
            .and_then(Loaded::value)
            .unwrap()
            .services
            .iter()
            .map(|s| s.restarts)
            .sum();
        assert_eq!(restarts, 3);
    }

    #[tokio::test]
    async fn a_database_is_in_the_group_its_labels_name() {
        let grouped = app(&database_only());
        let (_, answer) = send(&grouped, "GET", "/api/v1/projects/shop/databases", None).await;
        assert_eq!(named(&answer, "cache")["group"], "shop");
        let (_, answer) = send(
            &app(&cluster()),
            "GET",
            "/api/v1/projects/shop/databases",
            None,
        )
        .await;
        assert!(
            named(&answer, "cache").get("group").is_none(),
            "no group label"
        );
    }

    /// The project document's databases are those of the databases read, field for field, with the
    /// services that use them.
    #[tokio::test]
    async fn the_project_document_has_its_databases_with_their_members() {
        let app = app(&cluster());
        let (status, document) = send(&app, "GET", "/api/v1/projects/shop", None).await;
        assert_eq!(status, StatusCode::OK, "{document}");
        let (_, whole) = send(&app, "GET", "/api/v1/projects/shop/databases", None).await;
        for name in ["mysql", "maria", "cache", "events"] {
            let listed = named(&document["databases"], name).as_object().unwrap();
            let database = named(&whole, name);
            assert!(!listed.contains_key("backups"), "{name}");
            for (field, value) in listed.iter().filter(|(field, _)| *field != "readers") {
                assert_eq!(*value, database[field], "{field} of {name}");
            }
        }
        let maria = &named(&document["databases"], "maria")["pods"];
        assert_eq!(maria[1]["name"], "maria-proxy-6d-x", "through a ReplicaSet");
        assert!(
            document["services"]
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s["name"] == "maria-proxy"),
            "{document}"
        );
    }

    /// Beside the operator's own object, a Job that makes the app database and what restores a
    /// copy also say how a database is. The project and its list say the same as the databases
    /// read, for each of them and each way it ends.
    #[tokio::test]
    async fn the_project_says_of_each_database_what_the_databases_read_says() {
        let job = |name: String, outcome: &str| {
            object(json!({
                "apiVersion": "batch/v1", "kind": "Job",
                "metadata": {"name": name, "namespace": "shop",
                             "ownerReferences": [{"apiVersion": "v1", "kind": "Database",
                                                  "name": "db", "uid": "uid-db",
                                                  "controller": true}]},
                "spec": {"template": {"spec": {"containers": [{"name": "job", "image": "x"}],
                                               "restartPolicy": "Never"}}},
                "status": match outcome {
                    "failed" => json!({"failed": 1, "conditions": [{"type": "Failed",
                        "status": "True", "reason": "BackoffLimitExceeded"}]}),
                    "done" => json!({"succeeded": 1, "completionTime": "2026-10-22T03:01:00Z",
                        "conditions": [{"type": "Complete", "status": "True"}]}),
                    _ => json!({"active": 1}),
                }
            }))
        };
        let mut said = BTreeSet::new();
        for provider in &PROVIDERS {
            let module = provider.module.id;
            let mut database = ready(module);
            database.metadata.annotations = Some(BTreeMap::from([(
                "zeabur.com/restored-from".to_owned(),
                "source".to_owned(),
            )]));
            let name = database.metadata.name.clone().unwrap();
            for outcome in ["running", "failed", "done"] {
                let beside = [
                    job(format!("{name}-app-setup"), outcome),
                    job(zeabur_modules::moco::restore_job(&name), outcome),
                    job(format!("{name}-restore"), outcome),
                    object(json!({
                        "apiVersion": "psmdb.percona.com/v1", "kind": "PerconaServerMongoDBRestore",
                        "metadata": {"name": format!("{name}-restore"), "namespace": "shop"},
                        "spec": {"clusterName": name},
                        "status": {"state": match outcome {
                            "failed" => "error",
                            "done" => "ready",
                            _ => "running",
                        }}
                    })),
                ];
                for beside in beside {
                    let about = format!("{module} beside {beside:?}");
                    let mut state = State {
                        namespaces: vec![
                            serde_json::from_value(json!({"metadata": {"name": "shop",
                                "labels": {"zeabur.com/project": "true"}}}))
                            .unwrap(),
                        ],
                        served: std::iter::once(&provider.clusters)
                            .chain(provider.with)
                            .map(|r| {
                                ServedResource::readable(
                                    r.group, r.version, r.resource, r.kind, true,
                                )
                            })
                            .collect(),
                        dynamic: vec![database.clone()],
                        ..State::default()
                    };
                    let mut objects = NamespaceObjects {
                        namespace: "shop".to_owned(),
                        ..NamespaceObjects::default()
                    };
                    if beside.types.as_ref().is_some_and(|t| t.kind == "Job") {
                        objects.jobs = vec![
                            serde_json::from_value(serde_json::to_value(&beside).unwrap()).unwrap(),
                        ];
                    } else {
                        state.dynamic.push(beside);
                    }
                    state.objects.insert("shop".to_owned(), objects);
                    let app = app(&MemoryCluster::new(state));
                    let (_, document) = send(&app, "GET", "/api/v1/projects/shop", None).await;
                    let (_, whole) =
                        send(&app, "GET", "/api/v1/projects/shop/databases", None).await;
                    let (_, projects) = send(&app, "GET", "/api/v1/projects", None).await;
                    let database = &whole["items"][0];
                    let listed = document["databases"]["items"][0].as_object().unwrap();
                    for (field, value) in listed.iter().filter(|(field, _)| *field != "readers") {
                        assert_eq!(*value, database[field], "{field}, {about}");
                    }
                    let health = database["status"]["health"].as_str().unwrap();
                    let counted = &projects["items"][0]["workloads"]["health"];
                    assert_eq!(counted["worst"], health, "{about}");
                    said.insert((module, health.to_owned()));
                }
            }
        }
        assert!(said.contains(&("moco", "fail".to_owned())), "{said:?}");
        assert!(said.contains(&("moco", "progress".to_owned())), "{said:?}");
    }

    #[tokio::test]
    async fn opening_a_project_lists_each_kind_once() {
        let recorded = zeabur_kube::recording::Recording::new(cluster());
        let api = TestApi::new(&recorded).router();
        let (status, document) = send(&api, "GET", "/api/v1/projects/shop", None).await;
        assert_eq!(status, StatusCode::OK, "{document}");
        let calls = recorded.tally();
        // The workloads, pods, ReplicaSets and claims, databases' own included.
        assert_eq!(calls.get("namespace_objects shop"), Some(&1), "{calls:?}");
        assert!(
            calls
                .keys()
                .any(|call| call.contains("mysqlclusters.moco.cybozu.com")),
            "{calls:?}"
        );
        for (call, times) in &calls {
            assert_eq!(*times, 1, "{call}");
            for again in ["namespace_workloads", "jobs.batch", "backup", "claims"] {
                assert!(!call.contains(again), "{call}");
            }
        }
    }

    #[tokio::test]
    async fn a_person_who_may_read_only_the_databases_sees_them_and_what_is_refused() {
        let cluster = database_only();
        cluster.update(|s| {
            s.granted_reads = Some(BTreeSet::from([
                "list dragonflies.dragonflydb.io".to_owned()
            ]));
        });
        let app = app(&cluster);
        let (status, document) = send(&app, "GET", "/api/v1/projects/shop", None).await;
        assert_eq!(status, StatusCode::OK, "{document}");
        assert_eq!(
            named(&document["databases"], "cache")["status"]["word"],
            "ready"
        );
        assert_eq!(document["services"], json!([]));
        let refused = |resource: &str| {
            let errors = document["errors"].as_array().unwrap();
            errors.iter().any(|e| {
                e["code"] == 403
                    && e["details"]["kind"] == resource
                    && e["denied"]["resource"] == resource
            })
        };
        for resource in ["deployments", "pods", "services", "secrets", "ingresses"] {
            assert!(refused(resource), "{resource}: {document}");
        }

        cluster.update(|s| s.granted_reads = Some(BTreeSet::new()));
        let (status, problem) = send(&app, "GET", "/api/v1/projects/shop", None).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{problem}");
    }

    #[tokio::test(start_paused = true)]
    async fn an_operator_that_fails_or_never_answers_does_not_keep_the_project_back() {
        let hanging: fn(&mut State) = |s| {
            s.hanging.insert("mysqlclusters.moco.cybozu.com".to_owned());
        };
        let broken: fn(&mut State) = |s| {
            s.broken
                .insert("list mysqlclusters.moco.cybozu.com".to_owned());
        };
        for (change, code) in [(hanging, 504), (broken, 503)] {
            let cluster = cluster();
            cluster.update(change);
            let started = tokio::time::Instant::now();
            let (status, document) =
                send(&app(&cluster), "GET", "/api/v1/projects/shop", None).await;
            assert!(started.elapsed() < std::time::Duration::from_secs(5));
            assert_eq!(status, StatusCode::OK, "{document}");
            assert_eq!(document["services"][0]["name"], "maria-proxy");
            let databases = &document["databases"];
            assert_eq!(named(databases, "maria")["name"], "maria");
            let error = &databases["errors"][0];
            assert_eq!(error["code"], code, "{databases}");
            assert_eq!(error["details"]["kind"], "mysqlclusters", "{databases}");
            let operators = databases["operators"].as_array().unwrap();
            let moco = operators.iter().find(|o| o["module"] == "moco").unwrap();
            assert_eq!(moco["error"]["code"], code, "{moco}");
        }
    }

    /// The page reads the project again soon while one of its databases starts.
    #[tokio::test]
    async fn a_project_is_in_progress_while_a_database_starts() {
        let cluster = database_only();
        let read = async || {
            let (_, document) = send(&app(&cluster), "GET", "/api/v1/projects/shop", None).await;
            document["inProgress"].clone()
        };
        cluster.update(|s| {
            s.objects.clear();
        });
        assert_eq!(read().await, false);
        cluster.update(|s| {
            s.dynamic[0].data["status"]["phase"] = json!("ResourcesCreated");
        });
        assert_eq!(read().await, true);
    }

    #[tokio::test]
    async fn the_new_engines_with_their_backup_jobs_and_members() {
        let app = app(&cluster());
        let (status, answer) = send(&app, "GET", "/api/v1/projects/shop/databases", None).await;
        assert_eq!(status, StatusCode::OK, "{answer}");
        let engines: Vec<(&str, &str, Option<&str>)> = answer["operators"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| {
                (
                    o["module"].as_str().unwrap(),
                    crate::read_error(o),
                    o["component"]["id"].as_str(),
                )
            })
            .collect();
        assert_eq!(
            engines,
            [
                ("cloudnative-pg", "NotFound", Some("cloudnative-pg")),
                (
                    "percona-server-mongodb",
                    "NotFound",
                    Some("percona-mongodb")
                ),
                ("mongodb-kubernetes", "", None),
                ("moco", "", Some("moco")),
                ("mariadb-operator", "", Some("mariadb-operator")),
                ("dragonfly-operator", "", Some("dragonfly-operator"))
            ]
        );
        let mysql = named(&answer, "mysql");
        assert_eq!(mysql["backups"]["runs"][0]["name"], "moco-backup-mysql-1");
        assert_eq!(mysql["pods"][0]["name"], "moco-mysql-0");
        let maria: Vec<&str> = named(&answer, "maria")["pods"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|pod| pod["name"].as_str())
            .collect();
        assert_eq!(maria, ["maria-0", "maria-proxy-6d-x"]);
        assert_eq!(named(&answer, "cache")["primary"], "cache-1");
        assert_eq!(
            named(&answer, "cache")["image"],
            "dragonfly:v2.0.2@sha256:abc"
        );
        assert_eq!(named(&answer, "cache")["version"], "2.0.2");
        for database in answer["items"].as_array().unwrap() {
            assert_eq!(
                format!(
                    "{}/{}",
                    database["apiGroup"].as_str().unwrap(),
                    database["apiGroupVersion"].as_str().unwrap()
                ),
                database["apiVersion"],
                "{database}"
            );
        }
        assert_eq!(mysql["apiGroup"], "moco.cybozu.com");
        assert_eq!(mysql["apiGroupVersion"], "v1beta2");
        assert!(!answer.to_string().contains(PASSWORD));
    }

    #[tokio::test]
    async fn a_mongodb_community_is_unmanaged_with_its_members_and_first_user() {
        let app = app(&cluster());
        let (_, answer) = send(&app, "GET", "/api/v1/projects/shop/databases", None).await;
        let operator = answer["operators"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["module"] == "mongodb-kubernetes")
            .unwrap();
        assert_eq!(operator["unmanaged"], true);
        let events = named(&answer, "events");
        assert_eq!(events["engine"], "mongodb");
        assert_eq!(events["unmanaged"], true);
        assert_eq!(events["status"], json!({"health": "ok", "word": "ready"}));
        assert_eq!(events["readiness"], Value::Null);
        assert_eq!(events["pods"][0]["name"], "events-0");
        assert_eq!(events["connection"]["host"], "events-svc.shop.svc");
        assert_eq!(events["connection"]["secretName"], "events-admin-app");
        assert!(named(&answer, "mysql").get("unmanaged").is_none());
    }

    /// What Zeabur can do follows the engine, and a database it does not manage has none of it.
    #[tokio::test]
    async fn each_database_says_what_its_backups_can_do_and_how_they_stand() {
        let (status, answer) = send(
            &app(&cluster()),
            "GET",
            "/api/v1/projects/shop/databases",
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{answer}");
        assert_eq!(
            named(&answer, "mysql")["backupAbilities"],
            json!({"onDemand": false, "anyTime": false, "keeps": "everything", "folder": false})
        );
        assert_eq!(
            named(&answer, "maria")["backups"]["standing"]["state"],
            "off"
        );
        for name in ["cache", "events"] {
            assert!(named(&answer, name).get("backupAbilities").is_none());
        }
    }

    /// A refused read of the backup Jobs leaves the databases listed, and says their backups
    /// could not be read.
    #[tokio::test]
    async fn refused_backup_jobs_leave_the_databases_and_mark_their_backups() {
        let cluster = cluster();
        cluster.update(|s| {
            s.forbidden_in_namespaces.insert("jobs.batch".to_owned());
        });
        let (status, answer) = send(
            &app(&cluster),
            "GET",
            "/api/v1/projects/shop/databases",
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{answer}");
        let moco = answer["operators"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["module"] == "moco")
            .unwrap();
        assert_eq!(crate::read_error(moco), "");
        assert_eq!(moco["backupsError"]["reason"], "Forbidden");
        let mysql = named(&answer, "mysql");
        assert_eq!(mysql["backups"]["standing"]["state"], "unknown");
        assert_eq!(
            mysql["backups"]["standing"]["errors"][0]["reason"],
            "Forbidden"
        );
        assert_eq!(mysql["backups"]["runs"], json!([]));
        assert_eq!(
            mysql["backups"]["schedules"][0]["name"],
            "shop/mysql-backups"
        );
        assert!(
            answer["errors"]
                .as_array()
                .unwrap()
                .iter()
                .any(|u| u["details"]["kind"] == "jobs"),
            "{answer}"
        );
    }

    fn after_mysql_backup(cluster: &MemoryCluster) -> axum::Router {
        TestApi::new(cluster)
            .with_clock(|| "2026-10-22T04:00:00Z".parse().unwrap())
            .router()
    }

    /// Every database a backup tool covers has a row in the project's backups with its own
    /// state and backups, whichever engine runs it. A database Zeabur does not back up has none.
    #[tokio::test]
    async fn the_projects_backups_give_each_engines_database_its_own_state_and_points() {
        let app = after_mysql_backup(&cluster());
        let (status, backups) = send(&app, "GET", "/api/v1/projects/shop/backups", None).await;
        assert_eq!(status, StatusCode::OK, "{backups}");
        let row = |name: &str| {
            backups["coverage"]
                .as_array()
                .unwrap()
                .iter()
                .find(|c| c["target"]["kind"] == "database" && c["target"]["name"] == name)
        };
        let mysql = row("mysql").expect("MOCO's database has a row");
        assert_eq!(mysql["target"]["engine"], "mysql");
        assert_eq!(mysql["state"], "ok");
        assert_eq!(mysql["scheduledBy"], json!(["moco:shop/mysql-backups"]));
        assert_eq!(mysql["points"][0]["name"], "moco-backup-mysql-1");
        let maria = row("maria").expect("mariadb-operator's database has a row");
        assert_eq!(maria["target"]["engine"], "mariadb");
        assert_eq!(maria["state"], "off");
        assert_eq!(maria["points"], json!([]));
        assert!(row("cache").is_none(), "Dragonfly has no backups");
        assert!(row("events").is_none(), "an unmanaged database has none");
    }

    /// The project `shop` with one database that is backed up, as `module` writes it.
    fn backed_up_by(module: &str) -> &'static str {
        match module {
            "cloudnative-pg" => {
                include_str!(
                    "../../../zeabur-modules/fixtures/modules/database-changes-cloudnative-pg/input.yaml"
                )
            }
            "percona-server-mongodb" => {
                include_str!(
                    "../../../zeabur-modules/fixtures/modules/database-changes-percona-mongodb/input.yaml"
                )
            }
            "moco" => {
                include_str!(
                    "../../../zeabur-modules/fixtures/modules/database-changes-moco/input.yaml"
                )
            }
            "mariadb-operator" => {
                include_str!(
                    "../../../zeabur-modules/fixtures/modules/database-changes-mariadb-operator/input.yaml"
                )
            }
            other => panic!("no objects of {other}"),
        }
    }

    /// A cluster that serves what `provider` reads, with `dynamic` in the project `shop`.
    fn of_provider(provider: &DatabaseProvider, dynamic: Vec<DynamicObject>) -> MemoryCluster {
        MemoryCluster::new(State {
            namespaces: vec![
                serde_json::from_value(json!({
                    "metadata": {"name": "shop", "labels": {"zeabur.com/project": "true"}}
                }))
                .unwrap(),
            ],
            served: std::iter::once(&provider.clusters)
                .chain(provider.with)
                .map(|r| ServedResource::readable(r.group, r.version, r.resource, r.kind, true))
                .collect(),
            dynamic,
            ..State::default()
        })
    }

    /// The state of the one database in the cluster's list, and its row among what needs a look.
    async fn in_the_clusters_list(app: &axum::Router) -> (Value, Option<Value>) {
        let (status, found) = send(app, "GET", "/api/v1/cluster/backups/projects", None).await;
        assert_eq!(status, StatusCode::OK, "{found}");
        let shop = &found["items"][0];
        let row = shop["targets"].as_array().unwrap().iter();
        (
            shop["data"][0]["state"].clone(),
            row.clone()
                .find(|c| c["target"]["kind"] == "database")
                .cloned(),
        )
    }

    /// PostgreSQL's log archive fails while its daily backups succeed. Data written since then is
    /// not backed up, so the cluster's list names it as the project's page does.
    #[tokio::test]
    async fn a_database_with_a_good_backup_and_failing_archiving_is_in_the_clusters_list() {
        let provider = PROVIDERS
            .iter()
            .find(|p| p.module.id == "cloudnative-pg")
            .unwrap();
        let mut objects: Vec<DynamicObject> =
            serde_saphyr::from_multiple(backed_up_by(provider.module.id)).unwrap();
        objects[0].data["status"] = json!({"conditions": [{
            "type": "ContinuousArchiving", "status": "False", "reason": "ContinuousArchivingFailing",
            "message": "exit status 4", "lastTransitionTime": "2026-10-22T03:30:00Z"
        }]});
        objects.push(object(json!({
            "apiVersion": "postgresql.cnpg.io/v1", "kind": "Backup",
            "metadata": {"name": "pg-1", "namespace": "shop",
                         "labels": {"cnpg.io/scheduled-backup": "pg-scheduled"}},
            "spec": {"cluster": {"name": "pg"}, "method": "plugin",
                     "pluginConfiguration": {"name": "barman-cloud.cloudnative-pg.io"}},
            "status": {"phase": "completed", "backupId": "20261022T030000",
                       "startedAt": "2026-10-22T03:00:00Z", "stoppedAt": "2026-10-22T03:01:00Z"}
        })));
        let app = after_mysql_backup(&of_provider(provider, objects));
        let (state, row) = in_the_clusters_list(&app).await;
        let row = row.expect("a failing database is in the list");
        assert_eq!(state, "failing");
        assert_eq!(row["state"], "failing");
        assert_eq!(row["standing"]["failingSince"], "2026-10-22T03:30:00Z");
        assert_eq!(row["points"][0]["outcome"], "succeeded");
        assert_eq!(row["backedUp"], true);
    }

    /// The pages that show a database's backups say the same of them, whichever operator runs it,
    /// and call them unknown when one of the objects that say it may not be read.
    #[tokio::test]
    async fn the_projects_backups_and_its_databases_agree_on_each_standing() {
        for provider in PROVIDERS.iter().filter(|p| p.backups.is_some()) {
            let module = provider.module.id;
            let objects = serde_saphyr::from_multiple(backed_up_by(module)).unwrap();
            let cluster = of_provider(provider, objects);
            for refused in std::iter::once(None).chain(provider.with.iter().map(Some)) {
                cluster.update(|s| {
                    s.forbidden_in_namespaces = refused
                        .map(|r| format!("{}.{}", r.resource, r.group))
                        .into_iter()
                        .collect();
                });
                let app = after_mysql_backup(&cluster);
                let (_, databases) =
                    send(&app, "GET", "/api/v1/projects/shop/databases", None).await;
                let (_, backups) = send(&app, "GET", "/api/v1/projects/shop/backups", None).await;
                let row = &backups["coverage"][0];
                let database = &databases["items"][0];
                assert_eq!(
                    row["target"]["name"], database["name"],
                    "{module} {backups}"
                );
                assert_eq!(row["standing"], database["backups"]["standing"], "{module}");
                assert_eq!(row["store"], database["backups"]["store"], "{module}");
                assert_eq!(
                    row["standing"]["state"] == "unknown",
                    refused.is_some(),
                    "{module} without {refused:?}: {row}"
                );
                assert_eq!(row["state"], row["standing"]["state"], "{module}");
                let (state, listed) = in_the_clusters_list(&app).await;
                assert_eq!(state, row["state"], "{module}");
                assert_eq!(listed.is_some(), refused.is_some(), "{module}: {listed:?}");
            }
        }
    }

    /// Databases of two engines may share a name: each keeps its own state and backups.
    #[tokio::test]
    async fn same_named_databases_of_two_engines_have_their_own_rows() {
        let cluster = cluster();
        cluster.update(|s| {
            s.dynamic.push(object(json!({
                "apiVersion": "k8s.mariadb.com/v1alpha1", "kind": "MariaDB",
                "metadata": {"name": "mysql", "namespace": "shop", "uid": "uid-maria-mysql"},
                "spec": {"image": "mariadb:11.8.3"},
                "status": {"conditions": [{"type": "Ready", "status": "True", "reason": "R", "message": "", "lastTransitionTime": "2026-10-20T00:00:00Z"}]}
            })));
        });
        let (status, backups) = send(
            &after_mysql_backup(&cluster),
            "GET",
            "/api/v1/projects/shop/backups",
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{backups}");
        let rows: Vec<&Value> = backups["coverage"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|c| c["target"]["kind"] == "database" && c["target"]["name"] == "mysql")
            .collect();
        let by = |engine: &str| rows.iter().find(|c| c["target"]["engine"] == engine);
        assert_eq!(rows.len(), 2, "{rows:?}");
        let moco = by("mysql").expect("MOCO's row");
        assert_eq!(moco["state"], "ok");
        assert_eq!(moco["points"][0]["name"], "moco-backup-mysql-1");
        let maria = by("mariadb").expect("MariaDB's row");
        assert_eq!(maria["state"], "off");
        assert_eq!(maria["points"], json!([]));
    }

    /// With the backup Jobs refused, a database's backups are not known: its state is unknown,
    /// and not "waiting" for a first backup it may already have.
    #[tokio::test]
    async fn refused_backup_jobs_make_the_databases_state_unknown() {
        let cluster = cluster();
        cluster.update(|s| {
            s.forbidden_in_namespaces.insert("jobs.batch".to_owned());
        });
        let (_, backups) = send(&app(&cluster), "GET", "/api/v1/projects/shop/backups", None).await;
        let mysql = backups["coverage"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["target"]["name"] == "mysql")
            .unwrap();
        assert_eq!(mysql["state"], "unknown", "{mysql}");
    }

    #[tokio::test]
    async fn a_refused_read_of_mongodb_community_is_named_not_left_out() {
        let cluster = cluster();
        cluster.update(|s| {
            s.forbidden_in_namespaces
                .insert("mongodbcommunity.mongodbcommunity.mongodb.com".to_owned());
        });
        let (status, answer) = send(
            &app(&cluster),
            "GET",
            "/api/v1/projects/shop/databases",
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{answer}");
        let operator = answer["operators"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["module"] == "mongodb-kubernetes")
            .unwrap();
        assert_eq!(crate::read_error(operator), "Forbidden");
        assert!(
            answer["errors"]
                .as_array()
                .unwrap()
                .iter()
                .any(|u| u["details"]["kind"] == "mongodbcommunity"),
            "{answer}"
        );
        assert!(
            answer["items"]
                .as_array()
                .unwrap()
                .iter()
                .all(|d| d["name"] != "events")
        );
    }

    async fn export(
        app: &axum::Router,
        path: &str,
    ) -> (StatusCode, Vec<u8>, axum::http::HeaderMap) {
        let request = Request::get(format!("/api/v1/projects/shop/databases/{path}/export"))
            .body(Body::empty())
            .unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let headers = response.headers().clone();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        (status, bytes.to_vec(), headers)
    }

    #[tokio::test]
    async fn an_export_without_exec_is_refused_with_the_right_it_needs() {
        let cluster = cluster();
        cluster.update(|s| {
            s.exec_refused.insert("shop/maria-0".to_owned());
        });
        let (status, body, _) = export(&app(&cluster), "mariadb/maria").await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        let problem: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(problem["denied"]["resource"], "pods/exec", "{problem}");
        assert_eq!(problem["denied"]["name"], "maria-0");
    }

    #[tokio::test]
    async fn a_dump_that_fails_at_once_is_a_problem_and_keeps_the_password_out_of_the_command() {
        let cluster = cluster();
        let (status, body, _) = export(&app(&cluster), "mysql/mysql").await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert!(!String::from_utf8_lossy(&body).contains(PASSWORD));
        let streams = cluster.inspect(|s| s.streams.clone()).unwrap();
        let (place, command) = &streams[0];
        assert_eq!(place, "shop/moco-mysql-0/mysqld");
        assert!(command.iter().all(|word| !word.contains(PASSWORD)));
    }

    #[tokio::test]
    async fn only_engines_with_a_dump_tool_export() {
        let app = app(&cluster());
        assert_eq!(
            export(&app, "dragonfly/cache").await.0,
            StatusCode::CONFLICT
        );
        assert_eq!(export(&app, "redis/cache").await.0, StatusCode::BAD_REQUEST);
        assert_eq!(export(&app, "mysql/missing").await.0, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn a_dump_that_finishes_is_sent_and_one_that_fails_is_not() {
        let cluster = cluster();
        let (used, seen) = recorder();
        let app = TestApi::new(&cluster).with_used(used).router();
        assert_eq!(export(&app, "mysql/mysql").await.0, StatusCode::CONFLICT);
        assert_eq!(taken(&seen), Vec::<Feature>::new());
        cluster.update(|s| {
            s.stream_output
                .insert("shop/maria-0".to_owned(), b"-- dump".to_vec());
        });
        let (status, body, _) = export(&app, "mariadb/maria").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, b"-- dump");
        assert_eq!(taken(&seen), [Feature::DatabaseExported]);
    }
}
