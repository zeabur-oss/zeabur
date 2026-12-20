//! Installing and removing a catalog component through a plan: cert-manager's chart, then its
//! `ClusterIssuers` once its CRDs are served, each step written as the person with server-side
//! apply, readiness from helm-controller's Job and the health checks, a component that waits for
//! the health checks of the one it needs, and removal in reverse; and the refusals: someone who is
//! not a cluster administrator, a plan of an older catalog release, a release someone else
//! installed, a component another one needs (not its leftover CRDs), a cluster without
//! helm-controller and a catalog Zeabur cannot reach. Manifest releases: the System Upgrade
//! Controller from its files, Falco without the policy report CRDs another tool installed, and a
//! file that does not match its digest. A component that adds values to K3s's packaged Traefik
//! writes its `HelmChartConfig`, unless the person wrote one, and writes it again when its values
//! differ. Zeabur's own objects for a component, written by another Zeabur version, are an update
//! its plan writes. The person's layer of a release is checked against its schema, goes into the
//! `spec.values` of its `HelmChartConfig` as its own field manager, and is kept with a value set
//! with `kubectl`; a cluster whose `HelmChartConfig` has no `spec.values` is told to upgrade. A
//! `HelmChart` whose values someone changed with `kubectl` fails its step, and the plan shows the
//! `HelmChartConfig` that keeps the change. A catalog that names the component Job image installs
//! through the component's Job instead: one write as the person, refused while the Job runs, and
//! a Job that ended is replaced.

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use axum::Router;
    use axum::http::StatusCode;
    use futures_util::future::BoxFuture;
    use serde_json::{Value, json};
    use sha2::{Digest as _, Sha256};
    use zeabur_api::cluster::catalog::{Fetch, Fetched};
    use zeabur_catalog_engine::objects::{COMPONENT, INPUTS, MANAGED_BY, MANAGED_BY_ZEABUR};
    use zeabur_kube::k8s_openapi::api::core::v1::Node;
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{DynamicObject, Identity, ServedResource};

    use crate::common::send;
    use crate::support::TestApi;

    const TOKEN: &str = "eyJhbGciOi.token-of-alice.sig";
    const JOB_IMAGE: &str = "ghcr.io/zeabur-oss/catalog-job@sha256:0000000000000000000000000000000000000000000000000000000000000000";
    const FIXTURES: &[&str] = &[
        "cert-manager",
        "cloudnative-pg",
        "dragonfly-operator",
        "falco",
        "system-upgrade-controller",
        "traefik",
        "velero",
        "victoria-logs",
        "victoria-metrics",
        "victoria-metrics-operator",
    ];

    /// The file of the component `id` in the catalog the tests read.
    /// The version of the fixture's catalog, which a plan and an apply name.
    fn catalog_version() -> String {
        let index = zeabur_catalog::api::fixture_file("catalog.json").unwrap();
        zeabur_catalog::api::index(&index).unwrap().catalog.version
    }

    fn fixture(id: &str) -> Vec<u8> {
        zeabur_catalog::api::fixture_file(&format!("components/{id}.json")).unwrap()
    }

    const SUC: &str =
        "https://github.com/rancher/system-upgrade-controller/releases/download/v0.21.1";
    const HTTP_ROUTE_CRD: &str = "httproutes.gateway.networking.k8s.io";
    /// The annotation that gives each Gateway API CRD its release.
    const GATEWAY_API_VERSION: &str =
        "  annotations:\n    gateway.networking.k8s.io/bundle-version: v1.7.0\n";
    const POLICY_REPORTS: &str = "https://raw.githubusercontent.com/kubernetes-retired/\
        wg-policy-prototypes/ed0ca5a1c7788055074c7500915b76fc4518ed33/policy-report/crd/\
        wgpolicyk8s.io/v1alpha2/wgpolicyk8s.io_";

    fn crd(name: &str) -> String {
        format!(
            "apiVersion: apiextensions.k8s.io/v1\nkind: CustomResourceDefinition\nmetadata:\n  name: {name}\n"
        )
    }

    /// Short stand-ins for the files of the manifest releases; the catalog's digests are
    /// replaced with theirs.
    fn files() -> Vec<(String, String)> {
        vec![
            (format!("{SUC}/crd.yaml"), crd("plans.upgrade.cattle.io")),
            (
                format!("{SUC}/system-upgrade-controller.yaml"),
                "apiVersion: v1\nkind: Namespace\nmetadata:\n  name: system-upgrade\n---\n\
                 apiVersion: apps/v1\nkind: Deployment\nmetadata:\n  \
                 name: system-upgrade-controller\n  namespace: system-upgrade\nspec:\n  \
                 selector: {}\n  template: {}\n"
                    .to_owned(),
            ),
            (
                format!("{POLICY_REPORTS}policyreports.yaml"),
                crd("policyreports.wgpolicyk8s.io"),
            ),
            (
                format!("{POLICY_REPORTS}clusterpolicyreports.yaml"),
                crd("clusterpolicyreports.wgpolicyk8s.io"),
            ),
            (
                "https://github.com/kubernetes-sigs/gateway-api/releases/download/v1.7.0/\
                 standard-install.yaml"
                    .to_owned(),
                crd(HTTP_ROUTE_CRD) + GATEWAY_API_VERSION,
            ),
        ]
    }

    /// The fixture's Zeabur Catalog with the components of `FIXTURES` and no templates, or no
    /// answer at all; `tampered` answers each manifest file with other bytes than the catalog's
    /// digest. With `contributes` adds values to another component.
    #[derive(Default)]
    struct Api {
        down: bool,
        tampered: bool,
        contributes: Option<Contributes>,
        /// A `generated` value of Velero's release besides its own.
        velero_generated: Option<Value>,
        /// The catalog names the component Job image, so an install writes the Job.
        job_image: bool,
    }

    /// A contribution the catalog files do not have.
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Contributes {
        /// cert-manager adds [`BOUNCER`] to Traefik.
        Bouncer,
        /// cloudnative-pg adds a value to cert-manager, which it needs.
        ToNeeded,
    }

    fn bouncer() -> Value {
        json!({"ports": {"web": {"middlewares": ["bouncer"]}}})
    }

    impl Fetch for Api {
        #[expect(
            clippy::literal_string_with_formatting_args,
            reason = "`{version}` is the catalog's URL placeholder, not a format argument"
        )]
        fn get(
            &self,
            url: String,
            _etag: Option<String>,
        ) -> BoxFuture<'_, Result<Fetched, String>> {
            Box::pin(async move {
                if self.down {
                    return Err("dns error: no such host".to_owned());
                }
                if let Some((_, text)) = files().into_iter().find(|(u, _)| *u == url) {
                    let mut bytes = text.into_bytes();
                    if self.tampered {
                        bytes.extend(b"# changed");
                    }
                    return Ok(Fetched::Body { bytes, etag: None });
                }
                let bytes = if url.ends_with("/catalog.json") {
                    let mut index: Value = serde_json::from_slice(
                        &zeabur_catalog::api::fixture_file("catalog.json").unwrap(),
                    )
                    .unwrap();
                    index["components"]
                        .as_array_mut()
                        .unwrap()
                        .retain(|c| FIXTURES.iter().any(|id| c["id"] == *id));
                    index["templates"] = json!([]);
                    if self.job_image {
                        index["catalog"]["jobImage"] = json!(JOB_IMAGE);
                    }
                    serde_json::to_vec(&index).unwrap()
                } else {
                    let id = url.rsplit('/').next().unwrap().trim_end_matches(".json");
                    assert!(FIXTURES.contains(&id), "{id}");
                    let mut file: Value = serde_json::from_slice(&fixture(id)).unwrap();
                    for release in file["declaration"]["releases"].as_array_mut().unwrap() {
                        let version = release["version"].as_str().unwrap_or_default().to_owned();
                        let Some(urls) = release["urls"].as_array() else {
                            continue;
                        };
                        let digests: Vec<String> = urls
                            .iter()
                            .map(|u| {
                                let u = u.as_str().unwrap().replace("{version}", &version);
                                let (_, text) = files().into_iter().find(|(f, _)| *f == u).unwrap();
                                format!("sha256:{}", hex::encode(Sha256::digest(text)))
                            })
                            .collect();
                        release["urlDigests"] = json!(digests);
                    }
                    if self.contributes == Some(Contributes::Bouncer) && id == "cert-manager" {
                        file["declaration"]["contributes"] = json!([{
                            "target": {"component": "traefik", "release": "traefik"},
                            "values": bouncer(),
                        }]);
                    }
                    if self.contributes == Some(Contributes::ToNeeded) && id == "cloudnative-pg" {
                        file["declaration"]["contributes"] = json!([{
                            "target": {"component": "cert-manager", "release": "cert-manager"},
                            "values": {"added": "cnpg"},
                        }]);
                    }
                    if let Some(generated) = &self.velero_generated
                        && id == "velero"
                    {
                        file["declaration"]["releases"][0]["generated"] = json!([generated]);
                    }
                    serde_json::to_vec(&file).unwrap()
                };
                Ok(Fetched::Body { bytes, etag: None })
            })
        }
    }

    fn served(group: &str, resource: &str, kind: &str, namespaced: bool) -> ServedResource {
        ServedResource {
            group: group.to_owned(),
            version: "v1".to_owned(),
            resource: resource.to_owned(),
            kind: kind.to_owned(),
            namespaced,
            verbs: vec!["get".to_owned(), "list".to_owned(), "patch".to_owned()],
            other_versions: Vec::new(),
        }
    }

    /// The `HelmChartConfig` CRD of helm-controller, with `spec.values` from v0.16.27.
    fn config_crd(values: bool) -> Value {
        let mut spec = json!({"valuesContent": {"type": "string"}});
        if values {
            spec["values"] = json!({"x-kubernetes-preserve-unknown-fields": true});
        }
        json!({
            "apiVersion": "apiextensions.k8s.io/v1",
            "kind": "CustomResourceDefinition",
            "metadata": {"name": "helmchartconfigs.helm.cattle.io"},
            "spec": {
                "group": "helm.cattle.io",
                "names": {"kind": "HelmChartConfig", "plural": "helmchartconfigs"},
                "scope": "Namespaced",
                "versions": [{
                    "name": "v1", "served": true, "storage": true,
                    "schema": {"openAPIV3Schema": {"type": "object", "properties": {
                        "spec": {"type": "object", "properties": spec},
                    }}},
                }],
            },
        })
    }

    /// A one-node K3s cluster with its packaged Traefik and helm-controller.
    fn cluster() -> MemoryCluster {
        let node: Node = serde_json::from_value(json!({
            "metadata": {"name": "n1", "labels": {"kubernetes.io/arch": "amd64"}},
        }))
        .unwrap();
        MemoryCluster::new(State {
            identity: Identity {
                username: "alice".to_owned(),
                groups: vec!["system:masters".to_owned()],
                ..Identity::default()
            },
            version: "v1.37.2+k3s1".to_owned(),
            nodes: vec![node],
            served: vec![
                served("helm.cattle.io", "helmcharts", "HelmChart", true),
                served(
                    "helm.cattle.io",
                    "helmchartconfigs",
                    "HelmChartConfig",
                    true,
                ),
                served(
                    "apiextensions.k8s.io",
                    "customresourcedefinitions",
                    "CustomResourceDefinition",
                    false,
                ),
            ],
            dynamic: [
                config_crd(true),
                json!({
                    "apiVersion": "helm.cattle.io/v1", "kind": "HelmChart",
                    "metadata": {"name": "traefik", "namespace": "kube-system"},
                    "spec": {"chart": "traefik"},
                }),
                json!({
                    "apiVersion": "networking.k8s.io/v1", "kind": "IngressClass",
                    "metadata": {"name": "traefik"},
                    "spec": {"controller": "traefik.io/ingress-controller"},
                }),
            ]
            .into_iter()
            .map(|o| serde_json::from_value(o).unwrap())
            .collect(),
            ..State::default()
        })
    }

    /// A CRD the cluster has.
    fn has_crd(cluster: &MemoryCluster, name: &str) {
        if dynamic(cluster, "CustomResourceDefinition", name).is_none() {
            put(
                cluster,
                json!({
                    "apiVersion": "apiextensions.k8s.io/v1", "kind": "CustomResourceDefinition",
                    "metadata": {"name": name},
                }),
            );
        }
    }

    /// A Helm release's record, as Helm stores it.
    fn helm_release(cluster: &MemoryCluster, namespace: &str, name: &str) {
        put(
            cluster,
            json!({
                "apiVersion": "v1", "kind": "Secret",
                "metadata": {
                    "name": format!("sh.helm.release.v1.{name}.v1"), "namespace": namespace,
                    "labels": {"owner": "helm", "name": name},
                },
            }),
        );
    }

    /// A Deployment that Helm installed from `chart`, at `namespace/name`.
    fn workload(cluster: &MemoryCluster, at: &str, chart: &str) {
        let (namespace, name) = at.split_once('/').unwrap();
        let labels = BTreeMap::from([("helm.sh/chart".to_owned(), chart.to_owned())]);
        put(
            cluster,
            json!({
                "apiVersion": "apps/v1", "kind": "Deployment",
                "metadata": {"name": name, "namespace": namespace, "labels": labels},
            }),
        );
    }

    fn app(cluster: &MemoryCluster, down: bool) -> Router {
        TestApi::new(cluster)
            .signed_in(TOKEN)
            .with_catalog(Arc::new(Api {
                down,
                ..Api::default()
            }))
            .router()
    }

    async fn call(app: &Router, verb: &str, action: &str, version: &str) -> (StatusCode, Value) {
        call_for(app, "cert-manager", verb, action, version).await
    }

    async fn call_for(
        app: &Router,
        id: &str,
        verb: &str,
        action: &str,
        version: &str,
    ) -> (StatusCode, Value) {
        send(
            app,
            "POST",
            &format!("/api/v1/cluster/components/{id}/{verb}"),
            Some(&json!({"action": action, "catalogVersion": version})),
        )
        .await
    }

    /// An install of Velero with `values`.
    async fn velero(app: &Router, verb: &str, values: &Value) -> (StatusCode, Value) {
        send(
            app,
            "POST",
            &format!("/api/v1/cluster/components/velero/{verb}"),
            Some(&json!({"action": "install", "catalogVersion": catalog_version(), "values": values})),
        )
        .await
    }

    const CLOUD: &str = "[default]\naws_access_key_id=a\naws_secret_access_key=b\n";

    /// What a person sets for Velero: the store, as the whole list item of the catalog with
    /// `bucket` and `s3Url`, and the credentials.
    /// The location a person or the Backups page adds, since Velero installs with none.
    fn velero_values(bucket: &Value, credentials: &str) -> Value {
        let item = json!({
            "name": "default", "provider": "aws", "default": true, "bucket": bucket,
            "annotations": {"helm.sh/resource-policy": "keep"},
            "caCertRef": {"name": "velero-ca", "key": "ca.crt"},
            "config": {
                "region": "us-east-1", "s3ForcePathStyle": "true", "s3Url": "https://s3.test",
                "customerKeyEncryptionSecret": "velero-backup-key/key",
            },
        });
        json!({"velero": {
            "releases": {"velero": {"configuration": {"backupStorageLocation": [item]}}},
            "secrets": {"velero/velero-credentials/cloud": credentials},
        }})
    }

    fn release_of<'a>(plan: &'a Value, release: &str) -> &'a Value {
        plan["releases"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["release"] == release)
            .unwrap()
    }

    fn dynamic(cluster: &MemoryCluster, kind: &str, name: &str) -> Option<Value> {
        cluster
            .inspect(|s| {
                s.dynamic
                    .iter()
                    .find(|o| {
                        o.types.as_ref().is_some_and(|t| t.kind == kind)
                            && o.metadata.name.as_deref() == Some(name)
                    })
                    .map(|o| serde_json::to_value(o).unwrap())
            })
            .flatten()
    }

    fn put(cluster: &MemoryCluster, object: Value) {
        let object: DynamicObject = serde_json::from_value(object).unwrap();
        cluster.update(|s| {
            s.dynamic
                .retain(|o| o.metadata.name != object.metadata.name || o.types != object.types);
            s.dynamic.push(object);
        });
    }

    #[tokio::test]
    async fn an_install_takes_a_free_service_address_for_a_fixed_cluster_ip() {
        let cluster = cluster();
        for (kind, name, spec) in [
            (
                "ServiceCIDR",
                "kubernetes",
                json!({"cidrs": ["10.43.0.0/16"]}),
            ),
            ("IPAddress", "10.43.0.1", json!({})),
            ("IPAddress", "10.43.0.2", json!({})),
            ("IPAddress", "10.43.118.133", json!({})),
        ] {
            put(
                &cluster,
                json!({
                    "apiVersion": "networking.k8s.io/v1", "kind": kind,
                    "metadata": {"name": name}, "spec": spec,
                }),
            );
        }
        let app = TestApi::new(&cluster)
            .signed_in(TOKEN)
            .with_catalog(Arc::new(Api {
                // A fixed ClusterIP, as Zeabur Builder's zot asks for.
                velero_generated: Some(json!({
                    "path": "service.clusterIP",
                    "generate": {"type": "clusterIP"},
                })),
                ..Api::default()
            }))
            .router();
        let values = velero_values(&json!("backups"), CLOUD);

        let (status, plan) = velero(&app, "plan", &values).await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        let release = release_of(&plan, "velero");
        assert_eq!(
            release["generated"],
            json!(["service.clusterIP"]),
            "{release}"
        );
        assert_eq!(release["layer"]["service"]["clusterIP"], "10.43.0.3");
        assert_eq!(release["write"], true);
    }

    #[tokio::test]
    async fn a_cluster_whose_helm_chart_config_has_no_values_is_told_to_upgrade() {
        let cluster = cluster();
        put(&cluster, config_crd(false));
        let app = app(&cluster, false);
        let (status, refused) =
            velero(&app, "plan", &velero_values(&json!("backups"), CLOUD)).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{refused}");
        assert!(
            refused["detail"]
                .as_str()
                .unwrap()
                .contains("Upgrade K3s or RKE2"),
            "{refused}"
        );
        // A plan that does not write a layer goes on.
        let (status, plan) = call(&app, "plan", "install", "").await;
        assert_eq!(status, StatusCode::OK, "{plan}");
    }

    #[tokio::test]
    async fn an_apply_of_an_older_catalog_release_is_refused() {
        let cluster = cluster();
        let (status, problem) = call(&app(&cluster, false), "apply", "install", "0.5.2").await;
        assert_eq!(status, StatusCode::CONFLICT, "{problem}");
        assert_eq!(cluster.inspect(|s| s.writes.len()), Some(0));
    }

    #[tokio::test]
    async fn only_cluster_administrators_install() {
        let cluster = cluster();
        cluster.update(|s| s.forbid_everything = true);
        let (status, problem) = call(&app(&cluster, false), "plan", "install", "").await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{problem}");
    }

    #[tokio::test]
    async fn a_release_someone_else_installed_is_not_taken_over() {
        let cluster = cluster();
        helm_release(&cluster, "cert-manager", "cert-manager");
        let (status, problem) = call(&app(&cluster, false), "plan", "install", "").await;
        assert_eq!(status, StatusCode::CONFLICT, "{problem}");
        assert!(
            problem["detail"]
                .as_str()
                .unwrap()
                .contains("not by Zeabur")
        );

        let (status, problem) = call(&app(&cluster, false), "plan", "remove", "").await;
        assert_eq!(status, StatusCode::CONFLICT, "{problem}");
        assert!(
            problem["detail"]
                .as_str()
                .unwrap()
                .contains("did not install")
        );
    }

    #[tokio::test]
    async fn a_component_whose_crds_outlived_its_removal_installs_again() {
        let cluster = cluster();
        has_crd(&cluster, "certificates.cert-manager.io");
        let (status, plan) = call(&app(&cluster, false), "plan", "install", "").await;
        assert_eq!(status, StatusCode::OK, "{plan}");
    }

    #[tokio::test]
    async fn crds_a_removal_left_do_not_stand_in_for_a_needed_component() {
        let cluster = cluster();
        has_crd(&cluster, "certificates.cert-manager.io");
        let (status, plan) = send(
            &app(&cluster, false),
            "POST",
            "/api/v1/cluster/components/cloudnative-pg/plan",
            Some(&json!({"action": "install"})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        assert_eq!(
            plan["components"],
            json!(["cert-manager", "cloudnative-pg"])
        );
    }

    /// Given Gateway API's `HTTPRoute` CRD from another installation, older than the one Traefik
    /// brings, when Traefik's install is planned, then it is refused with both versions and a
    /// summary the page translates.
    #[tokio::test]
    async fn an_older_crd_from_another_installation_refuses_the_install() {
        let cluster = cluster();
        cluster.update(|s| {
            s.dynamic
                .retain(|o| o.metadata.name.as_deref() != Some("traefik"));
        });
        put(
            &cluster,
            json!({
                "apiVersion": "apiextensions.k8s.io/v1", "kind": "CustomResourceDefinition",
                "metadata": {"name": HTTP_ROUTE_CRD,
                             "annotations": {"gateway.networking.k8s.io/bundle-version": "v1.0.0"}},
            }),
        );
        let (status, problem) =
            call_for(&app(&cluster, false), "traefik", "plan", "install", "").await;
        assert_eq!(status, StatusCode::CONFLICT, "{problem}");
        assert_eq!(problem["summary"]["key"], "problem.summary.olderCrd");
        assert_eq!(problem["summary"]["params"]["crd"], HTTP_ROUTE_CRD);
        assert_eq!(problem["summary"]["params"]["found"], "v1.0.0");
        assert_eq!(problem["summary"]["params"]["needed"], "v1.7.0");
    }

    #[tokio::test]
    async fn a_component_helm_installed_is_not_installed_again() {
        let cluster = cluster();
        workload(&cluster, "tools/cert-manager", "cert-manager-v1.20.0");
        let (status, problem) = call(&app(&cluster, false), "plan", "install", "").await;
        assert_eq!(status, StatusCode::CONFLICT, "{problem}");
        assert!(
            problem["detail"]
                .as_str()
                .unwrap()
                .contains("did not install")
        );
    }

    #[tokio::test]
    async fn a_chart_zeabur_did_not_write_is_not_taken_over() {
        let cluster = cluster();
        put(
            &cluster,
            json!({
                "apiVersion": "helm.cattle.io/v1",
                "kind": "HelmChart",
                "metadata": {"name": "cert-manager", "namespace": "kube-system"},
                "spec": {"chart": "cert-manager"},
            }),
        );
        let (status, problem) = call(&app(&cluster, false), "plan", "install", "").await;
        assert_eq!(status, StatusCode::CONFLICT, "{problem}");
        assert!(
            problem["detail"]
                .as_str()
                .unwrap()
                .contains("HelmChart cert-manager")
        );
    }

    /// A cert-manager namespace that exists with the `privileged` level. The memory cluster
    /// keeps Namespaces apart from other objects.
    fn privileged_cert_manager(cluster: &MemoryCluster) {
        let namespace = serde_json::from_value(json!({
            "metadata": {"name": "cert-manager",
                         "labels": {"pod-security.kubernetes.io/enforce": "privileged"}},
        }))
        .unwrap();
        cluster.update(|s| s.namespaces.push(namespace));
    }

    fn enforce(cluster: &MemoryCluster) -> String {
        cluster
            .inspect(|s| {
                s.namespaces
                    .iter()
                    .find(|n| n.metadata.name.as_deref() == Some("cert-manager"))
                    .and_then(|n| n.metadata.labels.clone())
                    .and_then(|l| l.get("pod-security.kubernetes.io/enforce").cloned())
            })
            .flatten()
            .unwrap_or_default()
    }

    #[tokio::test]
    async fn a_namespace_whose_pods_break_the_declared_level_keeps_its_level() {
        let cluster = cluster();
        privileged_cert_manager(&cluster);
        let warnings = vec![
            "existing pods in namespace \"cert-manager\" violate the new PodSecurity enforce \
             level \"restricted:latest\""
                .to_owned(),
            "agent-x2k: hostPath volumes".to_owned(),
        ];
        cluster.update(|s| {
            s.write_warnings
                .insert("Namespace/cert-manager".to_owned(), warnings.clone());
        });
        let app = app(&cluster, false);
        let (_, plan) = call(&app, "plan", "install", "").await;
        let namespace = plan["steps"][0]["writes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|w| w["kind"] == "Namespace")
            .unwrap();
        assert_eq!(namespace["warnings"], json!(warnings), "{plan}");
        assert!(
            namespace["yaml"]
                .as_str()
                .unwrap()
                .contains("enforce: privileged"),
            "{namespace}"
        );
        call(&app, "apply", "install", &catalog_version()).await;
        assert_eq!(enforce(&cluster), "privileged");
    }

    #[tokio::test]
    async fn a_namespace_whose_level_kubectl_set_keeps_it_when_its_pods_break_the_declared_one() {
        let cluster = cluster();
        let namespace = serde_json::from_value(json!({
            "metadata": {"name": "cert-manager",
                         "labels": {"pod-security.kubernetes.io/enforce": "privileged"},
                         "managedFields": [{"manager": "kubectl", "operation": "Update",
                             "apiVersion": "v1", "fieldsType": "FieldsV1", "fieldsV1": {
                                 "f:metadata": {"f:labels": {
                                     "f:pod-security.kubernetes.io/enforce": {}}}}}]},
        }))
        .unwrap();
        cluster.update(|s| {
            s.namespaces.push(namespace);
            s.write_warnings.insert(
                "Namespace/cert-manager".to_owned(),
                vec![
                    "existing pods in namespace \"cert-manager\" violate the new PodSecurity \
                     enforce level \"restricted:latest\""
                        .to_owned(),
                ],
            );
        });
        let app = app(&cluster, false);
        let (_, plan) = call(&app, "plan", "install", "").await;
        let namespace = plan["steps"][0]["writes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|w| w["kind"] == "Namespace")
            .unwrap();
        assert!(namespace.get("conflicts").is_none(), "{namespace}");
        assert!(
            namespace["yaml"]
                .as_str()
                .unwrap()
                .contains("enforce: privileged"),
            "{namespace}"
        );
        call(&app, "apply", "install", &catalog_version()).await;
        assert_eq!(enforce(&cluster), "privileged");
    }

    #[tokio::test]
    async fn the_plan_shows_what_a_namespace_change_warns_about() {
        let cluster = cluster();
        put(
            &cluster,
            json!({"apiVersion": "v1", "kind": "Namespace", "metadata": {"name": "cert-manager"}}),
        );
        let warning = "existing pods in namespace \"cert-manager\" violate the new PodSecurity \
                       enforce level \"restricted:latest\"";
        cluster.update(|s| {
            s.write_warnings.insert(
                "Namespace/cert-manager".to_owned(),
                vec![warning.to_owned()],
            );
        });
        let (status, plan) =
            call(&app(&cluster, false), "plan", "install", &catalog_version()).await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        let writes: Vec<&Value> = plan["steps"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|s| s["writes"].as_array().unwrap())
            .collect();
        let namespace = writes
            .iter()
            .find(|w| w["kind"] == "Namespace" && w["name"] == "cert-manager")
            .unwrap();
        assert_eq!(namespace["warnings"], json!([warning]));
        assert!(
            writes
                .iter()
                .filter(|w| w["kind"] != "Namespace")
                .all(|w| w.get("warnings").is_none()),
            "{writes:?}"
        );
    }

    #[tokio::test]
    async fn a_cluster_without_helm_controller_is_told_so() {
        let cluster = cluster();
        cluster.update(|s| s.served.clear());
        let (status, problem) = call(&app(&cluster, false), "plan", "install", "").await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{problem}");
        assert!(
            problem["detail"]
                .as_str()
                .unwrap()
                .contains("helm-controller")
        );
        assert!(
            problem["detail"]
                .as_str()
                .unwrap()
                .contains("zeaburctl components export")
        );
    }

    #[tokio::test]
    async fn an_unreachable_catalog_is_named() {
        let cluster = cluster();
        let app = app(&cluster, true);
        let (status, problem) = call(&app, "plan", "install", "").await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{problem}");
        assert!(
            problem["detail"]
                .as_str()
                .unwrap()
                .contains("oss-catalog.zeabur.com")
        );

        let (status, catalog) = send(&app, "GET", "/api/v1/cluster/catalog", None).await;
        assert_eq!(status, StatusCode::OK);
        assert!(catalog["version"].is_null());
        assert_eq!(catalog["error"], "dns error: no such host");
    }

    /// Asks for `catalog.json` and wakes whoever waits.
    #[derive(Default)]
    struct Asked(tokio::sync::Notify);

    impl Fetch for Asked {
        fn get(
            &self,
            url: String,
            _etag: Option<String>,
        ) -> BoxFuture<'_, Result<Fetched, String>> {
            self.0.notify_one();
            Box::pin(async move { Err(format!("{url}: not served")) })
        }
    }

    #[tokio::test]
    async fn the_in_cluster_server_reads_the_catalog_before_any_request() {
        let cluster = cluster();
        let asked = Arc::new(Asked::default());
        let _app = TestApi::new(&cluster)
            .with_settings(zeabur_api::Settings {
                namespace: Some("zeabur".to_owned()),
                ..zeabur_api::Settings::default()
            })
            .with_terminals(&cluster)
            .with_catalog(Arc::<Asked>::clone(&asked))
            .router();
        tokio::time::timeout(std::time::Duration::from_secs(5), asked.0.notified())
            .await
            .expect("the catalog is read at start");
    }

    /// The cluster of [`cluster`], serving CRDs, Deployments and ClusterRoles.
    fn cluster_with_crds() -> MemoryCluster {
        let cluster = cluster();
        cluster.update(|s| {
            s.served
                .push(served("apps", "deployments", "Deployment", true));
            s.served.push(served(
                "rbac.authorization.k8s.io",
                "clusterroles",
                "ClusterRole",
                false,
            ));
        });
        cluster
    }

    #[tokio::test]
    async fn a_manifest_file_unlike_its_digest_is_refused_with_its_url() {
        let cluster = cluster_with_crds();
        let app = TestApi::new(&cluster)
            .signed_in(TOKEN)
            .with_catalog(Arc::new(Api {
                tampered: true,
                ..Api::default()
            }))
            .router();
        let (status, problem) =
            call_for(&app, "system-upgrade-controller", "plan", "install", "").await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{problem}");
        assert!(
            problem["detail"]
                .as_str()
                .unwrap()
                .contains(&format!("{SUC}/crd.yaml")),
            "{problem}"
        );
        assert_eq!(cluster.inspect(|s| s.writes.len()), Some(0));
    }

    #[tokio::test]
    async fn dragonfly_upgrade_lists_only_stores_following_the_operator() {
        let cluster = cluster();
        cluster.update(|s| {
            let mut resource = served("dragonflydb.io", "dragonflies", "Dragonfly", true);
            resource.version = "v1alpha1".to_owned();
            s.served.push(resource);
        });
        put(
            &cluster,
            json!({
                "apiVersion":"helm.cattle.io/v1","kind":"HelmChart",
                "metadata":{"name":"dragonfly-operator","namespace":"kube-system","labels":{
                    (MANAGED_BY):MANAGED_BY_ZEABUR,(COMPONENT):"dragonfly-operator",
                    "catalog.zeabur.com/release":"dragonfly-operator"
                }},
                "spec":{"chart":"dragonfly-operator","valuesContent":"dragonflyImage: dragonfly:v1.0.0"}
            }),
        );
        for (name, spec) in [
            ("cache", json!({"replicas":1})),
            ("other", json!({"replicas":3,"image":""})),
            ("legacy", json!({"replicas":1,"image":"pinned:v1"})),
        ] {
            put(
                &cluster,
                json!({"apiVersion":"dragonflydb.io/v1alpha1","kind":"Dragonfly",
                "metadata":{"namespace":"shop","name":name},"spec":spec}),
            );
        }
        let app = app(&cluster, false);
        let (status, plan) = call_for(&app, "dragonfly-operator", "plan", "install", "").await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        assert!(
            plan["warnings"].as_array().unwrap().contains(&json!({
                "type":"restarts","component":"dragonfly-operator","databases":[
                    {"namespace":"shop","name":"cache","members":1},
                    {"namespace":"shop","name":"other","members":3}]
            })),
            "{plan}"
        );

        let image = &release_of(&plan, "dragonfly-operator")["catalog"]["dragonflyImage"];
        assert!(image.is_string());
        let mut chart = dynamic(&cluster, "HelmChart", "dragonfly-operator").unwrap();
        chart["spec"]["valuesContent"] = json!(format!("dragonflyImage: {image}"));
        put(&cluster, chart);
        let (status, plan) = call_for(&app, "dragonfly-operator", "plan", "install", "").await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        assert!(
            !plan["warnings"]
                .as_array()
                .unwrap()
                .iter()
                .any(|warning| warning["type"] == "restarts"),
            "{plan}"
        );
    }

    #[tokio::test]
    async fn a_new_image_catalog_lists_the_postgresql_databases_that_restart() {
        let cluster = cluster();
        cluster.update(|s| {
            s.served.extend([
                served(
                    "postgresql.cnpg.io",
                    "clusterimagecatalogs",
                    "ClusterImageCatalog",
                    false,
                ),
                served("postgresql.cnpg.io", "clusters", "Cluster", true),
            ]);
        });
        put(
            &cluster,
            json!({
                "apiVersion": "postgresql.cnpg.io/v1",
                "kind": "ClusterImageCatalog",
                "metadata": {"name": "postgresql-standard-trixie", "labels": {
                    (MANAGED_BY): MANAGED_BY_ZEABUR, (COMPONENT): "cloudnative-pg",
                }},
                "spec": {"images": [{"major": 18, "image": "ghcr.io/cloudnative-pg/postgresql:18.0"}]},
            }),
        );
        let postgres = |name: &str, spec: Value| {
            json!({
                "apiVersion": "postgresql.cnpg.io/v1",
                "kind": "Cluster",
                "metadata": {"name": name, "namespace": "shop"},
                "spec": spec,
            })
        };
        put(
            &cluster,
            postgres(
                "orders",
                json!({"instances": 1, "imageCatalogRef": {
                    "apiGroup": "postgresql.cnpg.io", "kind": "ClusterImageCatalog",
                    "name": "postgresql-standard-trixie", "major": 18,
                }}),
            ),
        );
        put(
            &cluster,
            postgres(
                "legacy",
                json!({"instances": 1, "imageName": "ghcr.io/cloudnative-pg/postgresql:18.0"}),
            ),
        );
        let app = app(&cluster, false);
        let (status, plan) = call_for(&app, "cloudnative-pg", "plan", "install", "").await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        assert!(
            plan["warnings"].as_array().unwrap().contains(&json!({
                "type": "restarts",
                "component": "cloudnative-pg",
                "databases": [{"namespace": "shop", "name": "orders", "members": 1}],
            })),
            "{plan}"
        );
    }

    /// A HelmChart Zeabur wrote for `release` of cloudnative-pg.
    fn cnpg_chart(cluster: &MemoryCluster, name: &str, release: &str) {
        let labels = [
            ("app.kubernetes.io/managed-by", "zeabur"),
            ("catalog.zeabur.com/component", "cloudnative-pg"),
            ("catalog.zeabur.com/release", release),
        ]
        .map(|(k, v)| (k.to_owned(), v.to_owned()));
        put(
            cluster,
            json!({
                "apiVersion": "helm.cattle.io/v1", "kind": "HelmChart",
                "metadata": {"name": name, "namespace": "kube-system", "labels": BTreeMap::from(labels)},
                "spec": {"chart": "cloudnative-pg"},
            }),
        );
    }

    async fn cnpg_installation(app: &Router) -> Value {
        let (status, list) = send(app, "GET", "/api/v1/cluster/capabilities", None).await;
        assert_eq!(status, StatusCode::OK, "{list}");
        list["items"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|c| c["installations"].as_array().unwrap())
            .find(|i| i["component"] == "cloudnative-pg")
            .cloned()
            .unwrap()
    }

    #[tokio::test]
    async fn a_component_with_a_step_not_started_is_not_installed() {
        let cluster = cluster();
        let app = app(&cluster, false);
        has_crd(&cluster, "clusters.postgresql.cnpg.io");
        cnpg_chart(&cluster, "cnpg", "cloudnative-pg");
        let installation = cnpg_installation(&app).await;
        assert_eq!(installation["source"], "zeabur");
        assert_eq!(
            installation["unstarted"],
            json!(["plugin-barman-cloud", "image-catalog"])
        );

        cnpg_chart(&cluster, "plugin-barman-cloud", "plugin-barman-cloud");
        cluster.update(|s| {
            s.served.push(served(
                "postgresql.cnpg.io",
                "clusterimagecatalogs",
                "ClusterImageCatalog",
                false,
            ));
        });
        put(
            &cluster,
            json!({
                "apiVersion": "postgresql.cnpg.io/v1",
                "kind": "ClusterImageCatalog",
                "metadata": {"name": "postgresql-standard-trixie"},
                "spec": {"images": []},
            }),
        );
        let installation = cnpg_installation(&app).await;
        assert_eq!(installation.get("unstarted"), None, "{installation}");
    }

    #[tokio::test]
    async fn a_component_on_a_helm_chart_is_offered_the_move_to_its_job() {
        let cluster = cluster();
        has_crd(&cluster, "clusters.postgresql.cnpg.io");
        cnpg_chart(&cluster, "cnpg", "cloudnative-pg");
        let installation = cnpg_installation(&job_app(&cluster)).await;
        assert_eq!(installation["helmCharts"], json!(["cloudnative-pg"]));

        let without_job = app(&cluster, false);
        let installation = cnpg_installation(&without_job).await;
        assert_eq!(installation.get("helmCharts"), None, "{installation}");
    }

    /// Zeabur's alert rules for VictoriaMetrics as this Zeabur writes them, or with another digest.
    fn rules(digest: Option<&str>) -> Value {
        let objects = zeabur_catalog::zeabur::objects("victoria-metrics").unwrap();
        let mut policy = serde_json::to_value(&objects[0]).unwrap();
        if let Some(digest) = digest {
            policy["metadata"]["annotations"]["catalog.zeabur.com/source-digest"] = json!(digest);
        }
        policy
    }

    /// VictoriaMetrics on the capabilities page, and the state of its step of Zeabur's objects.
    async fn metrics(app: &Router) -> (Value, Value) {
        let (status, list) = send(app, "GET", "/api/v1/cluster/capabilities", None).await;
        assert_eq!(status, StatusCode::OK, "{list}");
        let installation = list["items"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|c| c["installations"].as_array().unwrap())
            .find(|i| i["component"] == "victoria-metrics")
            .cloned()
            .unwrap();
        let (status, plan) = call_for(
            app,
            "victoria-metrics",
            "plan",
            "install",
            &catalog_version(),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        let step = plan["steps"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["release"] == "zeabur")
            .unwrap()["state"]
            .clone();
        (installation, step)
    }

    #[tokio::test]
    async fn an_inline_release_keeps_its_inputs_in_an_annotation() {
        let cluster = cluster();
        let app = app(&cluster, false);
        has_crd(&cluster, "vlsingles.operator.victoriametrics.com");
        cluster.update(|s| {
            s.served.push(served(
                "operator.victoriametrics.com",
                "vlsingles",
                "VLSingle",
                true,
            ));
        });
        // What an earlier install wrote with `storageClass: fast`.
        put(
            &cluster,
            json!({
                "apiVersion": "operator.victoriametrics.com/v1",
                "kind": "VLSingle",
                "metadata": {
                    "name": "victoria-logs",
                    "namespace": "observability",
                    "labels": {(MANAGED_BY): MANAGED_BY_ZEABUR, (COMPONENT): "victoria-logs"},
                    "annotations": {(INPUTS): r#"{"storageClass":"fast"}"#},
                },
                "spec": {"storage": {"storageClassName": "fast"}},
            }),
        );

        let (status, plan) =
            call_for(&app, "victoria-logs", "plan", "install", &catalog_version()).await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        let release = release_of(&plan, "logs");
        assert_eq!(release["inline"], true);
        assert_eq!(
            release["layer"],
            json!({"storageClass": "fast"}),
            "{release}"
        );
        assert_eq!(release["write"], false);
    }

    #[tokio::test]
    async fn zeaburs_objects_from_another_zeabur_version_are_an_update_the_plan_writes() {
        let cluster = cluster();
        let app = app(&cluster, false);
        has_crd(&cluster, "vmsingles.operator.victoriametrics.com");
        cluster.update(|s| {
            s.served.push(ServedResource {
                version: "v1beta1".to_owned(),
                ..served("operator.victoriametrics.com", "vmrules", "VMRule", true)
            });
        });
        let (installation, step) = metrics(&app).await;
        assert_eq!(installation.get("outdated"), None, "{installation}");
        assert_eq!(step, "pending");

        put(&cluster, rules(None));
        let (installation, step) = metrics(&app).await;
        assert_eq!(installation.get("outdated"), None, "{installation}");
        assert_ne!(step, "pending");

        put(&cluster, rules(Some("older")));
        let (installation, step) = metrics(&app).await;
        assert_eq!(installation["outdated"], true, "{installation}");
        assert_eq!(step, "pending");
    }

    fn job_app(cluster: &MemoryCluster) -> Router {
        TestApi::new(cluster)
            .signed_in(TOKEN)
            .with_catalog(Arc::new(Api {
                job_image: true,
                ..Api::default()
            }))
            .router()
    }

    fn component_job(cluster: &MemoryCluster) -> Option<Value> {
        cluster
            .inspect(|s| {
                s.objects
                    .get("zeabur-components")
                    .and_then(|o| o.jobs.first().cloned())
            })
            .flatten()
            .map(|job| serde_json::to_value(job).unwrap())
    }

    #[tokio::test]
    async fn an_install_writes_the_components_job_as_the_person() {
        let cluster = cluster();
        let app = job_app(&cluster);
        let (status, applied) = call(&app, "apply", "install", &catalog_version()).await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        let job = component_job(&cluster).expect("the Job is written");
        assert_eq!(job["metadata"]["name"], "component-cert-manager");
        assert_eq!(
            job["spec"]["template"]["spec"]["serviceAccountName"],
            "zeabur-component-job"
        );
        assert_eq!(
            job["spec"]["template"]["spec"]["containers"][0]["image"],
            JOB_IMAGE
        );
        assert_eq!(applied["plan"]["job"], "running");
        assert!(
            applied["written"]
                .as_array()
                .unwrap()
                .iter()
                .any(|w| w["kind"] == "Job" && w["namespace"] == "zeabur-components")
        );
        let kinds: Vec<String> = cluster
            .inspect(|s| s.writes.iter().map(|w| w.target.kind.clone()).collect())
            .unwrap();
        assert!(!kinds.iter().any(|k| k == "HelmChart"), "{kinds:?}");
    }

    #[tokio::test]
    async fn a_running_job_refuses_the_plan_and_an_ended_one_is_replaced() {
        let cluster = cluster();
        let app = job_app(&cluster);
        call(&app, "apply", "install", &catalog_version()).await;

        let (status, refused) = call(&app, "plan", "install", "").await;
        assert_eq!(status, StatusCode::CONFLICT, "{refused}");
        let (status, _) = call(&app, "apply", "install", &catalog_version()).await;
        assert_eq!(status, StatusCode::CONFLICT);
        let (status, _) = call(&app, "apply", "remove", &catalog_version()).await;
        assert_eq!(
            status,
            StatusCode::CONFLICT,
            "a removal waits for the Job too"
        );

        cluster.update(|s| {
            let job = &mut s.objects.get_mut("zeabur-components").unwrap().jobs[0];
            job.status = Some(
                serde_json::from_value(json!({"conditions": [
                    {"type": "Failed", "status": "True"},
                ]}))
                .unwrap(),
            );
        });
        let (status, plan) = call(&app, "plan", "install", "").await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        assert_eq!(plan["job"], "failed");
        let (status, applied) = call(&app, "apply", "install", &catalog_version()).await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        let job = component_job(&cluster).unwrap();
        assert!(job["status"]["conditions"].is_null(), "{job}");
    }

    #[tokio::test]
    async fn a_removal_writes_the_job_that_removes_the_releases() {
        let cluster = cluster();
        let app = job_app(&cluster);
        let (status, applied) = call(&app, "apply", "remove", &catalog_version()).await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        assert_eq!(applied["plan"]["job"], "running");
        let job = component_job(&cluster).expect("the Job is written");
        let argument = job["spec"]["template"]["spec"]["containers"][0]["args"][0]
            .as_str()
            .unwrap()
            .to_owned();
        let spec: Value = serde_json::from_str(&argument).unwrap();
        let removes = spec["remove"].as_array().unwrap();
        // The chart is no Helm release in this cluster, so only the inline release is removed.
        assert!(removes.iter().any(|r| r["name"] == "issuers"), "{spec}");
    }

    #[tokio::test]
    async fn an_install_waits_while_a_component_it_needs_is_being_removed() {
        let cluster = cluster();
        let app = job_app(&cluster);
        let (status, removing) = call(&app, "apply", "remove", &catalog_version()).await;
        assert_eq!(status, StatusCode::OK, "{removing}");
        let (status, refused) = call_for(
            &app,
            "cloudnative-pg",
            "apply",
            "install",
            &catalog_version(),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{refused}");
        assert!(
            refused["detail"]
                .as_str()
                .unwrap()
                .contains("removes cert-manager"),
            "{refused}"
        );
    }

    #[tokio::test]
    async fn a_removal_takes_over_with_force_conflicts() {
        let cluster = cluster();
        let app = job_app(&cluster);
        let (status, applied) = send(
            &app,
            "POST",
            "/api/v1/cluster/components/cert-manager/apply",
            Some(
                &json!({"action": "remove", "catalogVersion": catalog_version(),
                "forceConflicts": true}),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        let job = component_job(&cluster).unwrap();
        let argument = job["spec"]["template"]["spec"]["containers"][0]["args"][0]
            .as_str()
            .unwrap()
            .to_owned();
        let spec: Value = serde_json::from_str(&argument).unwrap();
        assert_eq!(spec["forceConflicts"], true, "{spec}");
    }

    #[tokio::test]
    async fn a_take_over_runs_the_job_again_with_force_conflicts() {
        let spec_of = |job: &Value| -> Value {
            let argument = job["spec"]["template"]["spec"]["containers"][0]["args"][0]
                .as_str()
                .unwrap()
                .to_owned();
            serde_json::from_str(&argument).unwrap()
        };
        let cluster = cluster();
        let app = job_app(&cluster);
        call(&app, "apply", "install", &catalog_version()).await;
        assert!(spec_of(&component_job(&cluster).unwrap())["forceConflicts"].is_null());
        cluster.update(|s| {
            let job = &mut s.objects.get_mut("zeabur-components").unwrap().jobs[0];
            job.status = Some(
                serde_json::from_value(json!({"conditions": [
                    {"type": "Failed", "status": "True"},
                ]}))
                .unwrap(),
            );
        });
        let (status, applied) = send(
            &app,
            "POST",
            "/api/v1/cluster/components/cert-manager/apply",
            Some(
                &json!({"action": "install", "catalogVersion": catalog_version(),
                "forceConflicts": true}),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        assert_eq!(
            spec_of(&component_job(&cluster).unwrap())["forceConflicts"],
            true
        );
    }
}
