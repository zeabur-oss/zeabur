//! The write contract (`contract/mod.rs`) against the in-memory cluster the API tests use. The
//! same behaviours run against k3s in `kubernetes.rs`.

#![allow(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "tests build JSON fixtures"
)]

#[cfg(test)]
mod contract;

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::time::Duration;

    use futures_util::StreamExt as _;
    use serde_json::json;
    use zeabur_kube::files::{self, Failure, FileError, FilePath, Target, Transfer};
    use zeabur_kube::k8s_openapi::api::core::v1::Pod;
    use zeabur_kube::memory::{MemoryCluster, MemoryFiles, State};
    use zeabur_kube::{Cluster as _, NamespaceObjects, ObjectTarget, WriteBody, WriteRequest};

    use super::contract;

    const NAMESPACE: &str = "shop";

    fn cluster() -> MemoryCluster {
        MemoryCluster::new(State::default())
    }

    /// The in-memory cluster returns the warnings a test sets for an object with each write of
    /// it, as kube-apiserver returns its `Warning` headers.
    #[tokio::test]
    async fn a_write_returns_the_warnings_set_for_its_object() {
        let warning = "would violate PodSecurity \"restricted:latest\": runAsNonRoot != true";
        let cluster = MemoryCluster::new(State {
            write_warnings: BTreeMap::from([(
                "ConfigMap/settings".to_owned(),
                vec![warning.to_owned()],
            )]),
            ..State::default()
        });
        let target = |name: &str| ObjectTarget {
            api_version: "v1".to_owned(),
            kind: "ConfigMap".to_owned(),
            plural: "configmaps".to_owned(),
            namespace: NAMESPACE.to_owned(),
            name: name.to_owned(),
        };
        let create = |name: &str, dry_run| WriteRequest {
            target: target(name),
            body: WriteBody::Create(json!({
                "apiVersion": "v1", "kind": "ConfigMap", "metadata": {"name": name}
            })),
            dry_run,
        };
        for dry_run in [true, false] {
            let written = cluster.write(&create("settings", dry_run)).await.unwrap();
            assert_eq!(written.warnings, [warning], "dry run: {dry_run}");
        }
        let other = cluster.write(&create("other", false)).await.unwrap();
        assert_eq!(other.warnings, Vec::<String>::new());
    }

    #[tokio::test]
    async fn a_patch_whose_tests_hold_is_stored_as_computed() {
        contract::a_patch_whose_tests_hold_is_stored_as_computed(&cluster(), NAMESPACE).await;
    }

    #[tokio::test]
    async fn a_test_that_fails_refuses_the_write_and_stores_nothing() {
        contract::a_test_that_fails_refuses_the_write_and_stores_nothing(&cluster(), NAMESPACE)
            .await;
    }

    #[tokio::test]
    async fn a_taken_name_is_refused_and_a_missing_object_is_not_found() {
        contract::a_taken_name_is_refused_and_a_missing_object_is_not_found(&cluster(), NAMESPACE)
            .await;
    }

    #[tokio::test]
    async fn a_secret_read_generically_keeps_its_keys_but_not_its_values() {
        contract::a_secret_read_generically_keeps_its_keys_but_not_its_values(
            &cluster(),
            NAMESPACE,
        )
        .await;
    }

    #[tokio::test]
    async fn a_dry_run_validates_strictly_and_stores_nothing() {
        contract::a_dry_run_validates_strictly_and_stores_nothing(&cluster(), NAMESPACE).await;
    }

    #[tokio::test]
    async fn of_concurrent_patches_of_one_version_exactly_one_is_stored() {
        contract::of_concurrent_patches_of_one_version_exactly_one_is_stored(&cluster(), NAMESPACE)
            .await;
    }

    #[tokio::test]
    async fn apply_prunes_only_omitted_fields_owned_exclusively() {
        contract::apply_prunes_only_omitted_fields_owned_exclusively(&cluster(), NAMESPACE).await;
    }

    #[tokio::test]
    async fn namespace_reads_report_failures_for_the_requested_kinds() {
        let cluster = cluster();
        cluster.update(|s| {
            s.broken.insert("list services".to_owned());
        });
        assert!(cluster.namespace_workloads(NAMESPACE).await.is_ok());
        let failed = cluster.namespace_objects(NAMESPACE).await.unwrap_err();
        assert_eq!(failed.code(), Some(503));
        cluster.update(|s| {
            s.broken.clear();
            s.granted_reads = Some(["list services".to_owned()].into());
        });
        assert!(cluster.namespace_objects(NAMESPACE).await.is_ok());
        assert!(
            cluster
                .namespace_workloads(NAMESPACE)
                .await
                .unwrap_err()
                .is_refused()
        );
        cluster.update(|s| s.granted_reads = Some(std::collections::BTreeSet::new()));
        assert!(
            cluster
                .namespace_objects(NAMESPACE)
                .await
                .unwrap_err()
                .is_refused()
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_watch_requires_list_then_watch() {
        let cluster = cluster();
        let resource = zeabur_kube::ResourceRef::new("", "v1", "configmaps", "ConfigMap");
        let watch =
            || cluster.watch_object(&resource, Some(NAMESPACE), "web", Duration::from_secs(30));
        cluster.update(|s| s.granted_reads = Some(["get configmaps".to_owned()].into()));
        assert!(watch().next().await.unwrap().unwrap_err().is_refused());
        cluster.update(|s| s.granted_reads = Some(["list configmaps".to_owned()].into()));
        let mut states = watch();
        assert!(states.next().await.unwrap().unwrap().is_none());
        assert!(states.next().await.unwrap().unwrap_err().is_refused());
        assert!(states.next().await.is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn list_and_watch_show_secret_keys_without_get() {
        let cluster = cluster();
        let resource = zeabur_kube::ResourceRef::new("", "v1", "secrets", "Secret");
        cluster.update(|s| {
            s.granted_reads = Some(["list secrets".to_owned(), "watch secrets".to_owned()].into());
        });
        let mut states =
            cluster.watch_object(&resource, Some(NAMESPACE), "db", Duration::from_secs(30));
        assert!(states.next().await.unwrap().unwrap().is_none());
        cluster.update(|s| {
            s.dynamic.push(serde_json::from_value(json!({
                "apiVersion": "v1", "kind": "Secret", "metadata": {"name": "db", "namespace": NAMESPACE},
                "data": {"password": "dGVzdA=="}
            })).unwrap());
        });
        let secret = states.next().await.unwrap().unwrap().unwrap();
        assert_eq!(secret.data.get("data"), Some(&json!({"password": ""})));
    }

    #[tokio::test]
    async fn a_watch_follows_an_object_until_it_is_deleted() {
        contract::a_watch_follows_an_object_until_it_is_deleted(&cluster(), NAMESPACE).await;
    }

    #[tokio::test]
    async fn a_deletion_keeps_to_its_preconditions() {
        contract::a_deletion_keeps_to_its_preconditions(&cluster(), NAMESPACE).await;
    }

    #[tokio::test]
    async fn an_apply_conflicts_on_a_field_another_manager_owns_until_it_is_forced() {
        contract::an_apply_conflicts_on_a_field_another_manager_owns_until_it_is_forced(
            &cluster(),
            NAMESPACE,
        )
        .await;
    }

    #[tokio::test]
    async fn a_creation_as_a_manager_is_an_apply_that_never_changes_an_object() {
        contract::a_creation_as_a_manager_is_an_apply_that_never_changes_an_object(
            &cluster(),
            NAMESPACE,
        )
        .await;
    }

    /// Given fields Zeabur wrote before, when it patches the object again, then its entry keeps
    /// them, as in kube-apiserver. A lost field reads as one the patch took from its manager.
    #[tokio::test]
    async fn a_patch_keeps_the_fields_its_manager_has() {
        let fields = json!({"f:data": {"f:a": {}}});
        let object = serde_json::from_value(json!({
            "apiVersion": "v1", "kind": "ConfigMap",
            "metadata": {"name": "app", "namespace": NAMESPACE, "resourceVersion": "1",
                "managedFields": [{"manager": "zeabur", "operation": "Update",
                    "apiVersion": "v1", "time": "2026-01-01T00:00:00Z",
                    "fieldsType": "FieldsV1", "fieldsV1": fields}]},
            "data": {"a": "1"}
        }))
        .unwrap();
        let cluster = MemoryCluster::new(State {
            dynamic: vec![object],
            now: 1_800_000_000,
            ..State::default()
        });
        let patch = WriteRequest {
            target: ObjectTarget {
                api_version: "v1".to_owned(),
                kind: "ConfigMap".to_owned(),
                plural: "configmaps".to_owned(),
                namespace: NAMESPACE.to_owned(),
                name: "app".to_owned(),
            },
            body: WriteBody::JsonPatch(json!([
                {"op": "replace", "path": "/data/a", "value": "2"}
            ])),
            dry_run: false,
        };

        let written = cluster.write(&patch).await.unwrap().object.unwrap();

        let entries = &written["metadata"]["managedFields"];
        assert_eq!(entries.as_array().unwrap().len(), 1);
        assert_eq!(entries[0]["fieldsV1"], fields);
        assert_eq!(entries[0]["time"], "2027-01-15T08:00:00Z");
    }

    /// A cluster with the pod `web`, which holds the file `/data/a.txt`.
    fn with_pod(change: impl FnOnce(&mut State)) -> MemoryCluster {
        let mut pod = Pod::default();
        pod.metadata.name = Some("web".to_owned());
        let mut files = MemoryFiles::default();
        files.file("/data/a.txt", "a");
        let mut state = State {
            objects: BTreeMap::from([(
                NAMESPACE.to_owned(),
                NamespaceObjects {
                    pods: vec![pod],
                    ..NamespaceObjects::default()
                },
            )]),
            files: BTreeMap::from([("shop/web".to_owned(), files)]),
            ..State::default()
        };
        change(&mut state);
        MemoryCluster::new(state)
    }

    fn web(cluster: &MemoryCluster) -> Target<'_> {
        Target {
            cluster,
            namespace: NAMESPACE,
            pod: "web",
            container: "web",
        }
    }

    fn path(path: &str) -> FilePath {
        FilePath::parse(path).unwrap()
    }

    /// More than Zeabur keeps and one pipe holds.
    fn long_error() -> Vec<u8> {
        b"rm: cannot remove '/data/a.txt': Permission denied\n".repeat(4000)
    }

    async fn soon<T>(answer: impl Future<Output = T>) -> T {
        tokio::time::timeout(Duration::from_secs(5), answer)
            .await
            .expect("the exec stream hangs")
    }

    fn denied<T>(answer: &Result<T, FileError>) -> bool {
        matches!(
            answer,
            Err(FileError::Failed {
                failure: Failure::PermissionDenied,
                ..
            })
        )
    }

    #[tokio::test]
    async fn a_destination_needs_a_definite_stat_answer() {
        let to = path("/data/b.txt");
        let key = format!(
            "shop/web {}",
            files::stat_command(std::slice::from_ref(&to), false).join(" ")
        );
        for (stdout, stderr) in [
            ("", None),
            ("81a4 1 0 /data/b.txt\nextra", None),
            (
                "",
                Some("stat: cannot stat '/data/b.txt': Permission denied"),
            ),
            ("", Some("")),
        ] {
            let cluster = with_pod(|s| {
                s.stream_output
                    .insert(key.clone(), stdout.as_bytes().to_vec());
                if let Some(message) = stderr {
                    s.stream_error
                        .insert(key.clone(), message.as_bytes().to_vec());
                }
                s.files
                    .get_mut("shop/web")
                    .unwrap()
                    .file(to.as_str(), "original");
            });
            if stderr.is_none() {
                assert!(matches!(
                    files::stat(web(&cluster), &to).await,
                    Err(FileError::Protocol(_))
                ));
            }
            for how in [Transfer::Move, Transfer::Copy] {
                let result =
                    files::transfer(web(&cluster), how, &path("/data/a.txt"), &to, false).await;
                assert!(result.is_err(), "{how:?} {stdout:?} {stderr:?}");
                assert_eq!(
                    files::read(web(&cluster), &to, 20).await.unwrap(),
                    b"original"
                );
            }
        }
        let cluster = with_pod(|_| {});
        assert_eq!(files::stat(web(&cluster), &to).await.unwrap(), None);
        let stats = files::stat_all(web(&cluster), &[to, path("/data/a.txt")], false)
            .await
            .unwrap();
        assert!(matches!(stats.as_slice(), [None, Some(file)] if file.size == 1));
    }

    #[tokio::test]
    async fn only_the_temporary_replacement_starts_with_mode_0600() {
        let cluster = with_pod(|s| {
            s.files
                .get_mut("shop/web")
                .unwrap()
                .stalled
                .push("chown".to_owned());
        });
        upload(&cluster, 1, vec![Ok(vec![1])]).await.unwrap();
        let file = path("/data/a.txt");
        let body = futures_util::stream::iter([Ok::<_, &str>(vec![2])]);
        let replace = files::replace(web(&cluster), &file, 1, Box::pin(body));
        let inspect = async {
            loop {
                let mut ready = false;
                cluster.update(|s| {
                    let files = &s.files["shop/web"];
                    if let Some(tmp) = files
                        .nodes
                        .keys()
                        .find(|p| p.starts_with("/data/.zeabur-upload-"))
                    {
                        assert_eq!(files.rights[tmp].1, "600");
                        assert_eq!(files.rights["/data/b.bin"].1, "644");
                        ready = true;
                    }
                });
                if ready {
                    return;
                }
                tokio::task::yield_now().await;
            }
        };
        tokio::select! {
            result = replace => panic!("{result:?}"),
            () = soon(inspect) => {}
        }
    }

    #[tokio::test]
    async fn a_download_stops_at_an_invalid_header() {
        let cluster = with_pod(|s| {
            s.stream_output
                .insert("shop/web".to_owned(), vec![0xFF; 128 * 1024]);
        });
        let result = soon(files::download(web(&cluster), &path("/data/a.txt"), 10)).await;
        assert!(matches!(result, Err(FileError::Protocol(_))));
    }

    #[tokio::test]
    async fn a_command_that_fails_with_a_long_error_is_refused_with_it() {
        let cluster = with_pod(|s| {
            s.stream_error.insert("shop/web".to_owned(), long_error());
        });
        let removed = soon(files::remove(web(&cluster), &path("/data"))).await;
        assert!(denied(&removed));
    }

    /// A folder such as `/tmp` takes new files but lets nobody rename another user's.
    #[tokio::test]
    async fn a_file_that_may_not_be_replaced_leaves_everything_where_it_was() {
        let cluster = with_pod(|s| {
            let files = s.files.get_mut("shop/web").unwrap();
            files.file("/data/b.txt", "b");
            files.read_only.push("/data/b.txt".to_owned());
        });
        let nodes = || {
            let mut nodes = BTreeMap::new();
            cluster.update(|s| nodes.clone_from(&s.files["shop/web"].nodes));
            nodes
        };
        let before = nodes();
        for how in [Transfer::Move, Transfer::Copy] {
            let (from, to) = (path("/data/a.txt"), path("/data/b.txt"));
            let moved = soon(files::transfer(web(&cluster), how, &from, &to, true)).await;
            assert!(
                matches!(
                    moved,
                    Err(FileError::Failed {
                        failure: Failure::ReadOnly,
                        ..
                    })
                ),
                "{moved:?}"
            );
            assert_eq!(nodes(), before, "{how:?}");
        }
    }

    #[tokio::test]
    async fn an_upload_that_fails_with_a_long_error_is_refused_with_it() {
        let cluster = with_pod(|s| {
            s.stream_error.insert("shop/web".to_owned(), long_error());
        });
        assert!(denied(&upload(&cluster, 1, vec![Ok(vec![0])]).await));
    }

    /// Uploads `chunks`, announced as `size` bytes, as `/data/b.bin`.
    async fn upload(
        cluster: &MemoryCluster,
        size: usize,
        chunks: Vec<Result<Vec<u8>, &str>>,
    ) -> Result<(), FileError> {
        let body = Box::pin(futures_util::stream::iter(chunks));
        let folder = path("/data");
        soon(files::upload(
            web(cluster),
            &folder,
            "b.bin",
            size as u64,
            body,
        ))
        .await
    }

    #[tokio::test]
    async fn an_upload_whose_command_ends_early_is_refused_with_its_error() {
        let cluster = with_pod(|s| {
            let error = b"tar: b.bin: Cannot open: Read-only file system\n".to_vec();
            s.stream_error.insert("shop/web".to_owned(), error);
        });
        let uploaded = upload(&cluster, 1 << 20, vec![Ok(vec![0; 1 << 20])]).await;
        assert!(
            matches!(
                uploaded,
                Err(FileError::Failed {
                    failure: Failure::ReadOnly,
                    ..
                })
            ),
            "{uploaded:?}"
        );
    }

    #[tokio::test]
    async fn an_upload_whose_command_succeeds_before_the_last_bytes_are_written_is_done() {
        let cluster = with_pod(|s| {
            s.stream_output.insert("shop/web".to_owned(), Vec::new());
        });
        let uploaded = upload(&cluster, 1 << 20, vec![Ok(vec![0; 1 << 20])]).await;
        assert!(uploaded.is_ok(), "{uploaded:?}");
    }

    #[tokio::test]
    async fn an_upload_with_a_wrong_or_broken_body_ends_with_an_error() {
        for (size, chunks) in [
            (200_000, vec![Ok(vec![0; 100_000])]),
            (100_000, vec![Ok(vec![0; 100_000]), Ok(vec![0; 100_000])]),
            (200_000, vec![Ok(vec![0; 100_000]), Err("reset")]),
        ] {
            let uploaded = upload(&with_pod(|_| {}), size, chunks).await;
            assert!(uploaded.is_err(), "{size}");
        }
    }

    #[tokio::test]
    async fn a_download_that_fails_with_a_long_error_is_refused_with_it() {
        let cluster = with_pod(|s| {
            s.stream_error.insert("shop/web".to_owned(), long_error());
        });
        let file = path("/data/a.txt");
        let download = soon(files::download(web(&cluster), &file, 10)).await;
        assert!(denied(&download));
    }

    #[tokio::test]
    async fn an_archive_that_fails_with_a_long_error_ends_with_it() {
        let cluster = with_pod(|s| {
            s.stream_output
                .insert("shop/web".to_owned(), b"part".to_vec());
            s.stream_error.insert("shop/web".to_owned(), long_error());
        });
        let archive = files::archive(web(&cluster), &path("/data"), 10)
            .await
            .unwrap();
        let chunks = soon(archive.collect::<Vec<_>>()).await;
        let [Ok(part), Err(error)] = chunks.as_slice() else {
            panic!("{chunks:?}")
        };
        assert_eq!(part, b"part");
        assert!(error.to_string().contains("Permission denied"), "{error}");
    }

    /// `find` writes a line for each folder it may not enter.
    #[tokio::test]
    async fn a_search_with_a_long_error_still_shows_everything_it_found() {
        let cluster = with_pod(|s| {
            let find = "shop/web find /data/. -mindepth 1 -iname *a* -print0".to_owned();
            s.stream_output
                .insert(find.clone(), b"/data/./a.txt\0".to_vec());
            s.stream_error.insert(find, long_error());
        });
        let folder = path("/data");
        let found = soon(files::search(web(&cluster), &folder, "a", 10, |_| false))
            .await
            .unwrap();
        let paths: Vec<_> = found.entries.into_iter().map(|(path, _)| path).collect();
        assert_eq!(paths, [path("/data/a.txt")]);
        assert!(!found.more);
    }

    #[tokio::test]
    async fn output_past_its_limit_is_cut_without_waiting_for_the_command() {
        let cluster = with_pod(|s| {
            s.stream_output
                .insert("shop/web".to_owned(), b"1\n".repeat(1024 * 1024));
        });
        let size = soon(files::within(web(&cluster), &path("/data"), u64::MAX)).await;
        assert!(matches!(size, Err(FileError::TooLarge { .. })), "{size:?}");
    }

    #[tokio::test]
    async fn a_search_past_its_limit_is_cut_without_waiting_for_the_command() {
        let cluster = with_pod(|s| {
            s.stream_output.insert(
                "shop/web find /data/. -mindepth 1 -iname *a* -print0".to_owned(),
                b"/data/./a.txt\0".repeat(100_000),
            );
        });
        let folder = path("/data");
        let found = soon(files::search(web(&cluster), &folder, "a", 1, |_| false))
            .await
            .unwrap();
        assert!(found.more);
    }

    #[tokio::test]
    async fn a_kind_is_described_with_every_schema_it_refers_to() {
        contract::a_kind_is_described_with_every_schema_it_refers_to(&cluster()).await;
    }

    #[tokio::test]
    async fn an_unnamed_service_port_reaches_its_named_target() {
        let cluster = with_pod(|s| {
            let objects = s.objects.get_mut(NAMESPACE).unwrap();
            objects.namespace = NAMESPACE.to_owned();
            objects.services.push(
                serde_json::from_value(json!({
                    "metadata": {"name": "web", "namespace": NAMESPACE},
                    "spec": {"ports": [{"port": 80, "targetPort": "http"}]}
                }))
                .unwrap(),
            );
            for name in ["other", "web"] {
                s.dynamic.push(serde_json::from_value(json!({
                    "apiVersion": "discovery.k8s.io/v1", "kind": "EndpointSlice",
                    "metadata": {"name": name, "namespace": NAMESPACE,
                        "labels": {"kubernetes.io/service-name": name}},
                    "addressType": "IPv4", "ports": [{"name": "", "port": 8080}],
                    "endpoints": [{"addresses": ["10.0.0.1"], "targetRef": {"kind":"Pod", "name":name}}]
                })).unwrap());
            }
        });
        let target = zeabur_kube::forward::ready_pod(&cluster, NAMESPACE, "web", 80)
            .await
            .unwrap();
        assert_eq!((target.pod.as_str(), target.port), ("web", 8080));
    }

    #[tokio::test]
    async fn a_forward_takes_the_tcp_port_of_a_number_that_is_also_udp() {
        use zeabur_kube::forward::{NoPod, ready_pod};
        let port = |name: &str, protocol: &str, number: u16| json!({"name": name, "protocol": protocol, "port": number});
        let cluster = cluster();
        cluster.update(|state| {
            state.objects.insert(
                NAMESPACE.to_owned(),
                NamespaceObjects {
                    namespace: NAMESPACE.to_owned(),
                    services: vec![
                        serde_json::from_value(json!({
                            "metadata": {"name": "dns", "namespace": NAMESPACE},
                            "spec": {"ports": [port("dns", "UDP", 53), port("dns-tcp", "TCP", 53),
                                               port("quic", "UDP", 443)]},
                        }))
                        .unwrap(),
                    ],
                    ..NamespaceObjects::default()
                },
            );
            state.dynamic.push(
                serde_json::from_value(json!({
                    "apiVersion": "discovery.k8s.io/v1", "kind": "EndpointSlice",
                    "metadata": {"name": "dns-x", "namespace": NAMESPACE,
                                 "labels": {"kubernetes.io/service-name": "dns"}},
                    "addressType": "IPv4",
                    "ports": [port("dns", "UDP", 5353), port("dns-tcp", "TCP", 5354)],
                    "endpoints": [{"addresses": ["10.0.0.9"], "conditions": {"ready": true},
                                   "targetRef": {"kind": "Pod", "name": "dns-0"}}],
                }))
                .unwrap(),
            );
        });
        let target = ready_pod(&cluster, NAMESPACE, "dns", 53).await.unwrap();
        assert_eq!((target.pod.as_str(), target.port), ("dns-0", 5354));
        let refused = ready_pod(&cluster, NAMESPACE, "dns", 443).await;
        assert!(matches!(refused, Err(NoPod::NotTcp(443))));
        let absent = ready_pod(&cluster, NAMESPACE, "dns", 80).await;
        assert!(matches!(absent, Err(NoPod::NoPort(80))));
    }
}
