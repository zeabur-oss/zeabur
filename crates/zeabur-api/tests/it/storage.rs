//! A project's storage against an in-memory cluster with k3s's local-path class and Longhorn:
//! the classes a new volume can use, where each claim's data is, and how many copies of a Longhorn
//! volume are healthy.

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use axum::http::StatusCode;
    use serde_json::{Value, from_value, json};
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{Identity, NamespaceObjects, ServedResource};

    use crate::common::{app, send};

    fn class(name: &str, provisioner: &str, expands: bool, default: bool) -> Value {
        let annotations = if default {
            json!({"storageclass.kubernetes.io/is-default-class": "true"})
        } else {
            json!({})
        };
        json!({"metadata": {"name": name, "annotations": annotations},
            "provisioner": provisioner, "allowVolumeExpansion": expands,
            "reclaimPolicy": "Delete", "volumeBindingMode": "WaitForFirstConsumer"})
    }

    fn claim(name: &str, class: &str, volume: &str) -> Value {
        json!({"metadata": {"name": name, "namespace": "shop"},
            "spec": {"accessModes": ["ReadWriteOnce"], "storageClassName": class,
                "volumeName": volume, "resources": {"requests": {"storage": "5Gi"}}},
            "status": {"phase": "Bound", "capacity": {"storage": "5Gi"}}})
    }

    /// The same claim, made by an operator for an object of its own.
    fn owned(mut claim: Value) -> Value {
        claim["metadata"]["ownerReferences"] =
            json!([{"apiVersion": "example.com/v1", "kind": "Store", "name": "files", "uid": "1"}]);
        claim
    }

    fn cluster() -> MemoryCluster {
        let mut state = State {
            identity: Identity {
                username: "alice".to_owned(),
                groups: vec!["developers".to_owned()],
                ..Identity::default()
            },
            namespaces: vec![from_value(json!({"metadata": {"name": "shop"}})).unwrap()],
            objects: BTreeMap::from([(
                "shop".to_owned(),
                NamespaceObjects {
                    namespace: "shop".to_owned(),
                    persistent_volume_claims: vec![
                        from_value(claim("web-data", "local-path", "pvc-local")).unwrap(),
                        from_value(owned(claim("files", "longhorn", "pvc-replicated"))).unwrap(),
                    ],
                    ..NamespaceObjects::default()
                },
            )]),
            storage_classes: Some(vec![
                from_value(class("longhorn", "driver.longhorn.io", true, false)).unwrap(),
                from_value(class("local-path", "rancher.io/local-path", false, true)).unwrap(),
            ]),
            ..State::default()
        };
        state.served.push(ServedResource::readable(
            "",
            "v1",
            "persistentvolumes",
            "PersistentVolume",
            false,
        ));
        state.dynamic.extend([
            from_value(json!({"apiVersion": "v1", "kind": "PersistentVolume",
                "metadata": {"name": "pvc-local"},
                "spec": {"storageClassName": "local-path",
                    "nodeAffinity": {"required": {"nodeSelectorTerms": [{"matchExpressions": [
                        {"key": "kubernetes.io/hostname", "operator": "In",
                            "values": ["vps-3"]}]}]}}}}))
            .unwrap(),
            from_value(json!({"apiVersion": "v1", "kind": "PersistentVolume",
                "metadata": {"name": "pvc-replicated"},
                "spec": {"storageClassName": "longhorn", "csi": {"driver": "driver.longhorn.io",
                    "volumeHandle": "pvc-replicated"}}}))
            .unwrap(),
        ]);
        for (plural, kind) in [("volumes", "Volume"), ("replicas", "Replica")] {
            state.served.push(ServedResource::readable(
                "longhorn.io",
                "v1beta2",
                plural,
                kind,
                true,
            ));
        }
        state.dynamic.push(
            from_value(
                json!({"apiVersion": "longhorn.io/v1beta2", "kind": "Volume",
                "metadata": {"name": "pvc-replicated", "namespace": "longhorn-system"},
                "spec": {"numberOfReplicas": 3},
                "status": {"state": "attached", "robustness": "degraded"}}),
            )
            .unwrap(),
        );
        for (name, failed) in [("r-1", ""), ("r-2", ""), ("r-3", "2026-12-08T01:00:00Z")] {
            state.dynamic.push(
                from_value(
                    json!({"apiVersion": "longhorn.io/v1beta2", "kind": "Replica",
                    "metadata": {"name": name, "namespace": "longhorn-system",
                        "labels": {"longhornvolume": "pvc-replicated"}},
                    "spec": {"active": true, "healthyAt": "2026-12-08T00:00:00Z",
                        "failedAt": failed, "nodeID": format!("node-of-{name}")}}),
                )
                .unwrap(),
            );
        }
        MemoryCluster::new(state)
    }

    fn uses_files(cluster: &MemoryCluster) {
        cluster.update(|s| {
            s.objects.get_mut("shop").unwrap().deployments.push(
                from_value(json!({
                    "metadata": {"name": "web", "namespace": "shop"},
                    "spec": {"selector": {"matchLabels": {"app": "web"}},
                        "template": {"metadata": {"labels": {"app": "web"}},
                            "spec": {"containers": [{"name": "web", "image": "nginx"}],
                            "volumes": [{"name": "files",
                                "persistentVolumeClaim": {"claimName": "files"}}]}}}
                }))
                .unwrap(),
            );
        });
    }

    async fn volume_gaps(cluster: &MemoryCluster) -> (Vec<Value>, Value) {
        let (status, body) = send(&app(cluster), "GET", "/api/v1/projects/shop/gaps", None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let gaps = body["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|g| g["fix"]["type"] == "seeVolumeHealth")
            .cloned()
            .collect();
        (gaps, body["errors"].clone())
    }

    async fn storage(cluster: &MemoryCluster) -> Value {
        let (status, body) =
            send(&app(cluster), "GET", "/api/v1/projects/shop/storage", None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body
    }

    #[tokio::test]
    async fn classes_come_default_first_with_what_kind_of_disk_each_gives() {
        let body = storage(&cluster()).await;
        let classes = body["classes"]["items"].as_array().unwrap();
        let summary: Vec<(&str, &str, bool, bool)> = classes
            .iter()
            .map(|c| {
                (
                    c["name"].as_str().unwrap(),
                    c["kind"].as_str().unwrap(),
                    c["default"].as_bool().unwrap(),
                    c["allowExpansion"].as_bool().unwrap(),
                )
            })
            .collect();
        assert_eq!(
            summary,
            [
                ("local-path", "local", true, false),
                ("longhorn", "replicated", false, true)
            ]
        );
        assert_eq!(classes[0]["origin"]["kind"], "StorageClass");
        assert_eq!(body["errors"], json!([]));
    }

    #[tokio::test]
    async fn a_local_claim_names_its_node_and_a_longhorn_claim_is_not_pinned() {
        let body = storage(&cluster()).await;
        let claims: BTreeMap<&str, &Value> = body["claims"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| (c["claim"].as_str().unwrap(), c))
            .collect();
        let local = claims["web-data"];
        assert_eq!(
            (&local["storageClass"], &local["pinned"], &local["node"]),
            (&json!("local-path"), &json!(true), &json!("vps-3"))
        );
        assert_eq!(local["capacity"], "5Gi");
        assert_eq!(local["requested"], "5Gi");
        assert_eq!(local["owned"], false);
        let replicated = claims["files"];
        assert_eq!(replicated["owned"], true);
        assert_eq!(replicated["pinned"], false);
        assert!(replicated.get("node").is_none());
    }

    #[tokio::test]
    async fn a_claim_that_a_pod_without_a_service_mounts_is_mounted_until_the_pod_ends() {
        let cluster = cluster();
        let mounted = async |cluster: &MemoryCluster| {
            let body = storage(cluster).await;
            let claims = body["claims"]["items"].as_array().unwrap();
            let data = claims.iter().find(|c| c["claim"] == "web-data").unwrap();
            data["mounted"].clone()
        };
        assert_eq!(mounted(&cluster).await, false);
        let pod = |phase: &str| {
            from_value(json!({
                "metadata": {"name": "copy", "namespace": "shop"},
                "spec": {"containers": [{"name": "copy", "image": "busybox"}],
                    "volumes": [{"name": "data",
                        "persistentVolumeClaim": {"claimName": "web-data"}}]},
                "status": {"phase": phase}
            }))
            .unwrap()
        };
        cluster.update(|s| s.objects.get_mut("shop").unwrap().pods = vec![pod("Running")]);
        assert_eq!(mounted(&cluster).await, true);
        cluster.update(|s| s.objects.get_mut("shop").unwrap().pods = vec![pod("Succeeded")]);
        assert_eq!(mounted(&cluster).await, false);
        cluster.update(|s| {
            s.forbidden_in_namespaces = ["pods".to_owned()].into();
        });
        assert_eq!(mounted(&cluster).await, Value::Null);
        assert_ne!(storage(&cluster).await["errors"], json!([]));
    }

    #[tokio::test]
    async fn a_claim_says_since_when_no_pod_uses_it_only_while_kubernetes_and_the_pods_agree() {
        let cluster = cluster();
        let since = async |status: &str, pods: Value| {
            let condition = json!([{"type": "Unused", "status": status,
                "reason": "NoPodsUsingPVC", "lastTransitionTime": "2026-12-03T08:00:00Z"}]);
            cluster.update(|s| {
                let shop = s.objects.get_mut("shop").unwrap();
                shop.pods = from_value(pods).unwrap();
                for claim in &mut shop.persistent_volume_claims {
                    claim.status.as_mut().unwrap().conditions =
                        Some(from_value(condition.clone()).unwrap());
                }
            });
            let body = storage(&cluster).await;
            let claims = body["claims"]["items"].as_array().unwrap();
            let data = claims.iter().find(|c| c["claim"] == "web-data").unwrap();
            data["unusedSince"].clone()
        };
        let running = json!([{"metadata": {"name": "copy", "namespace": "shop"},
            "spec": {"containers": [], "volumes": [{"name": "data",
                "persistentVolumeClaim": {"claimName": "web-data"}}]},
            "status": {"phase": "Running"}}]);

        assert_eq!(since("True", json!([])).await, "2026-12-03T08:00:00Z");
        assert_eq!(since("False", json!([])).await, Value::Null);
        assert_eq!(since("True", running).await, Value::Null);
    }

    #[tokio::test]
    async fn catalog_local_path_disks_share_the_space_of_one_server() {
        let cluster = cluster();
        cluster.update(|s| {
            let id = "local-path-provisioner";
            let driver = "cluster.local/local-path-provisioner";
            let mut installed = class("installed", driver, false, false);
            installed["metadata"]["annotations"] = json!({
                "meta.helm.sh/release-name": id, "meta.helm.sh/release-namespace": id
            });
            s.storage_classes = Some(vec![
                from_value(class("local-path", driver, false, true)).unwrap(),
                from_value(installed).unwrap(),
            ]);
            let data = &mut s.objects.get_mut("shop").unwrap().persistent_volume_claims[0];
            data.metadata.annotations = Some(BTreeMap::from([(
                "volume.kubernetes.io/storage-provisioner".to_owned(),
                driver.to_owned(),
            )]));
        });
        let project = storage(&cluster).await;
        let (_, all) = send(&app(&cluster), "GET", "/api/v1/cluster/disks", None).await;
        for classes in [&project["classes"]["items"], &all["classes"]] {
            assert_eq!(classes[0]["kind"], "local", "{classes}");
            assert_eq!(classes[0]["ignoresSize"], true);
        }
        let claims = project["claims"]["items"].as_array().unwrap();
        assert!(
            claims
                .iter()
                .any(|c| c["claim"] == "web-data" && c["ignoresSize"] == true)
        );
    }

    #[tokio::test]
    async fn a_claim_says_whether_its_size_is_ignored_also_when_the_classes_are_refused() {
        let cluster = cluster();
        let ignored = async |cluster: &MemoryCluster| -> BTreeMap<String, Value> {
            storage(cluster).await["claims"]["items"]
                .as_array()
                .unwrap()
                .iter()
                .map(|c| {
                    let name = c["claim"].as_str().unwrap().to_owned();
                    (name, c["ignoresSize"].clone())
                })
                .collect()
        };
        let known = BTreeMap::from([
            ("files".to_owned(), json!(false)),
            ("web-data".to_owned(), json!(true)),
        ]);
        assert_eq!(ignored(&cluster).await, known);
        cluster.update(|s| {
            s.storage_classes = None;
            let claims = &mut s.objects.get_mut("shop").unwrap().persistent_volume_claims;
            for claim in claims {
                if claim.metadata.name.as_deref() == Some("web-data") {
                    claim.metadata.annotations = Some(BTreeMap::from([(
                        "volume.kubernetes.io/storage-provisioner".to_owned(),
                        "rancher.io/local-path".to_owned(),
                    )]));
                }
            }
        });
        let known = BTreeMap::from([
            ("files".to_owned(), Value::Null),
            ("web-data".to_owned(), json!(true)),
        ]);
        assert_eq!(ignored(&cluster).await, known);
    }

    #[tokio::test]
    async fn a_longhorn_claim_shows_its_healthy_copies() {
        let body = storage(&cluster()).await;
        let files = body["claims"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["claim"] == "files")
            .unwrap();
        let longhorn = &files["longhorn"];
        assert_eq!(longhorn["robustness"], "degraded");
        assert_eq!(
            (&longhorn["readyReplicas"], &longhorn["replicas"]),
            (&json!(2), &json!(3))
        );
        assert_eq!(longhorn["nodes"], json!(["node-of-r-1", "node-of-r-2"]));
        assert_eq!(body["errors"], json!([]));
    }

    #[tokio::test]
    async fn a_person_who_may_not_read_longhorn_sees_the_volume_without_its_details() {
        let cluster = cluster();
        cluster.update(|s| {
            s.forbidden_namespaces.insert("longhorn-system".to_owned());
        });
        let body = storage(&cluster).await;
        let files = body["claims"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["claim"] == "files")
            .unwrap();
        assert_eq!(files["volume"], "pvc-replicated");
        assert!(files.get("longhorn").is_none());
        assert_eq!(body["errors"], json!([]));
    }

    #[tokio::test]
    async fn a_degraded_volume_is_a_gap_on_the_service_that_mounts_it() {
        let cluster = cluster();
        uses_files(&cluster);
        let (gaps, _) = volume_gaps(&cluster).await;
        let [gap] = gaps.as_slice() else {
            panic!("one gap for the one service that mounts the degraded volume: {gaps:?}");
        };
        assert_eq!(gap["rule"], "degraded-volume");
        assert_eq!(gap["severity"], "advice");
        assert_eq!(gap["subject"]["name"], "files");
        assert_eq!(gap["fix"]["workload"]["name"], "web");
    }

    #[tokio::test]
    async fn a_volume_that_nothing_can_mount_is_a_problem_of_its_own() {
        let cluster = cluster();
        uses_files(&cluster);
        cluster.update(|s| {
            for object in &mut s.dynamic {
                if object.metadata.name.as_deref() == Some("pvc-replicated") {
                    object.data["status"]["robustness"] = json!("faulted");
                }
            }
        });
        let (gaps, _) = volume_gaps(&cluster).await;
        let [gap] = gaps.as_slice() else {
            panic!("one gap for the one service that mounts the volume: {gaps:?}");
        };
        assert_eq!(gap["rule"], "faulted-volume");
        assert_eq!(gap["group"], "broken");
        assert_eq!(gap["severity"], "warning");
    }

    #[tokio::test]
    async fn a_person_who_may_not_read_longhorn_gets_no_volume_gap_and_no_error() {
        let cluster = cluster();
        uses_files(&cluster);
        cluster.update(|s| {
            s.forbidden_namespaces.insert("longhorn-system".to_owned());
        });
        let (gaps, errors) = volume_gaps(&cluster).await;
        assert_eq!(gaps, Vec::<Value>::new());
        assert!(
            !errors.to_string().contains("longhorn"),
            "a refused Longhorn read is no error: {errors}"
        );
    }

    #[tokio::test]
    async fn refused_classes_and_volumes_are_named_and_the_claims_stay() {
        let cluster = cluster();
        cluster.update(|s| {
            s.storage_classes = None;
            s.forbidden_resources.insert("persistentvolumes".to_owned());
        });
        let body = storage(&cluster).await;
        assert_eq!(
            body["classes"]["error"]["denied"],
            json!({"verb": "list", "group": "storage.k8s.io", "resource": "storageclasses"})
        );
        let refused: Vec<&Value> = body["errors"]
            .as_array()
            .unwrap()
            .iter()
            .map(|u| &u["denied"])
            .collect();
        assert_eq!(
            refused,
            [
                &json!({"verb": "get", "group": "", "resource": "persistentvolumes", "name": "pvc-replicated"})
            ]
        );
        let claims = body["claims"]["items"].as_array().unwrap();
        assert_eq!(claims.len(), 2);
        assert!(claims.iter().all(|c| c.get("pinned").is_none()));
        assert_eq!(claims[0]["storageClass"], "longhorn");
    }

    #[tokio::test]
    async fn a_restored_claim_replaces_the_old_one_and_the_deployment_recreates() {
        let cluster = cluster();
        cluster.update(|s| {
            let shop = s.objects.get_mut("shop").unwrap();
            shop.persistent_volume_claims
                .push(from_value(claim("web-data-restored", "local-path", "pvc-new")).unwrap());
            shop.deployments.push(
                from_value(json!({
                    "metadata": {"name": "web", "namespace": "shop", "generation": 2},
                    "spec": {"selector": {"matchLabels": {"app": "web"}},
                        "strategy": {"type": "RollingUpdate",
                                     "rollingUpdate": {"maxSurge": 1}},
                        "template": {"metadata": {"labels": {"app": "web"}},
                            "spec": {"containers": [{"name": "web", "image": "nginx",
                                "volumeMounts": [{"name": "data", "mountPath": "/data"}]}],
                            "volumes": [{"name": "data",
                                "persistentVolumeClaim": {"claimName": "web-data"}}]}}}
                }))
                .unwrap(),
            );
        });
        let claims = || {
            cluster
                .inspect(|s| s.objects["shop"].persistent_volume_claims.clone())
                .unwrap()
        };
        let before = claims();
        let app = app(&cluster);
        crate::support::planned_and_applied(
            &app,
            "shop",
            json!([{"op": "swapClaim", "workload": {"kind": "Deployment", "name": "web"},
                    "from": "web-data", "to": "web-data-restored"}]),
        )
        .await;
        let web = cluster
            .inspect(|s| s.objects["shop"].deployments[0].clone())
            .unwrap();
        let web = serde_json::to_value(web).unwrap();
        assert_eq!(
            web["spec"]["template"]["spec"]["volumes"][0]["persistentVolumeClaim"]["claimName"],
            "web-data-restored"
        );
        assert_eq!(web["spec"]["strategy"], json!({"type": "Recreate"}));
        assert_eq!(claims(), before);

        let (status, _) = crate::common::plan_and_apply(
            &app,
            "shop",
            json!([{"op": "swapClaim", "workload": {"kind": "Deployment", "name": "web"},
                    "from": "web-data-restored", "to": "missing"}]),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
}
