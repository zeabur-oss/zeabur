//! What Zeabur needs from kube-rs, checked against a real kube-apiserver: JSON Patch writes with
//! the `zeabur` field manager and their `test` preconditions, creations, dry runs, and that a
//! [`UserClient`] acts as the person whose token it carries, with that person's rights and no
//! others. Revoking a right is checked through the API (`zeabur-api`'s cluster tests).
//!
//! These tests need a disposable cluster where the current kubeconfig context is cluster admin
//! (CONTRIBUTING.md, "Tests"). The admin connection only prepares a namespace, a service account
//! standing in for a person, and its RBAC; every assertion is made through a [`UserClient`]
//! built from that account's token.
//!
//! The write contract (`contract/mod.rs`) runs here against k3s as the person, as it runs against
//! the in-memory cluster in `memory.rs`.

#![allow(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "tests build JSON fixtures"
)]

#[cfg(test)]
mod contract;

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use k8s_openapi::api::authentication::v1::SelfSubjectReview;
    use k8s_openapi::api::core::v1::{ConfigMap, Namespace, Node, Pod, ResourceQuota};
    use k8s_openapi::api::rbac::v1::{ClusterRole, ClusterRoleBinding, Role, RoleBinding};
    use k8s_openapi::apiextensions_apiserver::pkg::apis::apiextensions::v1::CustomResourceDefinition;
    use kube::api::{Api, ListParams, Patch, PatchParams, PostParams};
    use serde_json::json;
    use zeabur_kube::{
        Cluster as _, ClusterError, ClusterExt as _, ExecRequest, ExitStatus, Identity,
        ObjectTarget, ResourceRef, TerminalSize, WriteBody, WriteRequest,
    };
    use zeabur_test_support::sandbox::{PERSON, Sandbox, create, quota_refuses};
    use zeabur_test_support::wait::until;

    use super::contract;

    /// The person's Role: ConfigMaps in full, Pods to read (and exec into, where a test adds
    /// it), Deployments to create and patch.
    fn rules() -> serde_json::Value {
        json!([
            {"apiGroups": [""], "resources": ["configmaps"],
             "verbs": ["get", "list", "watch", "create", "patch", "delete"]},
            {"apiGroups": [""], "resources": ["pods"], "verbs": ["get"]},
            {"apiGroups": ["apps"], "resources": ["deployments"],
             "verbs": ["get", "create", "patch"]}
        ])
    }

    fn status_code(error: &kube::Error) -> Option<u16> {
        if let kube::Error::Api(status) = error {
            Some(status.code)
        } else {
            None
        }
    }

    #[tokio::test]
    #[ignore = "needs a disposable cluster"]
    async fn the_client_is_the_person_and_nobody_else() {
        let sandbox = Sandbox::new("zeabur-whoami", rules()).await;
        let review = Api::<SelfSubjectReview>::all(sandbox.user().kube().clone())
            .create(&PostParams::default(), &SelfSubjectReview::default())
            .await
            .expect("self subject review");
        let username = review
            .status
            .and_then(|s| s.user_info)
            .and_then(|u| u.username);
        assert_eq!(
            username.as_deref(),
            Some(format!("system:serviceaccount:{}:{PERSON}", sandbox.namespace()).as_str())
        );
        // Outside the person's rights: another namespace.
        let elsewhere = Api::<ConfigMap>::namespaced(sandbox.user().kube().clone(), "default");
        let error = elsewhere.list(&ListParams::default()).await.unwrap_err();
        assert_eq!(status_code(&error), Some(403), "{error}");
    }

    /// One API group with two kinds: `Gadget` at `v1`, the group's preferred version, and
    /// `Gizmo` at `v1beta1` only, as an operator serves kinds it has not moved to `v1` yet.
    #[tokio::test]
    #[ignore = "needs a disposable cluster"]
    async fn a_kind_outside_the_preferred_version_is_served() {
        let sandbox = Sandbox::new("zeabur-versions", rules()).await;
        let group = format!("{}.example.com", sandbox.namespace());
        let crds = Api::<CustomResourceDefinition>::all(sandbox.admin().clone());
        for (plural, kind, version) in [("gadgets", "Gadget", "v1"), ("gizmos", "Gizmo", "v1beta1")]
        {
            let name = format!("{plural}.{group}");
            sandbox.delete_crd(&name);
            let crd = json!({
                "metadata": {"name": name},
                "spec": {
                    "group": group,
                    "scope": "Namespaced",
                    "names": {"plural": plural, "singular": plural.trim_end_matches('s'), "kind": kind},
                    "versions": [{
                        "name": version, "served": true, "storage": true,
                        "schema": {"openAPIV3Schema": {
                            "type": "object", "x-kubernetes-preserve-unknown-fields": true}},
                    }],
                },
            });
            crds.create(
                &PostParams::default(),
                &serde_json::from_value(crd).unwrap(),
            )
            .await
            .expect("custom resource definition");
        }

        let ours = until(
            "both kinds to be served",
            Duration::from_secs(60),
            async || {
                let served = sandbox.user().served_resources().await.expect("discovery");
                let ours: Vec<(String, String)> = served
                    .into_iter()
                    .filter(|r| r.group == group)
                    .map(|r| (r.kind, r.version))
                    .collect();
                if ours.len() == 2 {
                    Ok(ours)
                } else {
                    Err(format!("{ours:?}"))
                }
            },
        )
        .await;
        assert_eq!(
            ours,
            [
                ("Gadget".to_owned(), "v1".to_owned()),
                ("Gizmo".to_owned(), "v1beta1".to_owned()),
            ]
        );
    }

    #[tokio::test]
    #[ignore = "needs a disposable cluster"]
    async fn any_served_resource_is_read_generically_as_the_person() {
        let sandbox = Sandbox::new("zeabur-generic", rules()).await;
        let user = sandbox.user();
        sandbox
            .user_api::<ConfigMap>()
            .create(
                &PostParams::default(),
                &serde_json::from_value(json!({
                    "metadata": {"name": "app"}, "data": {"mode": "fast"}
                }))
                .unwrap(),
            )
            .await
            .expect("config map");
        let served = user.served_resources().await.expect("discovery");
        let config_maps = served
            .iter()
            .find(|r| r.group.is_empty() && r.resource == "configmaps")
            .expect("config maps are served");
        assert!(config_maps.namespaced && config_maps.listable());
        assert_eq!(user.serves("v1").await.expect("core"), Some(true));
        assert_eq!(user.serves("apps/v1").await.expect("apps"), Some(true));

        let resource = config_maps.as_ref();
        let names: Vec<String> = user
            .list_metadata(&resource, Some(sandbox.namespace()))
            .await
            .expect("metadata")
            .expect("served")
            .into_iter()
            .filter_map(|m| m.name)
            .collect();
        assert!(names.contains(&"app".to_owned()), "{names:?}");
        let object = user
            .get_object(&resource, Some(sandbox.namespace()), "app")
            .await
            .expect("get")
            .expect("served");
        assert_eq!(object.data["data"]["mode"], "fast");
        let missing = user
            .get_object(&resource, Some(sandbox.namespace()), "nope")
            .await;
        assert_eq!(missing.unwrap_err().code(), Some(404));

        // Secrets are outside the person's role: refused, not "not installed".
        let secrets = ResourceRef::new("", "v1", "secrets", "Secret");
        let refused = user
            .list_metadata(&secrets, Some(sandbox.namespace()))
            .await;
        assert_eq!(refused.unwrap_err().code(), Some(403));

        // The listing path skips discovery and may be served from the watch cache.
        let cached: Vec<String> = user
            .list_served_metadata(&resource, sandbox.namespace())
            .await
            .expect("metadata")
            .expect("served")
            .into_iter()
            .filter_map(|m| m.name)
            .collect();
        assert!(cached.contains(&"app".to_owned()), "{cached:?}");
    }

    /// The ConfigMap `name` of the sandbox, as a write addresses it.
    fn configmap(sandbox: &Sandbox, name: &str) -> ObjectTarget {
        ObjectTarget {
            api_version: "v1".to_owned(),
            kind: "ConfigMap".to_owned(),
            plural: "configmaps".to_owned(),
            namespace: sandbox.namespace().to_owned(),
            name: name.to_owned(),
        }
    }

    /// A read goes first and discovery only explains a refusal or a `get` that answers `404`:
    /// an API that is not installed is `None` whether or not the person may read it, and a
    /// refusal of an installed one stays a refusal.
    #[tokio::test]
    #[ignore = "needs a disposable cluster"]
    async fn a_refusal_is_told_from_an_api_that_is_not_installed() {
        let mut role = rules();
        role.as_array_mut().expect("rules").push(json!({
            "apiGroups": ["gone.example.com"], "resources": ["things"], "verbs": ["get", "list"]
        }));
        let sandbox = Sandbox::new("zeabur-absent", role).await;
        let user = sandbox.user();
        let namespace = Some(sandbox.namespace());
        let allowed = ResourceRef::new("gone.example.com", "v1", "things", "Thing");
        let forbidden = ResourceRef::new("absent.example.com", "v1", "things", "Thing");
        let secrets = ResourceRef::new("", "v1", "secrets", "Secret");
        let config_maps = ResourceRef::new("", "v1", "configmaps", "ConfigMap");

        // Allowed but not installed: kube-apiserver answers 404.
        assert!(
            user.list_objects(&allowed, namespace)
                .await
                .unwrap()
                .is_none()
        );
        assert!(
            user.list_metadata(&allowed, namespace)
                .await
                .unwrap()
                .is_none()
        );
        assert!(
            user.get_object(&allowed, namespace, "a")
                .await
                .unwrap()
                .is_none()
        );
        // Not allowed and not installed: kube-apiserver answers 403, discovery says 404.
        assert!(
            user.list_objects(&forbidden, namespace)
                .await
                .unwrap()
                .is_none()
        );
        assert!(
            user.list_metadata(&forbidden, namespace)
                .await
                .unwrap()
                .is_none()
        );
        assert!(
            user.get_object(&forbidden, namespace, "a")
                .await
                .unwrap()
                .is_none()
        );
        // Not allowed and installed: the refusal stays.
        let refused = user.list_objects(&secrets, namespace).await;
        assert_eq!(refused.unwrap_err().code(), Some(403));
        let refused = user.get_object(&secrets, namespace, "a").await;
        assert_eq!(refused.unwrap_err().code(), Some(403));
        // Allowed and installed: a missing object is a 404, not an absent API.
        let missing = user.get_object(&config_maps, namespace, "nope").await;
        assert_eq!(missing.unwrap_err().code(), Some(404));
        assert!(
            user.list_objects(&config_maps, namespace)
                .await
                .unwrap()
                .is_some()
        );
    }

    /// The person's layer of a chart is the `spec.values` of its `HelmChartConfig`, which Zeabur
    /// writes as `zeabur-settings`; Zeabur's own write of `spec.valuesContent` as `zeabur` leaves
    /// it out. kube-apiserver tracks each key of `spec.values` (the CRD marks it
    /// `x-kubernetes-preserve-unknown-fields`), so neither write removes a key that kubectl set,
    /// and a key the person removes from a map goes without the other keys of the map. A forced
    /// write of the person's layer takes a key that kubectl set.
    #[tokio::test]
    #[ignore = "needs a disposable cluster"]
    async fn zeaburs_write_keeps_the_keys_another_manager_set_in_spec_values() {
        use zeabur_kube::helm_controller::helmchartconfigs::HelmChartConfig;

        let rules = json!([{"apiGroups": ["helm.cattle.io"], "resources": ["helmchartconfigs"],
            "verbs": ["get", "create", "patch"]}]);
        let sandbox = Sandbox::new("zeabur-values", rules).await;
        let target = ObjectTarget {
            api_version: "helm.cattle.io/v1".to_owned(),
            kind: "HelmChartConfig".to_owned(),
            plural: "helmchartconfigs".to_owned(),
            namespace: sandbox.namespace().to_owned(),
            name: "traefik".to_owned(),
        };
        let object = |spec: serde_json::Value| {
            json!({"apiVersion": "helm.cattle.io/v1", "kind": "HelmChartConfig",
                "metadata": {"name": "traefik", "namespace": sandbox.namespace()}, "spec": spec})
        };
        let write = |body| WriteRequest {
            target: target.clone(),
            body,
            dry_run: false,
        };
        let settings_as = |values: serde_json::Value, force: bool| {
            write(WriteBody::ApplyAs {
                field_manager: "zeabur-settings",
                object: object(json!({"values": values})),
                force,
            })
        };
        let settings = |values: serde_json::Value| settings_as(values, false);
        sandbox
            .user()
            .write(&settings(json!({"a": 1, "nested": {"x": 1, "w": 1}})))
            .await
            .expect("the person's layer");
        // kubectl edit: a merge patch by another manager.
        sandbox
            .admin_api::<HelmChartConfig>()
            .patch(
                "traefik",
                &PatchParams {
                    field_manager: Some("kubectl-edit".to_owned()),
                    ..PatchParams::default()
                },
                &Patch::Merge(json!({"spec": {"values": {"b": 2, "nested": {"y": 2}}}})),
            )
            .await
            .expect("kubectl's keys");
        let zeabur = write(WriteBody::Apply(object(json!({"valuesContent": "z: 1\n"}))));
        sandbox.user().write(&zeabur).await.expect("Zeabur's part");
        let values = |config: HelmChartConfig| config.spec.values.unwrap_or_default();
        let read = sandbox.user_api::<HelmChartConfig>();
        let got = read.get("traefik").await.expect("read");
        assert_eq!(got.spec.values_content.as_deref(), Some("z: 1\n"));
        assert_eq!(
            values(got),
            json!({"a": 1, "b": 2, "nested": {"w": 1, "x": 1, "y": 2}})
        );

        // The person's layer without `a` and `nested.w`: only those keys go.
        sandbox
            .user()
            .write(&settings(json!({"nested": {"x": 1}})))
            .await
            .expect("the person's layer again");
        let got = read.get("traefik").await.expect("read again");
        assert_eq!(values(got), json!({"b": 2, "nested": {"x": 1, "y": 2}}));
        // A key kubectl set is kubectl's: another value is a conflict, not an overwrite.
        let error = sandbox
            .user()
            .write(&settings(json!({"b": 3, "nested": {"x": 1}})))
            .await
            .unwrap_err();
        let ClusterError::Status(status) = error else {
            panic!("a status answer: {error:?}");
        };
        assert_eq!(status.code, 409, "{status:?}");
        // Forced, the person's value wins, and the key becomes the person's.
        sandbox
            .user()
            .write(&settings_as(json!({"b": 3, "nested": {"x": 1}}), true))
            .await
            .expect("the forced layer");
        let got = read
            .get("traefik")
            .await
            .expect("read after the forced write");
        assert_eq!(values(got), json!({"b": 3, "nested": {"x": 1, "y": 2}}));
        sandbox
            .user()
            .write(&settings_as(json!({"nested": {"x": 1}}), true))
            .await
            .expect("the layer without b");
        let got = read.get("traefik").await.expect("read after the removal");
        assert_eq!(values(got), json!({"nested": {"x": 1, "y": 2}}));
    }

    #[tokio::test]
    #[ignore = "needs a disposable cluster"]
    async fn a_json_patch_writes_as_zeabur_and_its_tests_refuse_a_stale_plan() {
        let sandbox = Sandbox::new("zeabur-patch", rules()).await;
        // Another manager (here: a Helm release) made the object with two keys.
        Api::<ConfigMap>::namespaced(sandbox.admin().clone(), sandbox.namespace())
            .create(
                &PostParams {
                    field_manager: Some("helm".to_owned()),
                    ..PostParams::default()
                },
                &serde_json::from_value(
                    json!({"metadata": {"name": "app"}, "data": {"a": "1", "b": "2"}}),
                )
                .unwrap(),
            )
            .await
            .expect("helm's ConfigMap");
        let configmaps = sandbox.user_api::<ConfigMap>();
        let read = configmaps.get("app").await.expect("read");
        let version = read.metadata.resource_version.clone().unwrap();
        let patch = WriteRequest {
            target: configmap(&sandbox, "app"),
            body: WriteBody::JsonPatch(
                serde_json::from_value(json!([
                    {"op": "test", "path": "/metadata/resourceVersion", "value": version},
                    {"op": "test", "path": "/data/a", "value": "1"},
                    {"op": "replace", "path": "/data/a", "value": "10"}
                ]))
                .unwrap(),
            ),
            dry_run: false,
        };
        sandbox.user().write(&patch).await.expect("patch");

        // Only the patched key changed, and `managedFields` names Zeabur for it.
        let written = configmaps.get("app").await.expect("read again");
        let data = written.data.clone().unwrap_or_default();
        assert_eq!(data.get("a").map(String::as_str), Some("10"));
        assert_eq!(data.get("b").map(String::as_str), Some("2"));
        let managers: Vec<&str> = written
            .metadata
            .managed_fields
            .iter()
            .flatten()
            .filter_map(|m| m.manager.as_deref())
            .collect();
        assert!(managers.contains(&"zeabur"), "{managers:?}");

        // The same patch again tests a resourceVersion that has moved on. kube-apiserver
        // answers a failed JSON Patch test with 422 Invalid; its message is not an interface
        // (kube-rs may report its own), so only the code and reason are checked. The API reads
        // the object again to tell this from an invalid object.
        let error = sandbox.user().write(&patch).await.unwrap_err();
        let ClusterError::Status(status) = error else {
            panic!("a status answer: {error:?}");
        };
        assert_eq!(status.code, 422, "{status:?}");
        assert_eq!(status.reason, "Invalid", "{status:?}");
    }

    /// kube-apiserver's `Warning` headers come back with the write: Pod Security admission in
    /// `warn` mode admits a Pod that breaks the level and says why, a dry run included.
    #[tokio::test]
    #[ignore = "needs a disposable cluster"]
    async fn a_write_returns_what_kube_apiserver_warns_about() {
        let sandbox = Sandbox::new(
            "zeabur-warnings",
            json!([{"apiGroups": [""], "resources": ["pods"], "verbs": ["create"]}]),
        )
        .await;
        Api::<Namespace>::all(sandbox.admin().clone())
            .patch(
                sandbox.namespace(),
                &PatchParams::default(),
                &Patch::Merge(json!({"metadata": {"labels": {
                    "pod-security.kubernetes.io/warn": "restricted"
                }}})),
            )
            .await
            .expect("warn label");
        let pod = WriteRequest {
            target: ObjectTarget {
                api_version: "v1".to_owned(),
                kind: "Pod".to_owned(),
                plural: "pods".to_owned(),
                namespace: sandbox.namespace().to_owned(),
                name: "web".to_owned(),
            },
            body: WriteBody::Create(json!({
                "apiVersion": "v1",
                "kind": "Pod",
                "metadata": {"name": "web"},
                "spec": {"containers": [{"name": "web", "image": "busybox"}]}
            })),
            dry_run: true,
        };
        let written = sandbox.user().write(&pod).await.expect("dry run");
        assert!(
            written
                .warnings
                .iter()
                .any(|w| w.starts_with(r#"would violate PodSecurity "restricted:latest""#)),
            "{:?}",
            written.warnings
        );
    }

    /// kube-apiserver folds a Secret's `stringData` into `data` and keeps no `stringData`. A plan
    /// reads the Secret after a key change from the answer to a dry run, so that answer is already
    /// folded, and holds no value.
    #[tokio::test]
    #[ignore = "needs a disposable cluster"]
    async fn a_dry_run_answers_string_data_folded_into_data_without_values() {
        use base64::Engine as _;
        use k8s_openapi::api::core::v1::Secret;

        let sandbox = Sandbox::new(
            "zeabur-string-data",
            json!([{"apiGroups": [""], "resources": ["secrets"],
                    "verbs": ["get", "create", "patch"]}]),
        )
        .await;
        let target = ObjectTarget {
            api_version: "v1".to_owned(),
            kind: "Secret".to_owned(),
            plural: "secrets".to_owned(),
            namespace: sandbox.namespace().to_owned(),
            name: "db".to_owned(),
        };
        let encoded = |value: &str| base64::engine::general_purpose::STANDARD.encode(value);
        let created = sandbox
            .user()
            .write(&WriteRequest {
                target: target.clone(),
                body: WriteBody::Create(json!({"apiVersion": "v1", "kind": "Secret",
                    "metadata": {"name": "db"}, "data": {"user": encoded("admin-value")}})),
                dry_run: false,
            })
            .await
            .expect("create the Secret");
        let patch = |dry_run| WriteRequest {
            target: target.clone(),
            body: WriteBody::JsonPatch(
                serde_json::from_value(json!([
                    {"op": "test", "path": "/metadata/resourceVersion",
                     "value": created.resource_version.clone().unwrap()},
                    {"op": "add", "path": "/stringData", "value": {"password": "hunter2-value"}}
                ]))
                .unwrap(),
            ),
            dry_run,
        };

        let answer = sandbox
            .user()
            .write(&patch(true))
            .await
            .expect("dry run")
            .object
            .expect("the Secret as it would be");
        assert_eq!(answer["data"], json!({"password": "", "user": ""}));
        assert_eq!(answer.get("stringData"), None, "{answer}");
        let text = answer.to_string();
        for value in ["hunter2-value", "admin-value"] {
            assert!(
                !text.contains(value) && !text.contains(&encoded(value)),
                "{text}"
            );
        }
        let secrets = sandbox.user_api::<Secret>();
        let stored = secrets.get("db").await.expect("read after the dry run");
        assert_eq!(
            stored
                .data
                .unwrap_or_default()
                .into_keys()
                .collect::<Vec<_>>(),
            ["user"]
        );

        sandbox.user().write(&patch(false)).await.expect("write");
        let stored = secrets.get("db").await.expect("read after the write");
        assert_eq!(stored.string_data, None);
        let data = stored.data.unwrap_or_default();
        assert_eq!(
            data.get("password").map(|v| v.0.as_slice()),
            Some(&b"hunter2-value"[..])
        );
        assert_eq!(
            data.get("user").map(|v| v.0.as_slice()),
            Some(&b"admin-value"[..])
        );
    }

    fn refused<T: std::fmt::Debug>(result: Result<T, ClusterError>) -> bool {
        matches!(result, Err(e) if e.code() == Some(403))
    }

    /// A quota's refusal is a `403` like a refusal for missing rights; one
    /// `SelfSubjectAccessReview` tells them apart: the person's rights allow the first.
    #[tokio::test]
    #[ignore = "needs a disposable cluster"]
    async fn a_quota_refusal_is_told_from_missing_rights_by_an_access_review() {
        let sandbox = Sandbox::new("zeabur-quota", rules()).await;
        // Every namespace holds `kube-root-ca.crt`, so a limit of one ConfigMap is used up.
        let quotas = Api::<ResourceQuota>::namespaced(sandbox.admin().clone(), sandbox.namespace());
        quotas
            .create(
                &PostParams::default(),
                &serde_json::from_value(json!({
                    "metadata": {"name": "objects"},
                    "spec": {"hard": {"count/configmaps": "1"}}
                }))
                .unwrap(),
            )
            .await
            .expect("quota");
        quota_refuses(
            &sandbox.admin_api::<ConfigMap>(),
            json!({"metadata": {"name": "extra"}}),
        )
        .await;
        let create = WriteRequest {
            target: configmap(&sandbox, "extra"),
            body: WriteBody::Create(json!({"apiVersion": "v1", "kind": "ConfigMap",
                "metadata": {"name": "extra"}})),
            dry_run: true,
        };
        let error = sandbox.user().write(&create).await.unwrap_err();
        let ClusterError::Status(status) = error else {
            panic!("a status answer: {error:?}");
        };
        assert_eq!(status.code, 403, "{status:?}");
        assert!(
            status.message.contains("exceeded quota: objects"),
            "{status:?}"
        );

        let request = |verb: &str, group: &str, resource: &str| {
            zeabur_core::problem::Denied::new(
                verb,
                group,
                resource,
                Some(sandbox.namespace()),
                None,
            )
        };
        let user = sandbox.user();
        assert!(
            user.review_access(&request("create", "", "configmaps"))
                .await
                .unwrap()
        );
        assert!(
            !user
                .review_access(&request("delete", "apps", "deployments"))
                .await
                .unwrap()
        );
        // The person's role does not read quotas; the admin's does, with the numbers.
        assert!(refused(
            user.list::<ResourceQuota>(Some(sandbox.namespace())).await
        ));
    }

    /// A project is read-only from its rules review, which also lists the self reviews every
    /// person may create. `cluster-admin` bound by a RoleBinding writes in that namespace only,
    /// so a cluster-wide access review refuses a cluster action.
    #[tokio::test]
    #[ignore = "needs a disposable cluster"]
    async fn read_only_and_cluster_actions_come_from_kube_apiserver_reviews() {
        let sandbox = Sandbox::new(
            "zeabur-rights",
            json!([{"apiGroups": [""], "resources": ["pods"], "verbs": ["get", "list"]}]),
        )
        .await;
        let (user, namespace) = (sandbox.user(), sandbox.namespace());
        let read_only = || async {
            user.access_rules(namespace)
                .await
                .expect("rules review")
                .read_only()
        };
        assert_eq!(read_only().await, Some(true));

        Api::<RoleBinding>::namespaced(sandbox.admin().clone(), namespace)
            .create(
                &PostParams::default(),
                &serde_json::from_value(json!({
                    "metadata": {"name": "cluster-admin"},
                    "roleRef": {"apiGroup": "rbac.authorization.k8s.io", "kind": "ClusterRole",
                                "name": "cluster-admin"},
                    "subjects": [{"kind": "ServiceAccount", "name": PERSON, "namespace": namespace}]
                }))
                .unwrap(),
            )
            .await
            .expect("role binding");
        // RBAC bindings take effect within moments.
        until(
            "the binding to count",
            Duration::from_secs(10),
            async || match read_only().await {
                Some(false) => Ok(()),
                seen => Err(format!("read-only: {seen:?}")),
            },
        )
        .await;

        let cluster_wide = |verb: &str, group: &str, resource: &str| {
            zeabur_core::problem::Denied::new(verb, group, resource, None, None)
        };
        for request in [
            cluster_wide("patch", "", "nodes"),
            cluster_wide("create", "velero.io", "schedules"),
        ] {
            assert!(!user.review_access(&request).await.unwrap(), "{request:?}");
        }
    }

    /// What another account may do is asked with a `SubjectAccessReview`: refused to a person
    /// without the right to create one, and answered with the account's groups counted.
    #[tokio::test]
    #[ignore = "needs a disposable cluster"]
    async fn what_an_account_may_do_is_told_only_to_who_may_review_access() {
        let sandbox = Sandbox::new("zeabur-review", rules()).await;
        let (user, ns) = (sandbox.user(), sandbox.namespace());
        let account = Identity {
            username: format!("system:serviceaccount:{ns}:bot"),
            groups: vec![format!("system:serviceaccounts:{ns}")],
            ..Identity::default()
        };
        let request =
            |resource: &str| zeabur_core::problem::Denied::new("get", "", resource, Some(ns), None);
        assert!(refused(
            user.review_access_of(&account, &request("secrets")).await
        ));

        sandbox.delete_cluster_role(ns);
        create(
            &Api::<ClusterRole>::all(sandbox.admin().clone()),
            json!({"metadata": {"name": ns}, "rules": [{
                "apiGroups": ["authorization.k8s.io"],
                "resources": ["subjectaccessreviews"], "verbs": ["create"]}]}),
        )
        .await;
        create(
            &Api::<ClusterRoleBinding>::all(sandbox.admin().clone()),
            json!({"metadata": {"name": ns},
                "roleRef": {"apiGroup": "rbac.authorization.k8s.io", "kind": "ClusterRole", "name": ns},
                "subjects": [{"kind": "ServiceAccount", "name": PERSON, "namespace": ns}]}),
        )
        .await;
        create(
            &sandbox.admin_api::<Role>(),
            json!({"metadata": {"name": "bots"}, "rules": [{
                "apiGroups": [""], "resources": ["secrets"], "verbs": ["get"]}]}),
        )
        .await;
        create(
            &sandbox.admin_api::<RoleBinding>(),
            json!({"metadata": {"name": "bots"},
                "roleRef": {"apiGroup": "rbac.authorization.k8s.io", "kind": "Role", "name": "bots"},
                "subjects": [{"apiGroup": "rbac.authorization.k8s.io", "kind": "Group",
                    "name": format!("system:serviceaccounts:{ns}")}]}),
        )
        .await;
        // The authorizer sees a new binding a moment later.
        until(
            "the account's right to count",
            Duration::from_secs(30),
            async || match user.review_access_of(&account, &request("secrets")).await {
                Ok(true) => Ok(()),
                seen => Err(format!("{seen:?}")),
            },
        )
        .await;
        assert!(
            !user
                .review_access_of(&account, &request("pods/log"))
                .await
                .unwrap()
        );
    }

    #[tokio::test]
    #[ignore = "needs a disposable cluster"]
    async fn cluster_wide_reads_need_the_cluster_overview_role() {
        let sandbox = Sandbox::new("zeabur-wide", rules()).await;
        let user = sandbox.user();
        // A namespaced role gives none of the cluster-wide reads.
        assert!(refused(user.list::<Node>(None).await));
        assert!(refused(user.cluster_pods(5_000).await));
        assert!(refused(user.cluster_events(5_000).await));
        // k3s ships metrics-server, so node metrics are there and refused, once its APIService
        // is available (it is not for a while after the cluster starts).
        until(
            "metrics-server to be served",
            Duration::from_secs(180),
            async || {
                sandbox
                    .admin()
                    .list_api_group_resources("metrics.k8s.io/v1beta1")
                    .await
            },
        )
        .await;
        let node_metrics = ResourceRef::new("metrics.k8s.io", "v1beta1", "nodes", "NodeMetrics");
        let plans = ResourceRef::new("upgrade.cattle.io", "v1", "plans", "Plan");
        assert!(refused(user.list_objects(&node_metrics, None).await));
        // No system-upgrade-controller in a test cluster. Listing Plans would be refused before
        // kube-apiserver looked the API up; discovery says it is not installed, so it is not
        // reported as a missing permission.
        assert!(
            user.list_objects(&plans, None)
                .await
                .expect("plans")
                .is_none()
        );

        // The ClusterRole the overview's "Copy ClusterRole" gives.
        let name = format!("{}-overview", sandbox.namespace());
        sandbox.delete_cluster_role(&name);
        let pp = PostParams::default();
        Api::<ClusterRole>::all(sandbox.admin().clone())
            .create(
                &pp,
                &serde_json::from_value(json!({
                    "metadata": {"name": name},
                    "rules": [
                        {"apiGroups": [""], "resources": ["nodes", "namespaces", "pods"], "verbs": ["list"]},
                        {"apiGroups": ["events.k8s.io"], "resources": ["events"], "verbs": ["list"]},
                        {"apiGroups": ["metrics.k8s.io"], "resources": ["nodes"], "verbs": ["list"]},
                        {"apiGroups": ["upgrade.cattle.io"], "resources": ["plans"], "verbs": ["list"]}
                    ]
                }))
                .unwrap(),
            )
            .await
            .expect("cluster role");
        Api::<ClusterRoleBinding>::all(sandbox.admin().clone())
            .create(
                &pp,
                &serde_json::from_value(json!({
                    "metadata": {"name": name},
                    "roleRef": {"apiGroup": "rbac.authorization.k8s.io", "kind": "ClusterRole", "name": name},
                    "subjects": [{"kind": "ServiceAccount", "name": PERSON, "namespace": sandbox.namespace()}]
                }))
                .unwrap(),
            )
            .await
            .expect("cluster role binding");

        // kube-apiserver's RBAC authorizer reads bindings from a watch cache, so a new binding
        // takes effect within moments rather than on the very next request.
        let nodes = until(
            "the binding to count",
            Duration::from_secs(10),
            async || user.list::<Node>(None).await,
        )
        .await;
        assert_ne!(nodes.len(), 0);
        let pods = user.cluster_pods(5_000).await.expect("pods");
        assert!(!pods.truncated);
        assert!(pods.pods.iter().any(|p| p.namespace == "kube-system"));
        assert!(
            pods.pods
                .iter()
                .all(|p| p.phase.as_deref() != Some("Succeeded"))
        );
        if pods.pods.len() > 1 {
            let first = user.cluster_pods(1).await.expect("one pod");
            assert_eq!(first.pods.len(), 1);
            assert!(first.truncated);
        }
        user.cluster_events(5_000).await.expect("events");
        // k3s ships metrics-server; it may not have measured anything yet.
        user.list_objects(&node_metrics, None)
            .await
            .expect("node usage")
            .expect("metrics-server is installed");
        // No system-upgrade-controller in a test cluster: no Plans, not an error.
        assert!(
            user.list_objects(&plans, None)
                .await
                .expect("plans")
                .is_none()
        );
    }

    #[tokio::test]
    #[ignore = "needs a disposable cluster"]
    async fn a_terminal_runs_as_the_person_and_needs_create_on_pods_exec() {
        use tokio::io::AsyncReadExt as _;

        let sandbox = Sandbox::new("zeabur-exec", rules()).await;
        let pp = PostParams::default();
        let pods = Api::<Pod>::namespaced(sandbox.admin().clone(), sandbox.namespace());
        pods.create(
            &pp,
            &serde_json::from_value(json!({
                "metadata": {"name": "shell"},
                "spec": {"containers": [{"name": "web", "image": "busybox:1.37",
                                         "command": ["sleep", "3600"]}]}
            }))
            .unwrap(),
        )
        .await
        .expect("pod");
        until("the pod to run", Duration::from_secs(120), async || {
            let phase = pods
                .get("shell")
                .await
                .expect("pod")
                .status
                .and_then(|s| s.phase);
            match phase.as_deref() {
                Some("Running") => Ok(()),
                other => Err(format!("{other:?}")),
            }
        })
        .await;
        let request = ExecRequest {
            container: "web".to_owned(),
            command: vec![
                "sh".to_owned(),
                "-c".to_owned(),
                "echo zeabur; exit 3".to_owned(),
            ],
        };
        // The person's role has `get pods` only: the stream is refused before it opens.
        let refused = sandbox
            .user()
            .exec(sandbox.namespace(), "shell", &request)
            .await;
        assert_eq!(refused.err().and_then(|e| e.code()), Some(403));

        Api::<Role>::namespaced(sandbox.admin().clone(), sandbox.namespace())
            .create(
                &pp,
                &serde_json::from_value(json!({
                    "metadata": {"name": "exec"},
                    "rules": [{"apiGroups": [""], "resources": ["pods/exec"], "verbs": ["get", "create"]}]
                }))
                .unwrap(),
            )
            .await
            .expect("role");
        Api::<RoleBinding>::namespaced(sandbox.admin().clone(), sandbox.namespace())
            .create(
                &pp,
                &serde_json::from_value(json!({
                    "metadata": {"name": "exec"},
                    "roleRef": {"apiGroup": "rbac.authorization.k8s.io", "kind": "Role", "name": "exec"},
                    "subjects": [{"kind": "ServiceAccount", "name": PERSON, "namespace": sandbox.namespace()}]
                }))
                .unwrap(),
            )
            .await
            .expect("role binding");
        // RBAC bindings take effect within moments (see above).
        let mut session = until(
            "the binding to count",
            Duration::from_secs(10),
            async || {
                sandbox
                    .user()
                    .exec(sandbox.namespace(), "shell", &request)
                    .await
            },
        )
        .await;
        (session.resize)(TerminalSize {
            cols: 100,
            rows: 30,
        });
        let mut output = Vec::new();
        tokio::time::timeout(
            Duration::from_secs(30),
            session.output.read_to_end(&mut output),
        )
        .await
        .expect("output in time")
        .expect("output");
        assert!(
            String::from_utf8_lossy(&output).contains("zeabur"),
            "{output:?}"
        );
        assert_eq!(session.exit.await, ExitStatus::Exited(3));
    }

    #[tokio::test]
    #[ignore = "needs a disposable cluster"]
    async fn contract_a_patch_whose_tests_hold_is_stored_as_computed() {
        let sandbox = Sandbox::new("zeabur-contract", rules()).await;
        contract::a_patch_whose_tests_hold_is_stored_as_computed(
            sandbox.user(),
            sandbox.namespace(),
        )
        .await;
    }

    #[tokio::test]
    #[ignore = "needs a disposable cluster"]
    async fn contract_a_test_that_fails_refuses_the_write_and_stores_nothing() {
        let sandbox = Sandbox::new("zeabur-contract", rules()).await;
        contract::a_test_that_fails_refuses_the_write_and_stores_nothing(
            sandbox.user(),
            sandbox.namespace(),
        )
        .await;
    }

    #[tokio::test]
    #[ignore = "needs a disposable cluster"]
    async fn contract_a_taken_name_is_refused_and_a_missing_object_is_not_found() {
        let sandbox = Sandbox::new("zeabur-contract", rules()).await;
        contract::a_taken_name_is_refused_and_a_missing_object_is_not_found(
            sandbox.user(),
            sandbox.namespace(),
        )
        .await;
    }

    #[tokio::test]
    #[ignore = "needs a disposable cluster"]
    async fn contract_a_secret_read_generically_keeps_its_keys_but_not_its_values() {
        let mut with_secrets = rules();
        with_secrets.as_array_mut().unwrap().push(json!({
            "apiGroups": [""], "resources": ["secrets"], "verbs": ["get", "list", "create"]
        }));
        let sandbox = Sandbox::new("zeabur-contract", with_secrets).await;
        contract::a_secret_read_generically_keeps_its_keys_but_not_its_values(
            sandbox.user(),
            sandbox.namespace(),
        )
        .await;
    }

    #[tokio::test]
    #[ignore = "needs a disposable cluster"]
    async fn contract_a_dry_run_validates_strictly_and_stores_nothing() {
        let sandbox = Sandbox::new("zeabur-contract", rules()).await;
        contract::a_dry_run_validates_strictly_and_stores_nothing(
            sandbox.user(),
            sandbox.namespace(),
        )
        .await;
    }

    #[tokio::test]
    #[ignore = "needs a disposable cluster"]
    async fn contract_of_concurrent_patches_of_one_version_exactly_one_is_stored() {
        let sandbox = Sandbox::new("zeabur-contract", rules()).await;
        contract::of_concurrent_patches_of_one_version_exactly_one_is_stored(
            sandbox.user(),
            sandbox.namespace(),
        )
        .await;
    }

    #[tokio::test]
    #[ignore = "needs a disposable cluster"]
    async fn contract_a_watch_follows_an_object_until_it_is_deleted() {
        let sandbox = Sandbox::new("zeabur-contract", rules()).await;
        contract::a_watch_follows_an_object_until_it_is_deleted(
            sandbox.user(),
            sandbox.namespace(),
        )
        .await;
    }

    /// Given a person who may list ConfigMaps but not watch them, a watch gives the ConfigMap
    /// from the list, then `403` and nothing more; without `list`, the first state is `403`.
    #[tokio::test]
    #[ignore = "needs a disposable cluster"]
    async fn a_watch_the_person_may_not_make_ends_with_the_refusal() {
        use futures_util::StreamExt as _;

        for (verbs, listed) in [
            (json!(["get", "list", "create"]), true),
            (json!(["create"]), false),
        ] {
            let rules = json!([{"apiGroups": [""], "resources": ["configmaps"], "verbs": verbs}]);
            let sandbox = Sandbox::new("zeabur-watch-refused", rules).await;
            let settings = ObjectTarget {
                api_version: "v1".to_owned(),
                kind: "ConfigMap".to_owned(),
                plural: "configmaps".to_owned(),
                namespace: sandbox.namespace().to_owned(),
                name: "settings".to_owned(),
            };
            let body = json!({"apiVersion": "v1", "kind": "ConfigMap",
                "metadata": {"name": "settings"}});
            sandbox
                .user()
                .write(&WriteRequest {
                    target: settings.clone(),
                    body: WriteBody::Create(body),
                    dry_run: false,
                })
                .await
                .expect("create the ConfigMap");
            let resource = settings.resource();
            let states: Vec<_> = sandbox
                .user()
                .watch_object(
                    &resource,
                    settings.namespace(),
                    &settings.name,
                    Duration::from_secs(30),
                )
                .collect()
                .await;
            let codes: Vec<_> = states
                .iter()
                .map(|state| {
                    state
                        .as_ref()
                        .map(Option::is_some)
                        .map_err(ClusterError::code)
                })
                .collect();
            let expected = if listed {
                vec![Ok(true), Err(Some(403))]
            } else {
                vec![Err(Some(403))]
            };
            assert_eq!(codes, expected, "{states:?}");
        }
    }

    #[tokio::test]
    #[ignore = "needs a disposable cluster"]
    async fn contract_a_deletion_keeps_to_its_preconditions() {
        let sandbox = Sandbox::new("zeabur-contract", rules()).await;
        contract::a_deletion_keeps_to_its_preconditions(sandbox.user(), sandbox.namespace()).await;
    }

    #[tokio::test]
    #[ignore = "needs a disposable cluster"]
    async fn contract_apply_prunes_only_omitted_fields_owned_exclusively() {
        let sandbox = Sandbox::new("zeabur-contract", rules()).await;
        contract::apply_prunes_only_omitted_fields_owned_exclusively(
            sandbox.user(),
            sandbox.namespace(),
        )
        .await;
    }

    #[tokio::test]
    #[ignore = "needs a disposable cluster"]
    async fn contract_an_apply_conflicts_on_a_field_another_manager_owns_until_it_is_forced() {
        let sandbox = Sandbox::new("zeabur-contract", rules()).await;
        contract::an_apply_conflicts_on_a_field_another_manager_owns_until_it_is_forced(
            sandbox.user(),
            sandbox.namespace(),
        )
        .await;
    }

    #[tokio::test]
    #[ignore = "needs a disposable cluster"]
    async fn contract_a_kind_is_described_with_every_schema_it_refers_to() {
        let sandbox = Sandbox::new("zeabur-contract", rules()).await;
        contract::a_kind_is_described_with_every_schema_it_refers_to(sandbox.user()).await;
    }

    #[tokio::test]
    #[ignore = "needs a disposable cluster"]
    async fn contract_a_creation_as_a_manager_is_an_apply_that_never_changes_an_object() {
        let sandbox = Sandbox::new("zeabur-contract", rules()).await;
        contract::a_creation_as_a_manager_is_an_apply_that_never_changes_an_object(
            sandbox.user(),
            sandbox.namespace(),
        )
        .await;
    }
}
