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
//! its plan writes. The person's layer of a release is checked against its inputs, goes into the
//! `spec.values` of its `HelmChartConfig` as its own field manager, and is kept with a value set
//! with `kubectl`; a cluster whose `HelmChartConfig` has no `spec.values` is told to upgrade. A
//! `HelmChart` whose values someone changed with `kubectl` fails its step, and the plan shows the
//! `HelmChartConfig` that keeps the change.

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;
    use std::time::Duration;

    use axum::Router;
    use axum::http::StatusCode;
    use futures_util::future::BoxFuture;
    use serde_json::{Value, json};
    use sha2::{Digest as _, Sha256};
    use zeabur_api::cluster::catalog::{Fetch, Fetched};
    use zeabur_catalog_engine::objects::{COMPONENT, INPUTS, MANAGED_BY, MANAGED_BY_ZEABUR};
    use zeabur_core::problem::Status;
    use zeabur_kube::k8s_openapi::api::core::v1::Node;
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::recording::Recording;
    use zeabur_kube::{DynamicObject, Identity, ServedResource, WriteBody};
    use zeabur_telemetry::Feature;

    use crate::common::send;
    use crate::support::{TestApi, grant_offered_role, recorder, taken};

    const TOKEN: &str = "eyJhbGciOi.token-of-alice.sig";
    const FIXTURES: &[&str] = &[
        "cert-manager",
        "cloudnative-pg",
        "dragonfly-operator",
        "falco",
        "longhorn",
        "seaweedfs-operator",
        "system-upgrade-controller",
        "traefik",
        "velero",
        "zeabur-builder",
        "tailscale-operator",
        "victoria-logs",
        "victoria-metrics",
        "victoria-metrics-operator",
    ];

    /// The version of the fixture's catalog, which a plan and an apply name.
    fn catalog_version() -> String {
        let index = zeabur_catalog::api::fixture_file("catalog.json").unwrap();
        zeabur_catalog::api::index(&index).unwrap().catalog.version
    }

    /// The file of the component `id` in the catalog the tests read.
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
    #[expect(
        clippy::literal_string_with_formatting_args,
        reason = "`{version}` is the catalog's placeholder"
    )]
    fn files() -> Vec<(String, String)> {
        let mut files = vec![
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
        ];
        // Each file of `traefik-crds` is `<group>_<plural>.yaml`.
        let traefik: Value = serde_json::from_slice(&fixture("traefik")).unwrap();
        let release = traefik["declaration"]["releases"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["name"] == "traefik-crds")
            .unwrap();
        let version = release["version"].as_str().unwrap();
        files.extend(release["urls"].as_array().unwrap().iter().map(|url| {
            let url = url.as_str().unwrap().replace("{version}", version);
            let file = url.rsplit('/').next().unwrap();
            let (group, plural) = file.trim_end_matches(".yaml").split_once('_').unwrap();
            let text = crd(&format!("{plural}.{group}")) + "spec:\n  scope: Namespaced\n";
            (url, text)
        }));
        files
    }

    /// The fixture's Zeabur Catalog with the components of `FIXTURES` and no templates, or no
    /// answer at all; `tampered` answers each manifest file with other bytes than the catalog's
    /// digest. With `contributes` adds values to another component.
    #[derive(Default)]
    struct Api {
        down: bool,
        tampered: bool,
        contributes: Option<Contributes>,
    }

    /// A contribution the catalog files do not have.
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Contributes {
        /// cert-manager adds [`BOUNCER`] to Traefik.
        Bouncer,
        /// cloudnative-pg adds a value to cert-manager, which it needs.
        ToNeeded,
    }

    const BOUNCER: &str = "ports:\n  web:\n    middlewares:\n    - bouncer\n";
    const PACKAGED_TRAEFIK: &str = "43.0.101+up43.0.0";
    const OLDER_PACKAGED_TRAEFIK: &str = "42.4.101+up42.4.1";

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

    /// A `HelmChart` in `kube-system` that K3s packages.
    fn packaged_chart(cluster: &MemoryCluster, name: &str, chart: &str) {
        put(
            cluster,
            json!({
                "apiVersion": "helm.cattle.io/v1", "kind": "HelmChart",
                "metadata": {"name": name, "namespace": "kube-system"},
                "spec": {"chart": chart},
            }),
        );
    }

    const GAPS: &str = "/api/v1/cluster/gaps";

    #[tokio::test]
    async fn cluster_gaps_stop_after_the_chart_list_for_packaged_traefik() {
        let recorded = Recording::new(cluster());
        let router = TestApi::new(&recorded).signed_in(TOKEN).router();
        let (status, _) = send(&router, "GET", GAPS, None).await;
        assert_eq!(status, StatusCode::OK);
        let calls = recorded.calls();
        let mut reads = calls.iter().skip_while(|call| !call.contains("helmcharts"));
        assert_eq!(
            reads.next().map(String::as_str),
            Some(
                "list_metadata helmcharts.helm.cattle.io kube-system \
                 app.kubernetes.io/managed-by=zeabur"
            )
        );
        assert_eq!(reads.next(), None, "{calls:?}");
    }

    fn proxy_cluster() -> MemoryCluster {
        let cluster = cluster();
        cluster.update(|s| {
            s.nodes = ["one", "two", "three"]
                .map(|name| {
                    serde_json::from_value(json!({
                        "metadata": {"name": name},
                        "status": {"conditions": [{"type": "Ready", "status": "True"}]}
                    }))
                    .unwrap()
                })
                .into();
        });
        let catalog = zeabur_catalog::api::fixture().unwrap();
        let file = catalog.components.get("traefik").expect("Traefik");
        let release = file.declaration.release("traefik").unwrap().helm().unwrap();
        put(
            &cluster,
            json!({
                "apiVersion":"helm.cattle.io/v1","kind":"HelmChart",
                "metadata":{"name":"traefik","namespace":"kube-system","labels":{
                    MANAGED_BY: MANAGED_BY_ZEABUR, COMPONENT:"traefik"
                }},
                "spec":{"version":release.version,"chart":release.chart,"valuesContent":"deployment: {replicas: 1}"}
            }),
        );
        cluster
    }

    fn proxy_deployment(cluster: &MemoryCluster) {
        deployment(cluster, "traefik", "traefik-traefik", 1);
    }

    fn deployment(cluster: &MemoryCluster, name: &str, instance: &str, replicas: i32) {
        put(
            cluster,
            json!({
                "apiVersion":"apps/v1","kind":"Deployment",
                "metadata":{"namespace":"traefik","name":name,"labels":{
                    "app.kubernetes.io/name":"traefik","app.kubernetes.io/instance":instance
                }},
                "spec":{"replicas":replicas,"selector":{},"template":{"spec":{"containers":[]}}}
            }),
        );
    }

    #[tokio::test]
    async fn cluster_gaps_report_a_refused_server_list_once() {
        let cluster = proxy_cluster();
        proxy_deployment(&cluster);
        cluster.update(|state| {
            state.granted_reads = Some(
                [
                    "list ingressclasses.networking.k8s.io",
                    "list namespaces",
                    "list networkpolicies.networking.k8s.io",
                    "list helmcharts.helm.cattle.io",
                    "get helmcharts.helm.cattle.io",
                    "get helmchartconfigs.helm.cattle.io",
                    "list deployments.apps",
                ]
                .map(str::to_owned)
                .into(),
            );
        });
        let router = TestApi::new(&cluster).signed_in(TOKEN).router();
        let (_, gaps) = send(&router, "GET", GAPS, None).await;
        assert_eq!(gaps.get("items"), Some(&json!([])), "{gaps}");
        let [error] = gaps
            .get("errors")
            .and_then(Value::as_array)
            .expect("read errors")
            .as_slice()
        else {
            panic!("{gaps}")
        };
        assert_eq!(
            error.pointer("/denied/resource"),
            Some(&json!("nodes")),
            "{gaps}"
        );
    }

    #[tokio::test]
    async fn cluster_gaps_need_one_matching_deployment_below_target() {
        let cluster = proxy_cluster();
        let router = TestApi::new(&cluster).signed_in(TOKEN).router();
        deployment(&cluster, "canary", "canary-traefik", 1);
        let (_, other) = send(&router, "GET", GAPS, None).await;
        assert_eq!(other.get("items"), Some(&json!([])));
        deployment(&cluster, "traefik", "traefik-traefik", 2);
        let (_, scaled) = send(&router, "GET", GAPS, None).await;
        assert_eq!(scaled.get("items"), Some(&json!([])));
        proxy_deployment(&cluster);
        let (_, matching) = send(&router, "GET", GAPS, None).await;
        assert_eq!(matching.pointer("/items/0/fix/value"), Some(&json!(2)));
        deployment(&cluster, "second", "traefik-traefik", 1);
        let (_, ambiguous) = send(&router, "GET", GAPS, None).await;
        assert_eq!(ambiguous.get("items"), Some(&json!([])));
    }

    #[tokio::test]
    async fn cluster_gaps_report_an_invalid_replica_count() {
        let cluster = proxy_cluster();
        cluster.update(|state| {
            let chart = state
                .dynamic
                .iter_mut()
                .find(|o| {
                    o.metadata.name.as_deref() == Some("traefik")
                        && o.metadata.namespace.as_deref() == Some("kube-system")
                })
                .unwrap();
            *chart.data.pointer_mut("/spec/valuesContent").unwrap() =
                json!("deployment: {replicas: invalid-number}");
        });
        let router = TestApi::new(&cluster).signed_in(TOKEN).router();
        let (_, gaps) = send(&router, "GET", GAPS, None).await;
        assert_eq!(
            gaps.pointer("/errors/0/reason"),
            Some(&json!("Invalid")),
            "{gaps}"
        );
        assert!(!gaps.to_string().contains("invalid-number"));
    }

    #[tokio::test]
    async fn cluster_gaps_skip_a_traefik_daemon_set() {
        let cluster = proxy_cluster();
        put(
            &cluster,
            json!({
                "apiVersion": "apps/v1", "kind": "DaemonSet",
                "metadata": {"namespace":"traefik","name":"traefik","labels":{"app.kubernetes.io/name":"traefik"}},
                "spec": {"selector":{},"template":{"spec":{"containers":[]}}}
            }),
        );
        deployment(&cluster, "canary", "traefik-traefik", 1);
        put(
            &cluster,
            json!({
                "apiVersion":"helm.cattle.io/v1","kind":"HelmChartConfig",
                "metadata":{"name":"traefik","namespace":"kube-system"},
                "spec":{"values":{"deployment":{"kind":"DaemonSet"}}}
            }),
        );
        let recorded = Recording::new(cluster);
        let router = TestApi::new(&recorded).signed_in(TOKEN).router();
        let (_, gaps) = send(&router, "GET", GAPS, None).await;
        assert_eq!(gaps.get("items"), Some(&json!([])), "{gaps}");
        assert!(!recorded.calls().iter().any(|c| c.starts_with("list nodes")));
    }

    #[tokio::test]
    async fn cluster_gaps_respect_the_persons_replica_count() {
        let cluster = proxy_cluster();
        let router = TestApi::new(&cluster).signed_in(TOKEN).router();
        let (_, installing) = send(&router, "GET", GAPS, None).await;
        assert_eq!(installing.get("items"), Some(&json!([])), "{installing}");
        proxy_deployment(&cluster);
        let (_, gaps) = send(&router, "GET", GAPS, None).await;
        assert_eq!(
            gaps.pointer("/items/0/fix"),
            Some(&json!({
                "type":"reviewSetting","component":"traefik","input":"replicas","value":2
            })),
            "{gaps}"
        );
        assert_eq!(
            gaps.pointer("/items/0/message/params/servers"),
            Some(&json!("3"))
        );
        put(
            &cluster,
            json!({
                "apiVersion":"helm.cattle.io/v1","kind":"HelmChartConfig",
                "metadata":{"name":"traefik","namespace":"kube-system"},
                "spec":{"values":{"deployment":{"replicas":1}}}
            }),
        );
        let (_, chosen) = send(&router, "GET", GAPS, None).await;
        assert_eq!(chosen.get("items"), Some(&json!([])), "{chosen}");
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
        component(app, id, verb, version, json!({"action": action})).await
    }

    /// Asks `verb` of a component. An `apply` goes as the page sends it: it reads the plan, then
    /// names the plan's next step as reviewed.
    async fn component(
        app: &Router,
        id: &str,
        verb: &str,
        version: &str,
        mut request: Value,
    ) -> (StatusCode, Value) {
        let path = |verb| format!("/api/v1/cluster/components/{id}/{verb}");
        if request.get("values").is_some() && request.get("settingsVersions").is_none() {
            let (_, first) = send(
                app,
                "POST",
                &path("plan"),
                Some(&json!({"action":"install"})),
            )
            .await;
            request
                .as_object_mut()
                .unwrap()
                .insert("settingsVersions".to_owned(), versions(&first));
        }
        if verb != "apply" {
            return send(app, "POST", &path(verb), Some(&request)).await;
        }
        let (status, plan) = send(app, "POST", &path("plan"), Some(&request)).await;
        if status != StatusCode::OK {
            return (status, plan);
        }
        let step = reviewed(&plan, plan["next"].as_str().unwrap_or("none"));
        request
            .as_object_mut()
            .unwrap()
            .insert("settingsVersions".to_owned(), versions(&plan));
        apply_step(app, id, version, &request, &step).await
    }

    fn versions(plan: &Value) -> Value {
        let versions: BTreeMap<_, _> = plan
            .get("releases")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|r| {
                let component = r.get("component").and_then(Value::as_str).unwrap();
                let release = r.get("release").and_then(Value::as_str).unwrap();
                (
                    format!("{component}/{release}"),
                    r.get("settingsVersion").unwrap(),
                )
            })
            .collect();
        json!(versions)
    }

    /// The step `id` of `plan`, as someone who read the plan names it.
    fn reviewed(plan: &Value, id: &str) -> Value {
        let steps = plan["steps"].as_array().unwrap();
        let writes = steps
            .iter()
            .find(|s| s["id"] == id)
            .map_or_else(|| json!([]), |s| s["writes"].clone());
        json!({"id": id, "writes": writes})
    }

    fn step_body(version: &str, request: &Value, step: &Value) -> Value {
        let mut body = request.clone();
        body["catalogVersion"] = json!(version);
        body["step"] = step.clone();
        body
    }

    async fn apply_step(
        app: &Router,
        id: &str,
        version: &str,
        request: &Value,
        step: &Value,
    ) -> (StatusCode, Value) {
        let body = step_body(version, request, step);
        let path = format!("/api/v1/cluster/components/{id}/apply");
        send(app, "POST", &path, Some(&body)).await
    }

    /// An install of Velero with `values`.
    async fn velero(app: &Router, verb: &str, values: &Value) -> (StatusCode, Value) {
        let request = json!({"action": "install", "values": values});
        component(app, "velero", verb, &catalog_version(), request).await
    }

    #[expect(
        clippy::disallowed_types,
        reason = "the fixture holds chart-specific Helm values"
    )]
    fn velero_values() -> Value {
        json!({"velero":{"releases":{"velero":{"deployNodeAgent":true}}}})
    }

    #[expect(
        clippy::disallowed_types,
        reason = "the fixture holds chart-specific Helm values"
    )]
    fn stored_values(cluster: &MemoryCluster, release: &str, values: &Value) {
        let component = match release {
            "builder" | "zot" => "zeabur-builder",
            name => name,
        };
        put(
            cluster,
            json!({
                "apiVersion": "helm.cattle.io/v1", "kind":"HelmChartConfig",
                "metadata":{"namespace":"kube-system","name":release,
                    "labels":{(MANAGED_BY):MANAGED_BY_ZEABUR,(COMPONENT):component}},
                "spec":{"failurePolicy":"retry","values":values}
            }),
        );
    }

    fn secret_of<'a>(plan: &'a Value, key: &str) -> &'a Value {
        plan["secrets"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["key"] == key)
            .unwrap()
    }

    fn release_of<'a>(plan: &'a Value, release: &str) -> &'a Value {
        plan["releases"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["release"] == release)
            .unwrap()
    }

    fn states(plan: &Value) -> Vec<String> {
        plan["steps"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| {
                format!(
                    "{} {}",
                    s["release"].as_str().unwrap(),
                    s["state"].as_str().unwrap()
                )
            })
            .collect()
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

    /// What cert-manager does once its ACME account registers: each written `ClusterIssuer` is
    /// `Ready`.
    fn issuers_registered(cluster: &MemoryCluster) {
        let issuers: Vec<Value> = cluster
            .inspect(|s| {
                s.dynamic
                    .iter()
                    .filter(|o| o.types.as_ref().is_some_and(|t| t.kind == "ClusterIssuer"))
                    .map(|o| serde_json::to_value(o).unwrap())
                    .collect()
            })
            .unwrap();
        for mut issuer in issuers {
            issuer["status"] = json!({"conditions": [{"type": "Ready", "status": "True"}]});
            put(cluster, issuer);
        }
    }

    /// What helm-controller and cert-manager do once the chart is written: the Job completes,
    /// the CRDs and the Deployments come.
    fn chart_installed(cluster: &MemoryCluster) {
        deployed(cluster, "cert-manager", "cert-manager");
        let mut chart = dynamic(cluster, "HelmChart", "cert-manager").unwrap();
        chart["status"] = json!({"jobName": "helm-install-cert-manager"});
        put(cluster, chart);
        let job = json!({
            "apiVersion": "batch/v1",
            "kind": "Job",
            "metadata": {"name": "helm-install-cert-manager", "uid": "current", "namespace": "kube-system",
                         "creationTimestamp": "2030-01-01T00:00:00Z"},
            "status": {"conditions": [
                {"type": "SuccessCriteriaMet", "status": "True"},
                {"type": "Complete", "status": "True"},
            ]},
        });
        let deployment = |name: &str| {
            json!({
                "apiVersion": "apps/v1",
                "kind": "Deployment",
                "metadata": {"name": name, "namespace": "cert-manager", "generation": 1},
                "spec": {"replicas": 1, "selector": {}, "template": {}},
                "status": {"observedGeneration": 1, "replicas": 1, "updatedReplicas": 1,
                           "readyReplicas": 1, "availableReplicas": 1,
                           "conditions": [{"type": "Available", "status": "True"}]},
            })
        };
        cluster.update(|s| {
            let kube_system = s.objects.entry("kube-system".to_owned()).or_default();
            kube_system.namespace = "kube-system".to_owned();
            kube_system.jobs.push(serde_json::from_value(job).unwrap());
            let ns = s.objects.entry("cert-manager".to_owned()).or_default();
            ns.namespace = "cert-manager".to_owned();
            for name in [
                "cert-manager",
                "cert-manager-webhook",
                "cert-manager-cainjector",
            ] {
                ns.deployments
                    .push(serde_json::from_value(deployment(name)).unwrap());
            }
            s.served.push(served(
                "cert-manager.io",
                "clusterissuers",
                "ClusterIssuer",
                false,
            ));
            s.served.push(served(
                "cert-manager.io",
                "certificates",
                "Certificate",
                true,
            ));
        });
    }

    #[tokio::test]
    async fn an_install_that_does_not_wait_for_acme_accounts_is_done_without_them() {
        let cluster = cluster();
        let app = TestApi::new(&cluster)
            .signed_in(TOKEN)
            .with_catalog(Arc::new(Api::default()))
            .with_settings(zeabur_api::Settings {
                acme_registration: false,
                ..zeabur_api::Settings::default()
            })
            .router();
        call(&app, "apply", "install", &catalog_version()).await;
        let (_, plan) = call(&app, "plan", "install", "").await;
        assert_eq!(states(&plan), ["cert-manager waiting", "issuers pending"]);

        chart_installed(&cluster);
        call(&app, "apply", "install", &catalog_version()).await;
        let mut issuer = dynamic(&cluster, "ClusterIssuer", "letsencrypt").unwrap();
        issuer["status"] = json!({"conditions": [
            {"type": "Ready", "status": "False", "reason": "ErrRegisterACMEAccount"},
        ]});
        put(&cluster, issuer);

        let (_, plan) = call(&app, "plan", "install", "").await;
        assert_eq!(states(&plan), ["cert-manager ready", "issuers ready"]);
        assert_eq!(plan["done"], true, "{plan}");
    }

    #[tokio::test]
    async fn an_administrator_installs_cert_manager_step_by_step_and_removes_it() {
        let cluster = cluster();
        let app = app(&cluster, false);

        let (status, plan) = call(&app, "plan", "install", "").await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        assert_eq!(plan["catalogVersion"], catalog_version());
        assert_eq!(plan["components"], json!(["cert-manager"]));
        assert_eq!(states(&plan), ["cert-manager pending", "issuers pending"]);
        let chart = &plan["steps"][0]["writes"][1];
        assert_eq!(chart["kind"], "HelmChart");
        assert_eq!(chart["namespace"], "kube-system");
        assert!(
            chart["yaml"]
                .as_str()
                .unwrap()
                .contains("oci://quay.io/jetstack/charts/cert-manager")
        );
        assert_eq!(plan["checks"][0]["state"], "pending");
        assert_eq!(plan["done"], false);
        assert_eq!(
            cluster.inspect(|s| s.writes.len()),
            Some(0),
            "a plan writes nothing"
        );

        // The first step: the namespace and the chart, dry run first; the answer names what
        // each write left.
        let (status, applied) = call(&app, "apply", "install", &catalog_version()).await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        assert_eq!(
            states(&applied["plan"]),
            ["cert-manager waiting", "issuers pending"]
        );
        let writes = cluster.inspect(|s| s.writes.clone()).unwrap();
        assert!(writes.iter().all(|w| matches!(w.body, WriteBody::Apply(_))));
        let written = writes.iter().map(|w| w.target.resource.kind.as_str());
        assert_eq!(written.collect::<Vec<_>>(), ["Namespace", "HelmChart"]);
        assert_eq!(cluster.inspect(|s| s.dry_runs), Some(2));
        let chart = dynamic(&cluster, "HelmChart", "cert-manager").unwrap();
        let answered = &applied["written"][1];
        assert_eq!(answered["kind"], "HelmChart");
        assert_eq!(answered["namespace"], "kube-system");
        assert_eq!(answered["uid"], chart["metadata"]["uid"]);
        assert_eq!(
            answered["resourceVersion"],
            chart["metadata"]["resourceVersion"]
        );
        assert_eq!(applied["written"].as_array().unwrap().len(), writes.len());

        // Nothing new is written while helm-controller works.
        call(&app, "apply", "install", &catalog_version()).await;
        let (_, applied) = call(&app, "apply", "install", &catalog_version()).await;
        assert_eq!(
            states(&applied["plan"]),
            ["cert-manager waiting", "issuers pending"]
        );

        chart_installed(&cluster);
        let (_, applied) = call(&app, "apply", "install", &catalog_version()).await;
        assert_eq!(
            states(&applied["plan"]),
            ["cert-manager ready", "issuers waiting"]
        );
        assert!(dynamic(&cluster, "ClusterIssuer", "letsencrypt").is_some());

        // An issuer is ready once cert-manager says its account registered.
        let mut issuer = dynamic(&cluster, "ClusterIssuer", "letsencrypt").unwrap();
        issuer["status"] = json!({"conditions": [{"type": "Ready", "status": "False"}]});
        put(&cluster, issuer);
        let (_, plan) = call(&app, "plan", "install", "").await;
        assert_eq!(states(&plan), ["cert-manager ready", "issuers waiting"]);
        issuers_registered(&cluster);
        let (_, plan) = call(&app, "plan", "install", "").await;
        assert_eq!(plan["done"], true, "{plan}");
        progress_is(&plan, "done");
        let (_, capabilities) = send(&app, "GET", "/api/v1/cluster/capabilities", None).await;
        assert!(capabilities.get("unfinished").is_none(), "{capabilities}");
        assert!(
            plan["checks"]
                .as_array()
                .unwrap()
                .iter()
                .all(|c| c["state"] == "ready")
        );

        // Removal: the issuers, then the chart; the namespace and leftovers stay.
        let (status, plan) = call(&app, "plan", "remove", "").await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        assert_eq!(states(&plan), ["issuers pending", "cert-manager pending"]);
        assert!(
            plan["leftovers"]
                .to_string()
                .contains("letsencrypt-account-key")
        );
        let (_, applied) = call(&app, "apply", "remove", &catalog_version()).await;
        assert_eq!(
            states(&applied["plan"]),
            ["issuers ready", "cert-manager pending"]
        );
        let (_, applied) = call(&app, "apply", "remove", &catalog_version()).await;
        assert_eq!(applied["plan"]["done"], true, "{applied}");
        assert_eq!(applied["written"][0]["verb"], "delete", "{applied}");
        assert!(dynamic(&cluster, "HelmChart", "cert-manager").is_none());
        remove_release(&cluster, "sh.helm.release.v1.cert-manager.v1");
        // The page reads the plan until the removal is done, also after the last object is gone.
        let (status, plan) = call(&app, "plan", "remove", "").await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        assert_eq!(plan["done"], true, "{plan}");
        let namespaces = cluster.inspect(|s| s.namespaces.len()).unwrap();
        assert_eq!(namespaces, 1, "the namespace stays");
    }

    /// helm-controller's Job for cert-manager failed at 2030-01-01T00:05:00Z. Helm holds the
    /// release `records`, as `(revision, status, modifiedAt)`, and the release's Deployment is
    /// `ready` or not.
    fn chart_failed(cluster: &MemoryCluster, records: &[(u32, &str, i64)], ready: bool) {
        let mut chart = dynamic(cluster, "HelmChart", "cert-manager").unwrap();
        chart["status"] = json!({"jobName": "helm-install-cert-manager"});
        put(cluster, chart);
        for (revision, status, at) in records {
            put(
                cluster,
                json!({
                    "apiVersion": "v1", "kind": "Secret",
                    "metadata": {
                        "name": format!("sh.helm.release.v1.cert-manager.v{revision}"),
                        "namespace": "cert-manager",
                        "labels": {"owner": "helm", "name": "cert-manager", "status": status,
                                   "version": revision.to_string(), "modifiedAt": at.to_string()},
                    },
                }),
            );
        }
        let job = json!({
            "apiVersion": "batch/v1",
            "kind": "Job",
            "metadata": {"name": "helm-install-cert-manager", "uid": "current", "namespace": "kube-system",
                         "creationTimestamp": "2030-01-01T00:00:00Z"},
            "status": {"conditions": [
                {"type": "FailureTarget", "status": "True"},
                {"type": "Failed", "status": "True", "reason": "BackoffLimitExceeded",
                 "lastTransitionTime": "2030-01-01T00:05:00Z"},
            ]},
        });
        let replicas = i32::from(ready);
        let deployment = json!({
            "apiVersion": "apps/v1",
            "kind": "Deployment",
            "metadata": {"name": "cert-manager", "namespace": "cert-manager", "generation": 1,
                         "annotations": {"meta.helm.sh/release-name": "cert-manager",
                                         "meta.helm.sh/release-namespace": "cert-manager"}},
            "spec": {"replicas": 1, "selector": {}, "template": {}},
            "status": {"observedGeneration": 1, "replicas": 1, "updatedReplicas": 1,
                       "readyReplicas": replicas, "availableReplicas": replicas,
                       "conditions": [{"type": "Available", "status": if ready { "True" } else { "False" }}]},
        });
        cluster.update(|s| {
            let kube_system = s.objects.entry("kube-system".to_owned()).or_default();
            kube_system.namespace = "kube-system".to_owned();
            kube_system.jobs.push(serde_json::from_value(job).unwrap());
            let ns = s.objects.entry("cert-manager".to_owned()).or_default();
            ns.namespace = "cert-manager".to_owned();
            ns.deployments
                .push(serde_json::from_value(deployment).unwrap());
        });
    }

    fn progress_is(plan: &Value, case: &str) {
        let cases: BTreeMap<String, Value> =
            serde_json::from_str(include_str!("../../../../fixtures/component-progress.json"))
                .unwrap();
        assert_eq!(plan.get("progress"), cases.get(case), "{case}");
    }

    #[tokio::test]
    async fn evidence_unavailable_does_not_advance_an_install() {
        let cluster = cluster();
        let app = app(&cluster, false);
        let (_, plan) = call_for(&app, "tailscale-operator", "plan", "install", "").await;
        progress_is(&plan, "needsInput");
        let (_, applied) = call(&app, "apply", "install", &catalog_version()).await;
        progress_is(&applied["plan"], "waiting");
        chart_installed(&cluster);
        let before = written_kinds(&cluster);
        cluster.update(|s| {
            s.forbidden_in_namespaces.insert("secrets".to_owned());
        });
        let (_, plan) = call(&app, "plan", "install", "").await;
        progress_is(&plan, "releaseDenied");
        assert!(plan.get("next").is_none());
        cluster.update(|s| {
            s.forbidden_in_namespaces.clear();
            s.forbidden_in_namespaces.insert("jobs.batch".to_owned());
        });
        let (status, problem) = call(&app, "plan", "install", "").await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(
            problem["denied"],
            serde_json::from_str::<Value>(include_str!(
                "../../../../fixtures/component-job-denied.json"
            ))
            .unwrap()
        );
        cluster.update(|s| s.forbidden_in_namespaces.clear());
        let (_, plan) = call(&app, "plan", "install", "").await;
        progress_is(&plan, "interrupted");
        assert_eq!(before, written_kinds(&cluster));
    }

    fn supports_retry(cluster: &MemoryCluster) {
        let mut crd = config_crd(true);
        crd["spec"]["versions"][0]["schema"]["openAPIV3Schema"]["properties"]["spec"]["properties"]
            ["failurePolicy"] = json!({"enum":["abort","reinstall","retry"]});
        put(cluster, crd);
    }

    #[tokio::test]
    async fn changing_the_crd_makes_the_stopped_chart_writable_after_review() {
        for (version, next) in [
            ("v1.36.2+k3s1", "updateKubernetes"),
            ("v1.36.2+rke2r1", "check"),
            ("v1.36.2+kubesolo1", "check"),
            ("v1.36.2", "check"),
        ] {
            let cluster = cluster();
            cluster.update(|s| s.version = version.to_owned());
            let app = app(&cluster, false);
            call(&app, "apply", "install", &catalog_version()).await;
            chart_failed(&cluster, &[(1, "failed", 1)], true);
            let (_, plan) = call(&app, "plan", "install", "").await;
            assert_eq!(plan["progress"]["next"], next);
            progress_is(
                &plan,
                if next == "check" {
                    "otherCluster"
                } else {
                    "abort"
                },
            );
            assert!(plan.get("next").is_none());
            supports_retry(&cluster);
            let (_, review) = call(&app, "plan", "install", "").await;
            assert_eq!(review["next"], "cert-manager/cert-manager", "{review}");
            assert_eq!(review["progress"]["verdict"], "needsReview");
            call(&app, "apply", "install", &catalog_version()).await;
            assert_eq!(
                dynamic(&cluster, "HelmChart", "cert-manager").unwrap()["spec"]["failurePolicy"],
                "retry"
            );
        }
    }

    #[tokio::test]
    async fn a_failed_release_is_not_a_wait_or_a_successful_job() {
        let cluster = cluster();
        supports_retry(&cluster);
        let app = app(&cluster, false);
        call(&app, "apply", "install", &catalog_version()).await;
        chart_failed(&cluster, &[(9, "deployed", 1), (10, "failed", 2)], true);
        let before = written_kinds(&cluster);
        let (_, capabilities) = send(&app, "GET", "/api/v1/cluster/capabilities", None).await;
        assert_eq!(capabilities["unfinished"], json!(["cert-manager"]));
        for (expected, verdict) in [
            ("10", "failed"),
            ("11", "failedAndTryingAgain"),
            ("", "failed"),
        ] {
            cluster.update(|s| {
                let job = s
                    .objects
                    .get_mut("kube-system")
                    .unwrap()
                    .jobs
                    .first_mut()
                    .unwrap();
                job.spec = Some(
                    serde_json::from_value(json!({"template":{"spec":{"containers":[{
                        "name":"helm","env":[{"name":"EXPECTED_RELEASE_REVISION","value":expected}]
                    }]}}}))
                    .unwrap(),
                );
                job.status = Some(
                    serde_json::from_value(if expected.is_empty() {
                        json!({"conditions":[{"type":"Complete","status":"True"}]})
                    } else {
                        json!({"active":1,"startTime":"2030-01-01T00:01:00Z"})
                    })
                    .unwrap(),
                );
            });
            let (_, plan) = call(&app, "plan", "install", "").await;
            assert_eq!(plan["progress"]["verdict"], verdict);
            progress_is(
                &plan,
                match expected {
                    "10" => "sameRevision",
                    "11" => "retry",
                    _ => "completedJob",
                },
            );
            assert_eq!(plan["progress"]["next"], "changeSettings");
            assert_eq!(written_kinds(&cluster), before);
        }
        deployed(&cluster, "cert-manager", "cert-manager");
        cluster.update(|s| {
            s.dynamic.retain(|o| {
                o.metadata.name.as_deref() != Some("sh.helm.release.v1.cert-manager.v10")
            });
            let job = s
                .objects
                .get_mut("kube-system")
                .unwrap()
                .jobs
                .first_mut()
                .unwrap();
            job.status = Some(
                serde_json::from_value(json!({"active":1,"startTime":"2030-01-01T00:01:00Z"}))
                    .unwrap(),
            );
        });
        let (_, plan) = call(&app, "plan", "install", "").await;
        progress_is(&plan, "running");
    }

    #[tokio::test]
    async fn a_failed_install_shows_the_failed_job_release_and_workloads_apart() {
        let cluster = cluster();
        let app = app(&cluster, false);
        call(&app, "apply", "install", &catalog_version()).await;
        chart_failed(&cluster, &[(1, "failed", 1_893_456_290)], false);

        let (_, plan) = call(&app, "plan", "install", "").await;
        assert_eq!(states(&plan), ["cert-manager failed", "issuers pending"]);
        let chart = &plan["steps"][0]["chart"];
        assert_eq!(chart["job"]["name"], "helm-install-cert-manager");
        assert_eq!(chart["job"]["namespace"], "kube-system");
        assert_eq!(chart["job"]["failedAt"], "2030-01-01T00:05:00Z");
        assert_eq!(chart["job"]["failure"], "gone");
        assert_eq!(
            chart["release"],
            json!({"revision": 1, "status": "failed", "changedAt": "2030-01-01T00:04:50Z"})
        );
        assert_eq!(
            (&chart["workloads"], &chart["readyWorkloads"]),
            (&json!(1), &json!(0))
        );
        assert_eq!(chart["deployedOutside"], false);
    }

    #[tokio::test]
    async fn installer_diagnostics_only_use_the_current_jobs_pods_and_never_echo_logs() {
        let cluster = cluster();
        let app = app(&cluster, false);
        call(&app, "apply", "install", &catalog_version()).await;
        chart_failed(&cluster, &[(1, "failed", 1_893_456_290)], false);
        let installer = |uid: &str| {
            put(
                &cluster,
                json!({
                    "apiVersion":"v1","kind":"Pod",
                    "metadata":{"name":uid, "namespace":"kube-system",
                        "labels":{"job-name":"helm-install-cert-manager"},
                        "ownerReferences":[{"apiVersion":"batch/v1","kind":"Job","controller":true,
                          "name":"helm-install-cert-manager","uid":uid}]},
                    "status":{"phase":"Failed"}
                }),
            );
            cluster.update(|s| {
                s.logs.insert(
                    format!("kube-system/{uid}"),
                    r#"conflict with "private-manager": private-value"#.to_owned(),
                );
            });
        };
        let diagnosis = |plan: &Value| {
            assert!(!plan.to_string().contains("private-"));
            let chart = &plan["steps"][0]["chart"];
            assert_eq!(chart["release"]["status"], "failed");
            assert_eq!(chart["workloads"], 1);
            chart["job"]["failure"].as_str().unwrap().to_owned()
        };
        installer("previous");
        let (_, plan) = call(&app, "plan", "install", "").await;
        assert_eq!(diagnosis(&plan), "gone");
        installer("current");
        let (_, plan) = call(&app, "plan", "install", "").await;
        assert_eq!(diagnosis(&plan), "fieldConflict");
        cluster.update(|s| {
            s.logs.insert(
                "kube-system/current".to_owned(),
                "no chart version found for private-version".to_owned(),
            );
        });
        let (_, plan) = call(&app, "plan", "install", "").await;
        assert_eq!(diagnosis(&plan), "chartNotFound");
        assert_eq!(plan["progress"]["cause"], "chartNotFound");
        assert!(plan.get("next").is_none());
        cluster.update(|s| {
            s.forbidden_in_namespaces.insert("pods/log".to_owned());
        });
        let (_, plan) = call(&app, "plan", "install", "").await;
        assert_eq!(diagnosis(&plan), "unreadable");
        assert_eq!(plan["progress"]["unreadable"], json!(["log"]));
        progress_is(&plan, "logDenied");
    }

    #[tokio::test]
    async fn a_release_deployed_after_the_job_failed_shows_as_working_and_the_step_stays_failed() {
        let cluster = cluster();
        let app = app(&cluster, false);
        call(&app, "apply", "install", &catalog_version()).await;
        chart_failed(
            &cluster,
            &[(1, "failed", 1_893_456_290), (2, "deployed", 1_893_456_600)],
            true,
        );

        let (_, plan) = call(&app, "plan", "install", "").await;
        assert_eq!(states(&plan), ["cert-manager failed", "issuers pending"]);
        let chart = &plan["steps"][0]["chart"];
        assert_eq!(chart["job"]["failedAt"], "2030-01-01T00:05:00Z");
        assert_eq!(
            chart["release"],
            json!({"revision": 2, "status": "deployed", "changedAt": "2030-01-01T00:10:00Z"})
        );
        assert_eq!(
            (&chart["workloads"], &chart["readyWorkloads"]),
            (&json!(1), &json!(1))
        );
        assert_eq!(chart["deployedOutside"], true);
        assert!(
            dynamic(&cluster, "HelmChart", "cert-manager").is_some(),
            "nothing is adopted or removed"
        );
    }

    #[tokio::test]
    async fn an_install_without_a_location_keeps_the_values_zeabur_made() {
        let cluster = cluster();
        let app = app(&cluster, false);
        let backup_key = || {
            cluster
                .inspect(|s| s.secret_values.get("velero/velero-backup-key").cloned())
                .flatten()
        };

        let values = json!({});
        let (status, applied) = velero(&app, "apply", &values).await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        assert_eq!(states(&applied["plan"]), ["velero waiting"]);
        let made = backup_key().expect("Zeabur makes the SSE-C key");

        // The next apply reads the key back instead of making another, so the step goes on.
        let (_, applied) = velero(&app, "apply", &values).await;
        assert_eq!(states(&applied["plan"]), ["velero waiting"], "{applied}");
        assert_eq!(backup_key(), Some(made));
        let key = secret_of(&applied["plan"], "velero/velero-backup-key/key");
        assert_eq!(key["state"], "kept");
        assert!(
            key.get("value").is_none(),
            "a Secret's value stays on the server"
        );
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
        let app = app(&cluster, false);
        let (status, plan) = call_for(&app, "zeabur-builder", "plan", "install", "").await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        let release = release_of(&plan, "zot");
        assert_eq!(
            release["generated"],
            json!(["service.clusterIP"]),
            "{release}"
        );
        assert_eq!(release["layer"]["service"]["clusterIP"], "10.43.0.3");
        assert_eq!(release["write"], true);
    }

    /// A form offers the keys that Zeabur generates, and an install takes a person's own.
    #[tokio::test]
    async fn a_generated_key_can_be_given() {
        let cluster = cluster();
        let app = app(&cluster, false);
        let (status, plan) = call_for(&app, "velero", "plan", "install", "").await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        let key = plan["forms"]["velero"]["inputs"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["name"] == "backupKey")
            .unwrap();
        assert!(key["generate"].is_object(), "{key}");
        let secret = plan["secrets"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["input"] == "backupKey")
            .unwrap();
        assert_eq!(secret["state"], "generated");

        let own = "a-key-of-my-own-of-32-characters";
        let values = json!({"action":"install","values":{"velero":{"secrets":{secret["key"].as_str().unwrap():own}}}});
        let (status, plan) = component(&app, "velero", "plan", &catalog_version(), values).await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        let given = plan["secrets"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["input"] == "backupKey")
            .unwrap();
        assert_eq!(given["state"], "given", "{given}");
    }

    #[tokio::test]
    async fn a_builder_update_keeps_the_address_and_stops_before_losing_the_agent() {
        let cluster = cluster();
        let app = app(&cluster, false);
        let agent = json!({"enabled":true,"model":"my-model","auth":{"apiKey":{"name":"ai","key":"token"}}});
        stored_values(&cluster, "builder", &json!({"agent":agent}));
        stored_values(
            &cluster,
            "zot",
            &json!({"service":{"clusterIP":"10.43.0.41"}}),
        );
        let (status, plan) = call_for(&app, "zeabur-builder", "plan", "install", "").await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        let builder = release_of(&plan, "builder");
        assert_eq!(builder["layer"], json!({"agent":agent}));
        assert_eq!(
            release_of(&plan, "zot")["layer"],
            json!({"service":{"clusterIP":"10.43.0.41"}})
        );
        assert!(
            builder["problems"]
                .to_string()
                .contains("catalog-v4#zeabur-builder")
        );
        assert!(plan.get("next").is_none());
        let fields = plan["forms"]["zeabur-builder"]["inputs"]
            .as_array()
            .unwrap();
        assert!(fields.iter().any(|f| f["name"] == "cacheSize"));
        assert!(
            !fields
                .iter()
                .any(|f| f["name"] == "clusterIP" || f["name"] == "agent")
        );

        let edit = json!({"action":"install","values":{"zeabur-builder":{"releases":{"builder":{"buildkitd":{"cacheSize":"20Gi"}}}}}});
        let made = |annotations: Value| {
            put(
                &cluster,
                json!({"apiVersion":"builder.zeabur.com/v1alpha1","kind":"ClusterBuilder",
                    "metadata":{"name":"agent","annotations":annotations},
                    "spec":{"agent":{"model":{"provider":"anthropic","model":"my-model",
                        "auth":{"apiKey":{"name":"ai","key":"token"}}}}}}),
            );
        };
        cluster.update(|s| {
            s.served.push(ServedResource {
                version: "v1alpha1".to_owned(),
                ..served(
                    "builder.zeabur.com",
                    "clusterbuilders",
                    "ClusterBuilder",
                    false,
                )
            });
        });
        made(json!({}));
        let (status, refused) = component(
            &app,
            "zeabur-builder",
            "apply",
            &catalog_version(),
            edit.clone(),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{refused}");
        assert!(
            refused["detail"]
                .as_str()
                .unwrap()
                .contains("catalog-v4#zeabur-builder")
        );
        assert_eq!(cluster.inspect(|s| s.writes.is_empty()), Some(true));
        made(json!({"helm.sh/resource-policy":"keep"}));
        let (_, ready) = component(&app, "zeabur-builder", "plan", "", edit).await;
        assert!(ready["next"].is_string(), "{ready}");
    }

    #[tokio::test]
    async fn velero_refuses_a_submitted_location_even_on_a_fresh_install() {
        let cluster = cluster();
        let app = app(&cluster, false);
        let layer = json!({"configuration":{"backupStorageLocation":[{"name":"remote"}]}});
        let values = json!({"velero":{"releases":{"velero":layer}}});
        let (status, plan) = velero(&app, "plan", &values).await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        let problem = &release_of(&plan, "velero")["problems"][0];
        assert_eq!(problem["at"], "configuration.backupStorageLocation");
        assert_eq!(problem["summary"]["key"], "problem.summary.veleroLocation");
        assert!(plan.get("next").is_none(), "{plan}");
    }

    #[tokio::test]
    async fn velero_waits_for_the_installed_location_to_move() {
        let cluster = cluster();
        let app = app(&cluster, false);
        let location = |list| json!({"configuration":{"backupStorageLocation":list}});
        stored_values(&cluster, "velero", &location(json!([{"name":"remote"}])));
        let empty = location(json!([]));
        let edit = json!({"velero":{"releases":{"velero":empty}}});
        for values in [json!({}), edit] {
            let (status, plan) = velero(&app, "plan", &values).await;
            assert_eq!(status, StatusCode::OK, "{plan}");
            assert!(plan.get("next").is_none(), "{plan}");
            let problem = &release_of(&plan, "velero")["problems"][0];
            assert_eq!(problem["at"], "configuration.backupStorageLocation");
            assert!(
                problem["detail"]
                    .as_str()
                    .unwrap()
                    .contains("catalog-v4#velero")
            );
            let (status, refused) = velero(&app, "apply", &values).await;
            assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{refused}");
            assert_eq!(refused["detail"], problem["detail"]);
        }
        assert_eq!(cluster.inspect(|s| s.writes.is_empty()), Some(true));
        stored_values(&cluster, "velero", &empty);
        let kept = |credential: Value| {
            let mut spec = json!({"provider":"aws","default":true,
                "objectStorage":{"bucket":"backups","caCertRef":{"name":"velero-ca","key":"ca.crt"}}});
            spec["credential"] = credential;
            put(
                &cluster,
                json!({"apiVersion":"velero.io/v1","kind":"BackupStorageLocation",
                    "metadata":{"namespace":"velero","name":"default"},"spec":spec}),
            );
        };
        cluster.update(|s| {
            let location = ("backupstoragelocations", "BackupStorageLocation");
            s.served
                .push(served("velero.io", location.0, location.1, true));
        });
        kept(Value::Null);
        let (_, plan) = velero(&app, "plan", &json!({})).await;
        assert!(plan.get("next").is_none(), "{plan}");
        kept(json!({"name":"zeabur-backup-credentials","key":"cloud"}));
        let (_, plan) = velero(&app, "plan", &json!({})).await;
        assert!(plan["next"].is_string(), "{plan}");
    }

    #[tokio::test]
    async fn seaweedfs_keeps_its_scope_and_pairs_projects_with_rbac() {
        let cluster = cluster();
        let app = app(&cluster, false);
        let id = "seaweedfs-operator";
        let layer = json!({"watchNamespaces":[], "rbac":{"clusterWide":false}});
        stored_values(&cluster, id, &layer);
        let (status, plan) = call_for(&app, id, "plan", "install", "").await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        let release = release_of(&plan, id);
        assert_eq!(release["layer"], layer);
        assert_eq!(
            release["patches"]["watchNamespaces"],
            json!([
                {"path":["watchNamespaces"], "value":"$value"},
                {"path":["rbac", "clusterWide"], "value":false}
            ])
        );
        assert_eq!(
            plan["forms"][id]["inputs"][0]["schema"]["items"]["format"],
            "namespace"
        );
    }

    #[tokio::test]
    async fn a_builder_cache_size_must_fit_the_input() {
        let cluster = cluster();
        let app = app(&cluster, false);
        stored_values(
            &cluster,
            "zot",
            &json!({"service":{"clusterIP":"10.43.0.41"}}),
        );
        let request = json!({"action":"install","values":{"zeabur-builder":{"releases":{"builder":{"buildkitd":{"cacheSize":"bad"}}}}}});
        let (status, problem) =
            component(&app, "zeabur-builder", "apply", &catalog_version(), request).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{problem}");
        assert!(
            problem["detail"]
                .as_str()
                .unwrap()
                .contains("buildkitd.cacheSize"),
            "{problem}"
        );
        assert_eq!(cluster.inspect(|s| s.writes.is_empty()), Some(true));
    }

    #[tokio::test]
    async fn the_persons_layer_goes_into_spec_values_and_a_value_set_with_kubectl_stays() {
        let cluster = cluster();
        let app = app(&cluster, false);
        let values = velero_values();
        let layer = values["velero"]["releases"]["velero"].clone();
        let (status, applied) = velero(&app, "apply", &values).await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        let config = dynamic(&cluster, "HelmChartConfig", "velero").unwrap();
        assert_eq!(config["spec"]["values"], layer);
        assert!(config["spec"].get("valuesContent").is_none(), "{config}");
        // The layer is applied as `zeabur-settings`; no write as `zeabur` names `spec.values`.
        let writes = cluster.inspect(|s| s.writes.clone()).unwrap();
        for write in &writes {
            match &write.body {
                WriteBody::CreateAs {
                    field_manager,
                    object,
                } => {
                    assert_eq!(write.target.resource.kind, "HelmChartConfig");
                    assert_eq!(*field_manager, "zeabur-settings");
                    assert_eq!(object.pointer("/spec/values"), Some(&layer));
                }
                WriteBody::Apply(object) => {
                    assert!(object["spec"].get("values").is_none(), "{object}");
                }
                other @ (WriteBody::Create(_)
                | WriteBody::ApplyAs { .. }
                | WriteBody::JsonPatch(_)
                | WriteBody::MergePatch(_)
                | WriteBody::EphemeralContainers(_)
                | WriteBody::Delete(_)) => panic!("{other:?}"),
            }
        }
        // Someone sets another value with kubectl. A plan that gives no layer keeps it and
        // does not write the layer.
        let mut config = config;
        config["spec"]["values"]["podLabels"] = json!({"team": "ops"});
        put(&cluster, config);
        let kept = json!({});
        let (status, plan) = velero(&app, "plan", &kept).await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        let release = release_of(&plan, "velero");
        assert_eq!(release["layer"]["podLabels"]["team"], "ops", "{release}");
        assert_eq!(release["write"], false);
        let before = cluster.inspect(|s| s.writes.len()).unwrap();
        velero(&app, "apply", &kept).await;
        let writes = cluster.inspect(|s| s.writes.clone()).unwrap();
        assert!(
            writes
                .iter()
                .skip(before)
                .all(|w| w.target.resource.kind != "HelmChartConfig"),
            "{writes:?}"
        );
        let config = dynamic(&cluster, "HelmChartConfig", "velero").unwrap();
        assert_eq!(config["spec"]["values"]["podLabels"]["team"], "ops");
    }

    async fn settings(app: &Router, id: &str, values: &Value) -> Value {
        let (status, plan) = call_for(app, id, "plan", "install", "").await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        json!({"action":"install", "settingsVersions":versions(&plan), "values":values})
    }

    async fn review(app: &Router, id: &str, request: &Value) -> Value {
        let (status, plan) = component(app, id, "plan", "", request.clone()).await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        reviewed(&plan, plan.get("next").and_then(Value::as_str).unwrap())
    }

    fn changed((status, problem): (StatusCode, Value)) {
        assert_eq!(status, StatusCode::CONFLICT, "{problem}");
        assert_eq!(problem.get("kind"), Some(&json!("changed")), "{problem}");
        assert_eq!(
            problem.pointer("/summary/key"),
            Some(&json!("problem.summary.componentSettingsChanged")),
            "{problem}"
        );
    }

    fn longhorn(copies: u32, default: bool) -> Value {
        json!({"longhorn":{"releases":{"longhorn":{
            "defaultSettings":{"defaultReplicaCount":copies}, "persistence":{"defaultClass":default}
        }}}})
    }

    async fn save_copies(app: &Router, copies: u32) {
        let request = settings(app, "longhorn", &longhorn(copies, false)).await;
        let (status, applied) =
            component(app, "longhorn", "apply", &catalog_version(), request).await;
        assert_eq!(status, StatusCode::OK, "{applied}");
    }

    #[tokio::test]
    async fn saving_another_setting_cannot_undo_the_new_copy_count() {
        let cluster = cluster();
        let app = app(&cluster, false);
        save_copies(&app, 1).await;
        let request = settings(&app, "longhorn", &longhorn(1, true)).await;
        let step = review(&app, "longhorn", &request).await;
        save_copies(&app, 3).await;
        let before = written_kinds(&cluster);
        changed(component(&app, "longhorn", "plan", "", request.clone()).await);
        changed(apply_step(&app, "longhorn", &catalog_version(), &request, &step).await);
        assert_eq!(written_kinds(&cluster), before);
        let config = dynamic(&cluster, "HelmChartConfig", "longhorn").unwrap();
        assert_eq!(
            config.pointer("/spec/values/defaultSettings/defaultReplicaCount"),
            Some(&json!(3))
        );
    }

    #[tokio::test]
    async fn a_first_save_needs_an_explicit_absence_and_fails_after_another_save() {
        let cluster = cluster();
        let app = app(&cluster, false);
        let values = longhorn(1, true);
        let path = "/api/v1/cluster/components/longhorn/plan";
        changed(
            send(
                &app,
                "POST",
                path,
                Some(&json!({"action":"install", "values":values})),
            )
            .await,
        );
        let request = settings(&app, "longhorn", &values).await;
        assert_eq!(
            request.pointer("/settingsVersions/longhorn~1longhorn"),
            Some(&Value::Null)
        );
        let step = review(&app, "longhorn", &request).await;
        let missing = json!({"action":"install","values":values});
        changed(apply_step(&app, "longhorn", &catalog_version(), &missing, &step).await);
        assert_eq!(written_kinds(&cluster), Vec::<String>::new());
        save_copies(&app, 3).await;
        let before = written_kinds(&cluster);
        changed(send(&app, "POST", path, Some(&request)).await);
        changed(apply_step(&app, "longhorn", &catalog_version(), &request, &step).await);
        assert_eq!(written_kinds(&cluster), before);
    }

    #[tokio::test]
    async fn a_replacement_with_the_same_values_needs_another_review() {
        let cluster = cluster();
        let app = app(&cluster, false);
        save_copies(&app, 1).await;
        let request = settings(&app, "longhorn", &longhorn(1, true)).await;
        let mut config = dynamic(&cluster, "HelmChartConfig", "longhorn").unwrap();
        *config.pointer_mut("/metadata/uid").unwrap() = json!("replaced");
        put(&cluster, config);
        changed(component(&app, "longhorn", "plan", "", request).await);
    }

    #[tokio::test]
    async fn a_config_created_outside_zeabur_stops_a_first_save() {
        let cluster = cluster();
        let app = app(&cluster, false);
        let request = settings(&app, "longhorn", &longhorn(1, true)).await;
        put(
            &cluster,
            json!({"apiVersion":"helm.cattle.io/v1","kind":"HelmChartConfig",
            "metadata":{"name":"longhorn","namespace":"kube-system","resourceVersion":"8"},
            "spec":{"values":{"defaultSettings":{"defaultReplicaCount":3}}}}),
        );
        changed(component(&app, "longhorn", "plan", "", request).await);
        assert_eq!(written_kinds(&cluster), Vec::<String>::new());
    }

    fn kubectl_config(cluster: &MemoryCluster) -> Value {
        let mut config = dynamic(cluster, "HelmChartConfig", "longhorn").unwrap();
        *config.pointer_mut("/metadata/resourceVersion").unwrap() = json!("9");
        *config
            .pointer_mut("/spec/values/defaultSettings/defaultReplicaCount")
            .unwrap() = json!(3);
        config
    }

    #[tokio::test]
    async fn a_kubectl_edit_is_safe_even_after_the_dry_run() {
        let cluster = cluster();
        let app = app(&cluster, false);
        save_copies(&app, 1).await;
        let request = settings(&app, "longhorn", &longhorn(1, true)).await;
        let step = review(&app, "longhorn", &request).await;
        let other = kubectl_config(&cluster);
        cluster.update(|s| {
            s.before_writes
                .insert("HelmChartConfig/longhorn".to_owned(), other.clone());
        });
        changed(apply_step(&app, "longhorn", &catalog_version(), &request, &step).await);
        assert_eq!(
            dynamic(&cluster, "HelmChartConfig", "longhorn"),
            Some(other)
        );
        changed(component(&app, "longhorn", "plan", "", request).await);
    }

    #[tokio::test]
    async fn a_first_save_cannot_replace_a_config_created_after_the_dry_run() {
        let cluster = cluster();
        let app = app(&cluster, false);
        let request = settings(&app, "longhorn", &longhorn(1, true)).await;
        let step = review(&app, "longhorn", &request).await;
        let other = json!({"apiVersion":"helm.cattle.io/v1","kind":"HelmChartConfig",
            "metadata":{"name":"longhorn","namespace":"kube-system","uid":"new","resourceVersion":"4"},
            "spec":{"values":{"defaultSettings":{"defaultReplicaCount":3}}}});
        cluster.update(|s| {
            s.before_writes
                .insert("HelmChartConfig/longhorn".to_owned(), other.clone());
        });
        changed(apply_step(&app, "longhorn", &catalog_version(), &request, &step).await);
        assert_eq!(
            dynamic(&cluster, "HelmChartConfig", "longhorn"),
            Some(other)
        );
    }

    #[tokio::test]
    async fn a_retry_and_the_next_step_accept_the_settings_just_written() {
        let cluster = cluster();
        let app = app(&cluster, false);
        let values = json!({"cert-manager":{"releases":{"cert-manager":{"replicaCount":2}}}});
        let request = settings(&app, "cert-manager", &values).await;
        let step = review(&app, "cert-manager", &request).await;
        let version = catalog_version();
        let apply = || apply_step(&app, "cert-manager", &version, &request, &step);
        let (status, first) = apply().await;
        assert_eq!(status, StatusCode::OK, "{first}");
        let (status, retry) = apply().await;
        assert_eq!(status, StatusCode::OK, "{retry}");
        assert_eq!(retry.get("written"), Some(&json!([])));
        chart_installed(&cluster);
        let next = review(&app, "cert-manager", &request).await;
        let (status, applied) = apply_step(&app, "cert-manager", &version, &request, &next).await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        assert!(dynamic(&cluster, "ClusterIssuer", "letsencrypt").is_some());
    }

    #[tokio::test]
    async fn a_change_to_the_second_release_stops_the_first_too() {
        let cluster = cluster();
        let app = app(&cluster, false);
        let values = json!({"cloudnative-pg":{"releases":{
            "cloudnative-pg":{"replicaCount":2}, "plugin-barman-cloud":{"replicaCount":2}
        }}});
        let request = settings(&app, "cloudnative-pg", &values).await;
        let step = review(&app, "cloudnative-pg", &request).await;
        put(
            &cluster,
            json!({"apiVersion":"helm.cattle.io/v1","kind":"HelmChartConfig",
            "metadata":{"name":"plugin-barman-cloud","namespace":"kube-system","uid":"other","resourceVersion":"2",
                "labels":{(MANAGED_BY):MANAGED_BY_ZEABUR,(COMPONENT):"cloudnative-pg"}},
            "spec":{"values":{"replicaCount":3}}}),
        );
        changed(apply_step(&app, "cloudnative-pg", &catalog_version(), &request, &step).await);
        assert_eq!(written_kinds(&cluster), Vec::<String>::new());
    }

    /// The cert-manager chart after `manager` changed `spec.version`, which it now owns.
    fn chart_version_set_by(cluster: &MemoryCluster, manager: &str) {
        let mut chart = dynamic(cluster, "HelmChart", "cert-manager").unwrap();
        chart["spec"]["version"] = json!("0.0.1");
        chart["metadata"]["managedFields"] = json!([
            {"manager": "zeabur", "operation": "Apply", "apiVersion": "helm.cattle.io/v1",
             "fieldsType": "FieldsV1", "fieldsV1": {"f:spec": {"f:valuesContent": {}}}},
            {"manager": manager, "operation": "Update", "apiVersion": "helm.cattle.io/v1",
             "fieldsType": "FieldsV1", "fieldsV1": {"f:spec": {"f:version": {}}}},
        ]);
        put(cluster, chart);
    }

    /// The conflicts of the cert-manager `HelmChart`'s write in a plan.
    fn chart_conflicts(plan: &Value) -> (Value, Value) {
        let write = plan["steps"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|s| s["writes"].as_array().unwrap())
            .find(|w| w["kind"] == "HelmChart" && w["name"] == "cert-manager")
            .expect("the chart's write");
        (
            write.get("conflicts").cloned().unwrap_or_else(|| json!([])),
            write["takeOver"].clone(),
        )
    }

    async fn taking_over(app: &Router, verb: &str, version: &str) -> (StatusCode, Value) {
        let request = json!({
            "action": "install",
            "takeOver": [{"kind": "HelmChart", "name": "cert-manager",
                          "namespace": "kube-system", "fields": [".spec.version"]}],
        });
        component(app, "cert-manager", verb, version, request).await
    }

    #[tokio::test]
    async fn a_field_kubectl_owns_fails_the_plan_until_the_person_takes_it_over() {
        let cluster = cluster();
        let app = app(&cluster, false);
        call(&app, "apply", "install", &catalog_version()).await;
        let version =
            dynamic(&cluster, "HelmChart", "cert-manager").unwrap()["spec"]["version"].clone();
        chart_version_set_by(&cluster, "kubectl");

        let (status, plan) = call(&app, "plan", "install", "").await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        assert_eq!(plan["steps"][0]["state"], "failed", "{plan}");
        let (conflicts, take_over) = chart_conflicts(&plan);
        assert_eq!(take_over, false);
        assert_eq!(
            conflicts,
            json!([{
                "field": ".spec.version",
                "manager": "kubectl",
                "now": "\"0.0.1\"\n",
                "zeabur": format!("{}\n", version.as_str().unwrap()),
                "controller": false,
            }]),
        );
        let before = cluster.inspect(|s| s.writes.len()).unwrap();
        let (status, applied) = call(&app, "apply", "install", &catalog_version()).await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        assert_eq!(
            cluster.inspect(|s| s.writes.len()),
            Some(before),
            "nothing written"
        );

        let (_, plan) = taking_over(&app, "plan", "").await;
        assert_eq!(plan["steps"][0]["state"], "pending", "{plan}");
        assert_eq!(chart_conflicts(&plan).1, true);
        let (status, applied) = taking_over(&app, "apply", &catalog_version()).await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        let writes = cluster.inspect(|s| s.writes.clone()).unwrap();
        let chart_write = writes
            .iter()
            .skip(before)
            .find(|w| w.target.resource.kind == "HelmChart")
            .expect("the chart is written");
        assert!(
            matches!(
                chart_write.body,
                WriteBody::ApplyAs {
                    field_manager: "zeabur",
                    force: true,
                    ..
                }
            ),
            "{chart_write:?}"
        );
        let chart = dynamic(&cluster, "HelmChart", "cert-manager").unwrap();
        assert_eq!(chart["spec"]["version"], version);

        // Zeabur owns the field now, so a plan without the take-over has no conflict.
        let (_, plan) = call(&app, "plan", "install", "").await;
        assert_eq!(chart_conflicts(&plan).0, json!([]), "{plan}");
    }

    #[tokio::test]
    async fn a_conflict_fails_its_step_even_when_another_object_of_it_needs_a_write() {
        let cluster = cluster();
        let app = app(&cluster, false);
        call(&app, "apply", "install", &catalog_version()).await;
        chart_version_set_by(&cluster, "kubectl");
        cluster.update(|s| {
            s.namespaces
                .retain(|n| n.metadata.name.as_deref() != Some("cert-manager"));
        });

        let (_, plan) = call(&app, "plan", "install", "").await;
        assert_eq!(plan["steps"][0]["state"], "failed", "{plan}");
        let before = cluster.inspect(|s| s.writes.len()).unwrap();
        call(&app, "apply", "install", &catalog_version()).await;
        assert_eq!(
            cluster.inspect(|s| s.writes.len()),
            Some(before),
            "nothing written"
        );
    }

    #[tokio::test]
    async fn a_field_flux_owns_is_marked_as_written_back_by_a_controller() {
        let cluster = cluster();
        let app = app(&cluster, false);
        call(&app, "apply", "install", &catalog_version()).await;
        chart_version_set_by(&cluster, "kustomize-controller");

        let (_, plan) = call(&app, "plan", "install", "").await;
        let (conflicts, _) = chart_conflicts(&plan);
        assert_eq!(conflicts[0]["manager"], "kustomize-controller", "{plan}");
        assert_eq!(conflicts[0]["controller"], true);
    }

    #[tokio::test]
    async fn a_field_argo_cds_application_controller_owns_is_marked_as_written_back() {
        let cluster = cluster();
        let app = app(&cluster, false);
        call(&app, "apply", "install", &catalog_version()).await;
        chart_version_set_by(&cluster, "argocd-application-controller");

        let (_, plan) = call(&app, "plan", "install", "").await;
        assert_eq!(chart_conflicts(&plan).0[0]["controller"], true, "{plan}");
    }

    #[tokio::test]
    async fn a_field_another_manager_owns_with_zeaburs_value_is_no_conflict() {
        let cluster = cluster();
        let app = app(&cluster, false);
        call(&app, "apply", "install", &catalog_version()).await;
        let mut chart = dynamic(&cluster, "HelmChart", "cert-manager").unwrap();
        chart["spec"]["version"] = json!("0.0.1");
        chart["metadata"]["managedFields"] = json!([
            {"manager": "zeabur", "operation": "Apply", "apiVersion": "helm.cattle.io/v1",
             "fieldsType": "FieldsV1", "fieldsV1": {"f:spec": {"f:valuesContent": {}}}},
            {"manager": "kubectl-edit", "operation": "Update", "apiVersion": "helm.cattle.io/v1",
             "fieldsType": "FieldsV1", "fieldsV1": {"f:spec": {"f:valuesContent": {}}}},
        ]);
        put(&cluster, chart);

        let (status, plan) = call(&app, "plan", "install", "").await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        assert_eq!(plan["steps"][0]["state"], "pending", "{plan}");
        assert_eq!(chart_conflicts(&plan).0, json!([]));
    }

    #[tokio::test]
    async fn a_removal_deletes_the_settings_config_and_one_without_a_layer_has_none() {
        let cluster = cluster();
        let app = app(&cluster, false);
        let (status, applied) = velero(&app, "apply", &velero_values()).await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        assert!(dynamic(&cluster, "HelmChartConfig", "velero").is_some());
        let configs = |plan: &Value| -> Vec<(String, String)> {
            plan["steps"]
                .as_array()
                .unwrap()
                .iter()
                .flat_map(|s| s["writes"].as_array().unwrap())
                .filter(|w| w["kind"] == "HelmChartConfig")
                .map(|w| {
                    (
                        w["op"].as_str().unwrap().to_owned(),
                        w["name"].as_str().unwrap().to_owned(),
                    )
                })
                .collect()
        };
        let (status, plan) = call_for(&app, "velero", "plan", "remove", "").await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        assert_eq!(
            configs(&plan),
            [("delete".to_owned(), "velero".to_owned())],
            "{plan}"
        );

        // cert-manager was installed with no layer: its removal deletes no config.
        call(&app, "apply", "install", &catalog_version()).await;
        let (status, plan) = call(&app, "plan", "remove", "").await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        assert_eq!(configs(&plan), Vec::<(String, String)>::new(), "{plan}");
    }

    #[tokio::test]
    async fn a_cluster_whose_helm_chart_config_has_no_values_is_told_to_upgrade() {
        let cluster = cluster();
        put(&cluster, config_crd(false));
        let app = app(&cluster, false);
        let (status, refused) = velero(&app, "plan", &velero_values()).await;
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
    async fn changed_values_are_written_after_a_failed_release() {
        let cluster = cluster();
        let app = app(&cluster, false);
        let version = catalog_version();
        let values = |key: &str| {
            json!({"action":"install", "values":{"tailscale-operator":{"secrets":{
                  "tailscale/operator-oauth/client_id":"app",
                  "tailscale/operator-oauth/client_secret":key
            }}}})
        };
        let install =
            |key: &str| component(&app, "tailscale-operator", "apply", &version, values(key));
        let (status, applied) = install("old").await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        let mut chart = dynamic(&cluster, "HelmChart", "tailscale-operator").unwrap();
        chart["status"] = json!({"conditions": [
            {"type": "Failed", "status": "True", "message": "the release failed"},
        ]});
        put(&cluster, chart);
        let (_, planned) =
            component(&app, "tailscale-operator", "plan", &version, values("old")).await;
        assert_eq!(states(&planned), ["tailscale-operator failed"], "{planned}");
        let (status, applied) = install("new").await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        let written = cluster
            .inspect(|s| s.secret_values.get("tailscale/operator-oauth").cloned())
            .flatten()
            .unwrap();
        assert_eq!(written["client_secret"], b"new");
    }

    #[tokio::test]
    async fn a_removal_deletes_the_objects_it_found_by_uid() {
        let cluster = cluster();
        let app = app(&cluster, false);
        call(&app, "apply", "install", &catalog_version()).await;
        chart_installed(&cluster);
        call(&app, "apply", "install", &catalog_version()).await;
        call(&app, "apply", "remove", &catalog_version()).await;
        let (_, applied) = call(&app, "apply", "remove", &catalog_version()).await;
        assert_eq!(applied["plan"]["done"], true, "{applied}");
        let deletions: Vec<_> = cluster
            .inspect(|s| s.writes.clone())
            .unwrap()
            .into_iter()
            .filter_map(|w| {
                if let WriteBody::Delete(preconditions) = w.body {
                    Some(preconditions)
                } else {
                    None
                }
            })
            .collect();
        assert!(dynamic(&cluster, "HelmChart", "cert-manager").is_none());
        assert!(
            deletions
                .iter()
                .all(|p| p.uid.is_some() && p.resource_version.is_none()),
            "every deletion names the uid it found and no resourceVersion: {deletions:?}"
        );
    }

    #[tokio::test]
    async fn a_removal_deletes_an_object_a_controller_wrote_the_status_of_after_the_plan() {
        let cluster = cluster();
        let app = app(&cluster, false);
        call(&app, "apply", "install", &catalog_version()).await;
        chart_installed(&cluster);
        call(&app, "apply", "install", &catalog_version()).await;
        // The first step of the removal deletes the issuers.
        let issuer = cluster
            .inspect(|s| {
                s.dynamic
                    .iter()
                    .find(|o| o.types.as_ref().is_some_and(|t| t.kind == "ClusterIssuer"))
                    .and_then(|o| o.metadata.name.clone())
            })
            .flatten()
            .expect("the install wrote a ClusterIssuer");
        cluster.update(|s| {
            s.status_writers.insert(format!("ClusterIssuer/{issuer}"));
        });

        let (status, applied) = call(&app, "apply", "remove", &catalog_version()).await;

        assert_eq!(status, StatusCode::OK, "{applied}");
        assert!(dynamic(&cluster, "ClusterIssuer", &issuer).is_none());
    }

    /// The HelmChart's deletes, after the writes `before` had already counted.
    fn chart_deletes(cluster: &MemoryCluster, before: usize) -> usize {
        cluster
            .inspect(|s| {
                s.writes[before..]
                    .iter()
                    .filter(|w| {
                        matches!(w.body, WriteBody::Delete(_))
                            && w.target.resource.kind == "HelmChart"
                            && w.target.name == "cert-manager"
                    })
                    .count()
            })
            .unwrap()
    }

    #[tokio::test]
    async fn a_removal_does_not_delete_again_what_is_already_being_deleted() {
        let cluster = cluster();
        let app = app(&cluster, false);
        call(&app, "apply", "install", &catalog_version()).await;
        chart_installed(&cluster);
        call(&app, "apply", "install", &catalog_version()).await;
        // The first step of the removal deletes the issuers; the next one the HelmChart.
        call(&app, "apply", "remove", &catalog_version()).await;
        let mut chart = dynamic(&cluster, "HelmChart", "cert-manager").unwrap();
        chart["metadata"]["deletionTimestamp"] = json!("2030-01-01T00:00:00Z");
        put(&cluster, chart);
        let before = cluster.inspect(|s| s.writes.len()).unwrap();

        let (status, applied) = call(&app, "apply", "remove", &catalog_version()).await;

        assert_eq!(status, StatusCode::OK, "{applied}");
        assert_eq!(chart_deletes(&cluster, before), 0, "{applied}");
    }

    #[tokio::test]
    async fn a_failed_chart_reports_the_namespace_already_written() {
        for dry_run in [true, false] {
            let cluster = cluster();
            let app = app(&cluster, false);
            cluster.update(|s| {
                let failures = if dry_run {
                    &mut s.admission_refusals
                } else {
                    &mut s.write_refusals
                };
                failures.insert(
                    "HelmChart/cert-manager".to_owned(),
                    Status::new(422, "Invalid", "chart refused"),
                );
            });
            let (status, error) = call(&app, "apply", "install", &catalog_version()).await;
            assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{error}");
            let writes = cluster.inspect(|s| s.writes.clone()).unwrap();
            assert_eq!(writes.first().unwrap().target.resource.kind, "Namespace");
            assert_eq!(error["applied"][0]["kind"], "Namespace", "{error}");
            assert_eq!(error["applied"][0]["name"], writes[0].target.name);
            assert!(error["applied"][0]["uid"].is_string());
            assert_eq!(error["applied"].as_array().unwrap().len(), 1);
            assert_eq!(error["failed"]["object"]["name"], "cert-manager");
            assert_eq!(error["failed"]["dryRun"], dry_run);
            assert_eq!(error.get("unknown"), None);
        }
    }

    /// cert-manager is ready before its webhook listens, and kube-apiserver calls the webhook for
    /// the issuer of the second step.
    #[tokio::test(start_paused = true)]
    async fn a_step_waits_for_the_webhook_of_the_step_before() {
        let refused = Status::new(
            500,
            "InternalError",
            "Internal error occurred: failed calling webhook \"webhook.cert-manager.io\": failed to \
             call webhook: Post \"https://cert-manager-webhook.cert-manager.svc:443/validate?timeout=30s\": \
             dial tcp 10.43.7.12:443: connect: connection refused",
        );
        for (listens_after, expected) in [
            (10, StatusCode::OK),
            (600, StatusCode::INTERNAL_SERVER_ERROR),
        ] {
            let cluster = cluster();
            let app = app(&cluster, false);
            call(&app, "apply", "install", &catalog_version()).await;
            chart_installed(&cluster);
            cluster.update(|s| {
                s.admission_refusals.insert(
                    "ClusterIssuer/letsencrypt-staging".to_owned(),
                    refused.clone(),
                );
            });
            let version = catalog_version();
            let listens = async {
                tokio::time::sleep(Duration::from_secs(listens_after)).await;
                cluster.update(|s| s.admission_refusals.clear());
            };

            let ((status, answer), ()) =
                tokio::join!(call(&app, "apply", "install", &version), listens);

            assert_eq!(status, expected, "{answer}");
            if expected != StatusCode::OK {
                assert_eq!(answer["kind"], "cluster-error", "{answer}");
                assert_eq!(answer["kubernetes"]["message"], refused.message);
            }
        }
    }

    #[tokio::test]
    async fn a_delete_that_finds_the_object_gone_counts_as_done() {
        let cluster = cluster();
        let app = app(&cluster, false);
        call(&app, "apply", "install", &catalog_version()).await;
        chart_installed(&cluster);
        call(&app, "apply", "install", &catalog_version()).await;
        call(&app, "apply", "remove", &catalog_version()).await;
        // helm-controller removes its finalizer between the plan's read and the delete.
        cluster.update(|s| {
            s.write_refusals.insert(
                "HelmChart/cert-manager".to_owned(),
                Status::new(
                    404,
                    "NotFound",
                    "helmcharts.helm.cattle.io \"cert-manager\" not found",
                ),
            );
        });

        let (status, applied) = call(&app, "apply", "remove", &catalog_version()).await;

        assert_eq!(status, StatusCode::OK, "{applied}");
    }

    /// The kinds written so far, in order.
    fn written_kinds(cluster: &MemoryCluster) -> Vec<String> {
        cluster
            .inspect(|s| {
                s.writes
                    .iter()
                    .map(|w| w.target.resource.kind.clone())
                    .collect()
            })
            .unwrap()
    }

    #[tokio::test]
    async fn reading_the_plan_never_writes_the_step_that_is_due() {
        let cluster = cluster();
        let app = app(&cluster, false);
        let (_, applied) = call(&app, "apply", "install", &catalog_version()).await;
        let step = &applied["plan"]["steps"][0];
        assert_eq!(step["state"], "waiting");
        assert_eq!(
            step["waitsFor"],
            json!({"kind": "HelmChart", "namespace": "kube-system", "name": "cert-manager"})
        );
        assert_eq!(applied["plan"].get("next"), None, "nothing is due");

        chart_installed(&cluster);
        let before = written_kinds(&cluster);
        for _ in 0..3 {
            let (_, plan) = call(&app, "plan", "install", "").await;
            assert_eq!(plan["next"], "cert-manager/issuers");
        }
        assert_eq!(written_kinds(&cluster), before);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_step_two_tabs_ask_for_is_written_once() {
        let cluster = cluster();
        let app = app(&cluster, false);
        let (_, plan) = call(&app, "plan", "install", "").await;
        let request = json!({"action": "install", "settingsVersions":versions(&plan)});
        let step = reviewed(&plan, "cert-manager/cert-manager");
        let version = catalog_version();
        let body = step_body(&version, &request, &step);
        let answers = crate::common::apply_together(
            &app,
            "/api/v1/cluster/components/cert-manager/apply",
            &body,
            2,
        )
        .await;

        assert_eq!(written_kinds(&cluster), ["Namespace", "HelmChart"]);
        for (status, applied) in answers {
            assert_eq!(status, StatusCode::OK, "{applied}");
            assert_eq!(applied["plan"]["steps"][0]["state"], "waiting");
        }

        // A tab left behind asks for it again once a later step is due.
        chart_installed(&cluster);
        let (_, late) = apply_step(&app, "cert-manager", &version, &request, &step).await;
        assert_eq!(late["written"], json!([]));
        assert_eq!(late["plan"]["next"], "cert-manager/issuers");
        assert!(dynamic(&cluster, "ClusterIssuer", "letsencrypt").is_none());
    }

    /// Given an install whose browser closes after its first write, then the rest of the step is
    /// written.
    #[tokio::test]
    async fn an_install_goes_on_when_its_request_ends() {
        let cluster = cluster();
        let gate = Arc::new(tokio::sync::Semaphore::new(1));
        let held = Recording::new(cluster.clone()).holding_writes_of("cert-manager", &gate);
        let app = TestApi::new(&held)
            .signed_in(TOKEN)
            .with_catalog(Arc::new(Api::default()))
            .router();
        let request =
            tokio::spawn(async move { call(&app, "apply", "install", &catalog_version()).await });
        let written = async |count| {
            while written_kinds(&cluster).len() < count {
                tokio::task::yield_now().await;
            }
        };
        let patience = Duration::from_secs(10);
        tokio::time::timeout(patience, written(1)).await.unwrap();
        request.abort();
        assert!(request.await.unwrap_err().is_cancelled());
        gate.add_permits(1);
        tokio::time::timeout(patience, written(2))
            .await
            .expect("the write after the request ended is made");
        assert_eq!(written_kinds(&cluster), ["Namespace", "HelmChart"]);
    }

    #[tokio::test]
    async fn an_install_goes_on_after_a_lost_answer_and_a_restart() {
        let cluster = cluster();
        // The namespace has the chart's name: its answer is lost, and the chart is not sent.
        let lossy = Recording::new(cluster.clone()).losing_answers_to("cert-manager");
        let first = TestApi::new(&lossy)
            .signed_in(TOKEN)
            .with_catalog(Arc::new(Api::default()))
            .router();
        let (status, problem) = call(&first, "apply", "install", &catalog_version()).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{problem}");
        assert_eq!(problem["unknown"]["kind"], "Namespace", "{problem}");
        assert_eq!(problem["failed"]["dryRun"], false);
        assert_eq!(written_kinds(&cluster), ["Namespace"]);

        let restarted = app(&cluster, false);
        let (_, plan) = call(&restarted, "plan", "install", "").await;
        progress_is(&plan, "lostAnswer");
        assert_eq!(plan["next"], "cert-manager/cert-manager");
        let (status, applied) = call(&restarted, "apply", "install", &catalog_version()).await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        assert!(dynamic(&cluster, "HelmChart", "cert-manager").is_some());
    }

    #[tokio::test]
    async fn a_write_the_review_did_not_list_is_refused() {
        let cluster = cluster();
        let app = app(&cluster, false);
        let (_, plan) = call(&app, "plan", "install", "").await;
        let mut step = reviewed(&plan, "cert-manager/cert-manager");
        (step["writes"].as_array_mut().unwrap()).retain(|w| w["kind"] != "HelmChart");
        let request = json!({"action": "install", "settingsVersions":versions(&plan)});

        let (status, problem) =
            apply_step(&app, "cert-manager", &catalog_version(), &request, &step).await;

        assert_eq!(status, StatusCode::CONFLICT, "{problem}");
        let detail = problem["detail"].as_str().unwrap();
        assert!(detail.contains("HelmChart cert-manager"), "{detail}");
        assert_eq!(written_kinds(&cluster), Vec::<String>::new());
    }

    #[tokio::test]
    async fn a_reviewed_removal_never_deletes_another_object_of_the_same_name() {
        let cluster = cluster();
        let app = app(&cluster, false);
        call(&app, "apply", "install", &catalog_version()).await;
        chart_installed(&cluster);
        call(&app, "apply", "install", &catalog_version()).await;
        let (_, plan) = call(&app, "plan", "remove", "").await;
        let id = plan["next"].as_str().unwrap();
        let step = reviewed(&plan, id);
        let deleted = &step["writes"][0];
        assert_eq!(deleted["op"], "delete", "{plan}");
        cluster.update(|s| {
            let again = (s.dynamic.iter_mut())
                .find(|o| o.metadata.name.as_deref() == deleted["name"].as_str())
                .unwrap();
            again.metadata.uid = Some("made-again".to_owned());
        });
        let before = written_kinds(&cluster);

        let request = json!({"action": "remove"});
        let (status, problem) =
            apply_step(&app, "cert-manager", &catalog_version(), &request, &step).await;

        assert_eq!(status, StatusCode::CONFLICT, "{problem}");
        assert_eq!(problem["summary"]["key"], "problem.summary.replaced");
        assert_eq!(written_kinds(&cluster), before);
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

    /// Given a chart Zeabur installed and a CRD that Helm made from the chart's `crds/`, when the
    /// component is updated, then the CRD is written without a take-over. A field that `kubectl`
    /// owns still needs one.
    #[tokio::test]
    async fn an_update_writes_the_crds_that_helm_made_for_our_chart() {
        let name = "ingressroutes.traefik.io";
        for (manager, state, conflicts) in [("helm", "pending", 0), ("kubectl", "failed", 1)] {
            let cluster = cluster();
            put(
                &cluster,
                json!({
                    "apiVersion": "helm.cattle.io/v1", "kind": "HelmChart",
                    "metadata": {"name": "traefik", "namespace": "kube-system", "uid": "1",
                                 "resourceVersion": "1",
                                 "labels": {(MANAGED_BY): MANAGED_BY_ZEABUR, (COMPONENT): "traefik"}},
                    "spec": {"chart": "traefik"},
                }),
            );
            let owned = |manager: &str, field: &str| {
                json!({"manager": manager, "operation": "Apply",
                       "apiVersion": "apiextensions.k8s.io/v1", "fieldsType": "FieldsV1",
                       "fieldsV1": {"f:spec": {(field): {}}}})
            };
            put(
                &cluster,
                json!({
                    "apiVersion": "apiextensions.k8s.io/v1", "kind": "CustomResourceDefinition",
                    "metadata": {"name": name, "uid": "1", "resourceVersion": "1",
                                 "managedFields": [owned("helm", "f:group"), owned(manager, "f:scope")]},
                    "spec": {"group": "traefik.io", "scope": "Cluster"},
                }),
            );
            let app = app(&cluster, false);
            let (status, plan) = call_for(&app, "traefik", "plan", "install", "").await;
            assert_eq!(status, StatusCode::OK, "{plan}");
            let step = plan["steps"]
                .as_array()
                .unwrap()
                .iter()
                .find(|s| s["release"] == "traefik-crds")
                .unwrap();
            let write = step["writes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|w| w["name"] == name)
                .unwrap();
            let found = write["conflicts"].as_array().map_or(0, Vec::len);
            assert_eq!(
                (&step["state"], found),
                (&json!(state), conflicts),
                "{manager}"
            );
        }
    }

    /// Given an `HTTPRoute` CRD that Zeabur installed, whose stored versions have one that
    /// Traefik's CRD lacks, when Traefik's install is planned, then it is refused with the version
    /// to migrate.
    #[tokio::test]
    async fn a_crd_that_drops_a_stored_version_refuses_the_install() {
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
                             "labels": {"app.kubernetes.io/managed-by": "zeabur",
                                        "catalog.zeabur.com/component": "traefik"},
                             "annotations": {"gateway.networking.k8s.io/bundle-version": "v1.0.0"}},
                "spec": {"group": "gateway.networking.k8s.io", "scope": "Namespaced",
                         "names": {"kind": "HTTPRoute", "plural": "httproutes"},
                         "versions": [{"name": "v1alpha2", "served": true, "storage": true}]},
                "status": {"storedVersions": ["v1alpha2"]},
            }),
        );
        let (status, problem) =
            call_for(&app(&cluster, false), "traefik", "plan", "install", "").await;
        assert_eq!(status, StatusCode::CONFLICT, "{problem}");
        assert_eq!(
            problem["summary"]["key"],
            "problem.summary.storedVersionDropped"
        );
        assert_eq!(problem["summary"]["params"]["crd"], HTTP_ROUTE_CRD);
        assert_eq!(problem["summary"]["params"]["versions"], "v1alpha2");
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
    async fn a_namespace_whose_pods_meet_the_declared_level_gets_it() {
        let cluster = cluster();
        privileged_cert_manager(&cluster);
        let app = app(&cluster, false);
        call(&app, "apply", "install", &catalog_version()).await;
        assert_eq!(enforce(&cluster), "restricted");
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
    async fn a_certificate_outside_cert_managers_namespace_keeps_it() {
        let cluster = cluster();
        let app = app(&cluster, false);
        call(&app, "apply", "install", &catalog_version()).await;
        chart_installed(&cluster);
        put(
            &cluster,
            json!({
                "apiVersion": "cert-manager.io/v1",
                "kind": "Certificate",
                "metadata": {"name": "shop-tls", "namespace": "shop"},
            }),
        );
        let (status, problem) = call(&app, "plan", "remove", "").await;
        assert_eq!(status, StatusCode::CONFLICT, "{problem}");
        // Not a change after the review: the summary names what uses it.
        assert_eq!(problem["summary"]["key"], "problem.summary.inUse");
        assert_eq!(
            problem["summary"]["params"]["users"],
            "Certificate shop/shop-tls"
        );
        assert_eq!(problem["fixKey"]["key"], "problem.conflict.fix.inUse");
    }

    #[tokio::test]
    async fn an_object_zeabur_wrote_for_another_component_keeps_it_in_any_namespace() {
        let cluster = cluster();
        let app = app(&cluster, false);
        call(&app, "apply", "install", &catalog_version()).await;
        chart_installed(&cluster);
        put(
            &cluster,
            json!({
                "apiVersion": "cert-manager.io/v1",
                "kind": "Certificate",
                "metadata": {
                    "name": "webhook-tls",
                    "namespace": "cert-manager",
                    "labels": {"catalog.zeabur.com/component": "cloudnative-pg"},
                },
            }),
        );
        let (status, problem) = call(&app, "plan", "remove", "").await;
        assert_eq!(status, StatusCode::CONFLICT, "{problem}");
        assert!(
            problem["detail"]
                .as_str()
                .unwrap()
                .contains("Certificate cert-manager/webhook-tls")
        );
    }

    #[tokio::test]
    async fn a_component_needing_it_keeps_it_but_its_leftover_crds_do_not() {
        let cluster = cluster();
        let app = app(&cluster, false);
        call(&app, "apply", "install", &catalog_version()).await;
        chart_installed(&cluster);
        has_crd(&cluster, "clusters.postgresql.cnpg.io");
        let (status, plan) = call(&app, "plan", "remove", "").await;
        assert_eq!(status, StatusCode::OK, "{plan}");

        workload(
            &cluster,
            "cnpg-system/cloudnative-pg",
            "cloudnative-pg-0.26.0",
        );
        let (status, problem) = call(&app, "plan", "remove", "").await;
        assert_eq!(status, StatusCode::CONFLICT, "{problem}");
        assert!(
            problem["detail"]
                .as_str()
                .unwrap()
                .contains("cloudnative-pg needs cert-manager")
        );
        // Not a change after the review: the summary names what needs it.
        assert_eq!(problem["kind"], "conflict");
        assert_eq!(problem["summary"]["key"], "problem.summary.inUse");
        assert_eq!(problem["summary"]["params"]["users"], "cloudnative-pg");
        assert_eq!(problem["fixKey"]["key"], "problem.conflict.fix.removeFirst");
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
            .with_service_account(&cluster)
            .with_catalog(Arc::<Asked>::clone(&asked))
            .router();
        tokio::time::timeout(Duration::from_secs(5), asked.0.notified())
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

    /// What the API server does with a CRD once it is written: it serves it.
    fn established(cluster: &MemoryCluster, name: &str) {
        let mut crd = dynamic(cluster, "CustomResourceDefinition", name).unwrap();
        crd["status"] = json!({"conditions": [
            {"type": "NamesAccepted", "status": "True"},
            {"type": "Established", "status": "True"},
        ]});
        put(cluster, crd);
    }

    #[tokio::test]
    async fn a_component_installs_from_manifest_files_and_its_removal_keeps_the_crds() {
        let cluster = cluster_with_crds();
        let app = app(&cluster, false);
        let suc = "system-upgrade-controller";

        let (status, plan) = call_for(&app, suc, "plan", "install", "").await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        assert_eq!(states(&plan), ["crds pending", "controller pending"]);
        let kinds: Vec<&str> = plan["steps"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|s| s["writes"].as_array().unwrap())
            .map(|w| w["kind"].as_str().unwrap())
            .collect();
        assert_eq!(
            kinds,
            ["Namespace", "CustomResourceDefinition", "Deployment"],
            "the controller file's Namespace is written once, by the first step"
        );

        let (_, applied) = call_for(&app, suc, "apply", "install", &catalog_version()).await;
        assert_eq!(
            states(&applied["plan"]),
            ["crds waiting", "controller pending"]
        );
        let crd = dynamic(
            &cluster,
            "CustomResourceDefinition",
            "plans.upgrade.cattle.io",
        )
        .unwrap();
        assert_eq!(
            crd["metadata"]["labels"]["catalog.zeabur.com/component"],
            suc
        );
        established(&cluster, "plans.upgrade.cattle.io");
        let (_, applied) = call_for(&app, suc, "apply", "install", &catalog_version()).await;
        assert_eq!(
            states(&applied["plan"]),
            ["crds ready", "controller waiting"]
        );
        let deployments = cluster
            .inspect(|s| s.objects.get("system-upgrade").map(|n| n.deployments.len()))
            .flatten();
        assert_eq!(deployments, Some(1));

        // Removal deletes the controller; the CRD stays, as deleting it would delete every Plan.
        let (status, plan) = call_for(&app, suc, "plan", "remove", "").await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        assert_eq!(states(&plan), ["controller pending"]);
        assert_eq!(
            plan["leftovers"],
            json!([
                "customresourcedefinitions/plans.upgrade.cattle.io",
                "namespaces/system-upgrade"
            ])
        );
        let (_, applied) = call_for(&app, suc, "apply", "remove", &catalog_version()).await;
        assert_eq!(applied["plan"]["done"], true, "{applied}");
        assert!(
            dynamic(
                &cluster,
                "CustomResourceDefinition",
                "plans.upgrade.cattle.io"
            )
            .is_some()
        );
    }

    #[tokio::test]
    async fn a_crd_whose_labels_its_controller_replaced_stays_zeaburs() {
        let cluster = cluster_with_crds();
        let app = app(&cluster, false);
        let suc = "system-upgrade-controller";
        call_for(&app, suc, "apply", "install", &catalog_version()).await;
        // The controller updates its embedded CRD on start: Zeabur's labels go, its fields stay.
        let mut crd = dynamic(
            &cluster,
            "CustomResourceDefinition",
            "plans.upgrade.cattle.io",
        )
        .unwrap();
        crd["metadata"]["labels"] = json!({});
        crd["metadata"]["managedFields"] = json!([
            {"manager": "zeabur", "operation": "Apply", "apiVersion": "apiextensions.k8s.io/v1"},
        ]);
        put(&cluster, crd);
        established(&cluster, "plans.upgrade.cattle.io");
        let (status, plan) = call_for(&app, suc, "plan", "install", "").await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        assert_eq!(states(&plan), ["crds ready", "controller pending"]);
    }

    #[tokio::test]
    async fn a_release_whose_crds_another_tool_installed_is_left_out() {
        let cluster = cluster_with_crds();
        put(
            &cluster,
            json!({
                "apiVersion": "apiextensions.k8s.io/v1",
                "kind": "CustomResourceDefinition",
                "metadata": {"name": "policyreports.wgpolicyk8s.io",
                             "labels": {"app.kubernetes.io/managed-by": "kyverno"}},
            }),
        );
        let (status, plan) = call_for(&app(&cluster, false), "falco", "plan", "install", "").await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        assert_eq!(
            states(&plan),
            [
                "policy-report-crds pending",
                "alert-readers pending",
                "falco pending"
            ]
        );
        let kept: Vec<(&str, &str)> = plan["steps"][0]["writes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|w| (w["kind"].as_str().unwrap(), w["name"].as_str().unwrap()))
            .collect();
        assert_eq!(
            kept,
            [("Namespace", "falco")],
            "the release's CRDs are left out, the component's namespace is not"
        );

        // Once Zeabur wrote them, the release stays in the plan.
        let cluster = cluster_with_crds();
        let app = app(&cluster, false);
        let (_, applied) = call_for(&app, "falco", "apply", "install", &catalog_version()).await;
        assert_eq!(
            states(&applied["plan"])[0],
            "policy-report-crds waiting",
            "{applied}"
        );
        let (_, plan) = call_for(&app, "falco", "plan", "install", "").await;
        assert_eq!(states(&plan)[0], "policy-report-crds waiting");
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

    /// The cluster with Traefik that K3s packages, and an app whose cert-manager adds values to it.
    fn packaged(version: &str) -> (MemoryCluster, Router) {
        let cluster = cluster_with_crds();
        packaged_chart(
            &cluster,
            "traefik",
            &format!("https://%{{KUBERNETES_API}}%/static/charts/traefik-{version}.tgz"),
        );
        let app = TestApi::new(&cluster)
            .signed_in(TOKEN)
            .with_catalog(Arc::new(Api {
                contributes: Some(Contributes::Bouncer),
                ..Api::default()
            }))
            .router();
        (cluster, app)
    }

    fn assert_packaged_traefik_values(config: &Value) {
        let content = config["spec"]["valuesContent"].as_str().unwrap();
        let values: Value = serde_saphyr::from_str(content).unwrap();
        // Only the contribution: the packaged chart keeps the distribution's own values.
        assert_eq!(values["ports"]["web"]["middlewares"], json!(["bouncer"]));
        assert_eq!(values["service"], Value::Null);
        assert_eq!(values["deployment"], Value::Null);
    }

    fn remove_release(cluster: &MemoryCluster, name: &str) {
        cluster.update(|s| {
            s.dynamic
                .retain(|o| o.metadata.name.as_deref() != Some(name));
        });
    }

    fn deployed(cluster: &MemoryCluster, namespace: &str, name: &str) {
        put(
            cluster,
            json!({"apiVersion":"v1","kind":"Secret","metadata":{"name":format!("sh.helm.release.v1.{name}.v1"),"namespace":namespace,"labels":{"owner":"helm","name":name,"status":"deployed","version":"1"}}}),
        );
    }

    /// helm-controller installs the packaged Traefik with its config, after Zeabur's writes.
    fn traefik_installed(cluster: &MemoryCluster) {
        deployed(cluster, "kube-system", "traefik");
        let mut chart = dynamic(cluster, "HelmChart", "traefik").unwrap();
        chart["status"] = json!({"jobName": "helm-install-traefik"});
        put(cluster, chart);
        cluster.update(|s| {
            let job = json!({
                "apiVersion": "batch/v1",
                "kind": "Job",
                "metadata": {"name": "helm-install-traefik", "namespace": "kube-system",
                             "creationTimestamp": "2030-01-01T00:00:00Z"},
                "status": {"conditions": [
                    {"type": "SuccessCriteriaMet", "status": "True"},
                    {"type": "Complete", "status": "True"},
                ]},
            });
            let kube_system = s.objects.get_mut("kube-system").unwrap();
            kube_system.jobs.push(serde_json::from_value(job).unwrap());
        });
    }

    #[tokio::test]
    async fn a_chart_written_before_and_after_its_contributor_is_done_with_the_values() {
        let cluster = cluster();
        let app = TestApi::new(&cluster)
            .signed_in(TOKEN)
            .with_catalog(Arc::new(Api {
                contributes: Some(Contributes::ToNeeded),
                ..Api::default()
            }))
            .router();
        let (status, plan) = call_for(&app, "cloudnative-pg", "plan", "install", "").await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        assert_eq!(
            states(&plan),
            [
                "cert-manager pending",
                "issuers pending",
                "cloudnative-pg pending",
                "plugin-barman-cloud pending",
                "image-catalog pending",
                "cert-manager pending"
            ]
        );
        call_for(
            &app,
            "cloudnative-pg",
            "apply",
            "install",
            &catalog_version(),
        )
        .await;
        chart_installed(&cluster);
        // The last step writes the chart again with cloudnative-pg's value, and helm-controller
        // installs it.
        let mut chart = dynamic(&cluster, "HelmChart", "cert-manager").unwrap();
        let values = chart["spec"]["valuesContent"].as_str().unwrap().to_owned();
        chart["spec"]["valuesContent"] = json!(format!("added: cnpg\n{values}"));
        // Another manager that shares the values does not make it an edit.
        chart["metadata"]["managedFields"] = json!([
            {"manager": "zeabur", "operation": "Apply", "apiVersion": "helm.cattle.io/v1",
             "fieldsType": "FieldsV1", "fieldsV1": {"f:spec": {"f:valuesContent": {}}}},
            {"manager": "kubectl-edit", "operation": "Update", "apiVersion": "helm.cattle.io/v1",
             "fieldsType": "FieldsV1", "fieldsV1": {"f:spec": {"f:valuesContent": {}}}},
        ]);
        put(&cluster, chart);
        let (_, plan) = call_for(&app, "cloudnative-pg", "plan", "install", "").await;
        let now = states(&plan);
        // The first write is done too: applying it again would take the value out.
        assert_eq!(
            now.first().map(String::as_str),
            Some("cert-manager ready"),
            "{now:?}"
        );
        assert_eq!(
            now.last().map(String::as_str),
            Some("cert-manager ready"),
            "{now:?}"
        );
    }

    #[tokio::test]
    async fn a_component_waits_for_the_health_checks_of_the_one_it_needs() {
        let cluster = cluster();
        let app = app(&cluster, false);
        call_for(
            &app,
            "cloudnative-pg",
            "apply",
            "install",
            &catalog_version(),
        )
        .await;
        chart_installed(&cluster);
        // helm-controller is done, but cert-manager's webhook does not serve yet.
        cluster.update(|s| {
            let ns = s.objects.get_mut("cert-manager").unwrap();
            let webhook = ns
                .deployments
                .iter_mut()
                .find(|d| d.metadata.name.as_deref() == Some("cert-manager-webhook"))
                .unwrap();
            webhook.status = serde_json::from_value(json!({
                "observedGeneration": 1, "replicas": 1, "updatedReplicas": 1,
                "readyReplicas": 0, "availableReplicas": 0,
                "conditions": [{"type": "Available", "status": "False"}],
            }))
            .unwrap();
        });

        // cert-manager's own issuers are written; cloudnative-pg's chart waits.
        call_for(
            &app,
            "cloudnative-pg",
            "apply",
            "install",
            &catalog_version(),
        )
        .await;
        issuers_registered(&cluster);
        let (_, applied) = call_for(
            &app,
            "cloudnative-pg",
            "apply",
            "install",
            &catalog_version(),
        )
        .await;
        let plan = &applied["plan"];
        assert_eq!(
            states(plan)[..3],
            [
                "cert-manager ready",
                "issuers ready",
                "cloudnative-pg pending"
            ]
        );
        let webhook = plan["checks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["name"] == "webhook")
            .unwrap();
        assert_eq!(webhook["state"], "waiting", "{plan}");
        assert_eq!(applied["written"], json!([]));
        assert!(dynamic(&cluster, "HelmChart", "cnpg").is_none());

        // Once the webhook serves, the chart is written.
        cluster.update(|s| {
            let ns = s.objects.get_mut("cert-manager").unwrap();
            for d in &mut ns.deployments {
                if let Some(status) = d.status.as_mut() {
                    status.ready_replicas = Some(1);
                    status.available_replicas = Some(1);
                    for c in status.conditions.iter_mut().flatten() {
                        c.status = "True".to_owned();
                    }
                }
            }
        });
        call_for(
            &app,
            "cloudnative-pg",
            "apply",
            "install",
            &catalog_version(),
        )
        .await;
        assert!(dynamic(&cluster, "HelmChart", "cnpg").is_some());
    }

    #[tokio::test]
    async fn values_for_packaged_traefik_go_in_its_config_and_leave_with_the_component() {
        let (cluster, app) = packaged(PACKAGED_TRAEFIK);
        let (status, plan) = call(&app, "plan", "install", "").await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        let steps = plan["steps"].as_array().unwrap();
        let crds = steps
            .iter()
            .position(|s| s["release"] == "gateway-api-crds")
            .unwrap();
        let config = steps
            .iter()
            .position(|s| s["release"] == "traefik")
            .unwrap();
        assert!(crds < config);
        assert_eq!(steps[crds]["writes"][0]["name"], HTTP_ROUTE_CRD);
        assert_eq!(steps[config]["writes"][0]["kind"], "HelmChartConfig");

        call(&app, "apply", "install", &catalog_version()).await;
        chart_installed(&cluster);
        call(&app, "apply", "install", &catalog_version()).await;
        issuers_registered(&cluster);
        call(&app, "apply", "install", &catalog_version()).await;
        assert!(dynamic(&cluster, "HelmChartConfig", "traefik").is_none());
        established(&cluster, HTTP_ROUTE_CRD);
        let (_, applied) = call(&app, "apply", "install", &catalog_version()).await;
        assert!(states(&applied["plan"]).ends_with(&[
            "gateway-api-crds ready".to_owned(),
            "traefik waiting".to_owned(),
        ]));
        let config = dynamic(&cluster, "HelmChartConfig", "traefik").unwrap();
        assert_eq!(config["metadata"]["namespace"], "kube-system");
        assert_packaged_traefik_values(&config);
        assert_eq!(
            config["metadata"]["labels"]["app.kubernetes.io/managed-by"],
            "zeabur"
        );

        // Removal takes the values out of Traefik first, then removes cert-manager.
        let (status, plan) = call(&app, "plan", "remove", "").await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        assert_eq!(
            states(&plan),
            [
                "traefik pending",
                "issuers pending",
                "cert-manager pending",
                "traefik pending"
            ]
        );
        // The config stays, empty, and cert-manager waits until Traefik is installed without
        // the values: its middleware is still in Traefik until then.
        let (_, applied) = call(&app, "apply", "remove", &catalog_version()).await;
        let config = dynamic(&cluster, "HelmChartConfig", "traefik").unwrap();
        assert_eq!(config["spec"]["valuesContent"], "");
        assert_eq!(
            states(&applied["plan"]),
            [
                "traefik waiting",
                "issuers pending",
                "cert-manager pending",
                "traefik pending"
            ]
        );
        // helm-controller installs Traefik without the values: cert-manager goes, then the
        // empty config.
        traefik_installed(&cluster);
        let (_, plan) = call(&app, "plan", "remove", "").await;
        assert_eq!(
            states(&plan),
            [
                "traefik ready",
                "issuers pending",
                "cert-manager pending",
                "traefik pending"
            ]
        );
        let (_, applied) = call(&app, "apply", "remove", &catalog_version()).await;
        assert_eq!(
            states(&applied["plan"]),
            [
                "traefik ready",
                "issuers ready",
                "cert-manager pending",
                "traefik pending"
            ]
        );
        assert!(dynamic(&cluster, "HelmChartConfig", "traefik").is_some());
        let (_, applied) = call(&app, "apply", "remove", &catalog_version()).await;
        assert_eq!(
            states(&applied["plan"]),
            [
                "traefik ready",
                "issuers ready",
                "cert-manager ready",
                "traefik pending"
            ]
        );
        let (status, applied) = call(&app, "apply", "remove", &catalog_version()).await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        assert_eq!(applied["plan"]["done"], true, "{applied}");
        assert!(dynamic(&cluster, "HelmChartConfig", "traefik").is_none());
    }

    #[tokio::test]
    async fn a_removal_plan_tells_a_rewrite_of_another_component_from_a_delete() {
        let (cluster, app) = packaged(PACKAGED_TRAEFIK);
        call(&app, "apply", "install", &catalog_version()).await;
        chart_installed(&cluster);
        call(&app, "apply", "install", &catalog_version()).await;
        issuers_registered(&cluster);
        call(&app, "apply", "install", &catalog_version()).await;
        established(&cluster, HTTP_ROUTE_CRD);
        call(&app, "apply", "install", &catalog_version()).await;

        let (status, plan) = call(&app, "plan", "remove", "").await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        let ops: Vec<String> = plan["steps"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| {
                let ops: Vec<&str> = s["writes"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|w| w["op"].as_str().unwrap())
                    .collect();
                format!("{} {}", s["release"].as_str().unwrap(), ops.join(","))
            })
            .collect();
        // Traefik is written again without cert-manager's values, and its empty config goes last.
        assert_eq!(ops.first().map(String::as_str), Some("traefik apply"));
        assert!(ops[1..].iter().all(|o| !o.contains("apply")), "{ops:?}");
        assert_eq!(ops.last().map(String::as_str), Some("traefik delete"));
    }

    #[tokio::test]
    async fn a_removal_keeps_a_config_with_the_persons_own_values() {
        let (cluster, app) = packaged(PACKAGED_TRAEFIK);
        call(&app, "apply", "install", &catalog_version()).await;
        chart_installed(&cluster);
        call(&app, "apply", "install", &catalog_version()).await;
        issuers_registered(&cluster);
        call(&app, "apply", "install", &catalog_version()).await;
        established(&cluster, HTTP_ROUTE_CRD);
        call(&app, "apply", "install", &catalog_version()).await;
        let mut config = dynamic(&cluster, "HelmChartConfig", "traefik").unwrap();
        config["spec"]["values"] = json!({"logs": {"general": {"level": "DEBUG"}}});
        put(&cluster, config);

        let (status, plan) = call(&app, "plan", "remove", "").await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        let traefik_ops: Vec<&str> = plan["steps"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|s| s["release"] == "traefik")
            .flat_map(|s| s["writes"].as_array().unwrap())
            .map(|w| w["op"].as_str().unwrap())
            .collect();
        assert_eq!(traefik_ops, ["apply"]);
    }

    #[tokio::test]
    async fn an_installed_config_with_other_values_is_written_again() {
        let (cluster, app) = packaged(PACKAGED_TRAEFIK);
        call(&app, "apply", "install", &catalog_version()).await;
        chart_installed(&cluster);
        call(&app, "apply", "install", &catalog_version()).await;
        issuers_registered(&cluster);
        call(&app, "apply", "install", &catalog_version()).await;
        established(&cluster, HTTP_ROUTE_CRD);
        call(&app, "apply", "install", &catalog_version()).await;
        // helm-controller installs Traefik with the config.
        traefik_installed(&cluster);
        let (_, plan) = call(&app, "plan", "install", "").await;
        assert_eq!(
            states(&plan).last().map(String::as_str),
            Some("traefik ready")
        );

        // An earlier catalog release added other values.
        let mut config = dynamic(&cluster, "HelmChartConfig", "traefik").unwrap();
        config["spec"]["valuesContent"] = json!("ports: {}\n");
        put(&cluster, config);
        let (_, plan) = call(&app, "plan", "install", "").await;
        assert_eq!(
            states(&plan).last().map(String::as_str),
            Some("traefik pending")
        );
        call(&app, "apply", "install", &catalog_version()).await;
        let config = dynamic(&cluster, "HelmChartConfig", "traefik").unwrap();
        assert_packaged_traefik_values(&config);
    }

    #[tokio::test]
    async fn a_packaged_traefik_of_an_older_major_takes_contributions() {
        let (cluster, app) = packaged(OLDER_PACKAGED_TRAEFIK);
        let (status, plan) = call(&app, "plan", "install", "").await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        assert_eq!(cluster.inspect(|s| s.writes.len()), Some(0));
    }

    #[tokio::test]
    async fn a_helm_chart_config_the_person_wrote_is_left_as_it_is() {
        let (cluster, app) = packaged(OLDER_PACKAGED_TRAEFIK);
        let theirs = json!({
            "apiVersion": "helm.cattle.io/v1",
            "kind": "HelmChartConfig",
            "metadata": {"name": "traefik", "namespace": "kube-system"},
            "spec": {"valuesContent": "logs:\n  access:\n    enabled: true\n"},
        });
        put(&cluster, theirs.clone());
        let (status, plan) = call(&app, "plan", "install", "").await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        assert_eq!(states(&plan), ["cert-manager pending", "issuers pending"]);
        assert!(plan["warnings"].as_array().unwrap().contains(&json!({
            "type": "unchanged",
            "component": "traefik",
            "values": BOUNCER,
        })));

        call(&app, "apply", "install", &catalog_version()).await;
        chart_installed(&cluster);
        call(&app, "apply", "install", &catalog_version()).await;
        let config = dynamic(&cluster, "HelmChartConfig", "traefik").unwrap();
        assert_eq!(config["spec"], theirs["spec"]);
        let (_, plan) = call(&app, "plan", "remove", "").await;
        assert_eq!(states(&plan), ["issuers pending", "cert-manager pending"]);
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

        // Nothing says whether a store that does not read restarts.
        let mut odd = dynamic(&cluster, "Dragonfly", "cache").unwrap();
        let read = odd.clone();
        odd["spec"]["replicas"] = json!("one");
        put(&cluster, odd);
        let (status, refused) = call_for(&app, "dragonfly-operator", "plan", "install", "").await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "{refused}");
        assert!(refused.to_string().contains("Dragonfly cache"), "{refused}");
        put(&cluster, read);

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

        // Nothing says whether a database that does not read restarts.
        put(&cluster, postgres("odd", json!({"instances": "one"})));
        let (status, refused) = call_for(&app, "cloudnative-pg", "plan", "install", "").await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "{refused}");
        assert!(refused.to_string().contains("Cluster odd"), "{refused}");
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

    const METRICS_DISK: &str = "vmsingle.spec.storage.resources.requests.storage";

    /// A cluster with the operator's `kind` of store at `size`, on a volume of `held`.
    fn with_store(kind: &str, size: &str, held: &str, expands: bool) -> (MemoryCluster, Router) {
        let (resource, name) = match kind {
            "VMSingle" => ("vmsingles", "vm-victoria-metrics-k8s-stack"),
            _ => ("vlsingles", "victoria-logs"),
        };
        let version = if kind == "VMSingle" { "v1beta1" } else { "v1" };
        let cluster = cluster();
        has_crd(
            &cluster,
            &format!("{resource}.operator.victoriametrics.com"),
        );
        cluster.update(|s| {
            s.served.push(ServedResource {
                version: version.to_owned(),
                ..served("operator.victoriametrics.com", resource, kind, true)
            });
            s.served.push(served(
                "storage.k8s.io",
                "storageclasses",
                "StorageClass",
                false,
            ));
        });
        let disk = |size: &str| json!({"resources": {"requests": {"storage": size}}});
        let mut claim = disk(held);
        claim["storageClassName"] = json!("disks");
        for object in [
            json!({
                "apiVersion": format!("operator.victoriametrics.com/{version}"), "kind": kind,
                "metadata": {
                    "name": name, "namespace": "observability",
                    "labels": {(MANAGED_BY): MANAGED_BY_ZEABUR, (COMPONENT): "victoria-logs"},
                },
                "spec": {"storage": disk(size)},
            }),
            json!({
                "apiVersion": "v1", "kind": "PersistentVolumeClaim",
                "metadata": {
                    "name": format!("{}-{name}", kind.to_lowercase()),
                    "namespace": "observability",
                },
                "spec": claim,
            }),
            json!({
                "apiVersion": "storage.k8s.io/v1", "kind": "StorageClass",
                "metadata": {"name": "disks"},
                "provisioner": "example.com/disks", "allowVolumeExpansion": expands,
            }),
        ] {
            put(&cluster, object);
        }
        let app = app(&cluster, false);
        (cluster, app)
    }

    /// The refusals of the plan that sets the disk of VictoriaMetrics to `size`.
    async fn metrics_disk(app: &Router, size: &str) -> Value {
        let values = json!({"victoria-metrics": {"releases": {"k8s-stack": {"vmsingle": {
            "spec": {"storage": {"resources": {"requests": {"storage": size}}}}}}}}});
        let request = json!({"action": "install", "values": values});
        let (status, plan) = component(app, "victoria-metrics", "plan", "", request).await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        release_of(&plan, "k8s-stack")["problems"].clone()
    }

    #[tokio::test]
    async fn a_store_keeps_its_disk_or_gets_a_larger_one_where_the_class_expands() {
        let (_, app) = with_store("VMSingle", "5Gi", "5Gi", true);
        assert_eq!(metrics_disk(&app, "5Gi").await, json!([]));
        assert_eq!(metrics_disk(&app, "5120Mi").await[0]["at"], METRICS_DISK);
        let (_, same) = with_store("VMSingle", "1024Gi", "1024Gi", false);
        assert_eq!(metrics_disk(&same, "1Ti").await, json!([]));
        assert_eq!(metrics_disk(&app, "10Gi").await, json!([]));
        let (_, app) = with_store("VMSingle", "5Gi", "5Gi", false);
        assert_eq!(metrics_disk(&app, "5Gi").await, json!([]));
        // The person made the claim larger by hand, and this plan keeps the store's size.
        let (_, app) = with_store("VMSingle", "5Gi", "20Gi", true);
        assert_eq!(metrics_disk(&app, "5Gi").await, json!([]));
        assert_eq!(metrics_disk(&app, "20Gi").await, json!([]));
    }

    #[tokio::test]
    async fn a_disk_size_that_the_operator_refuses_is_a_problem_of_its_setting() {
        let (_, app) = with_store("VMSingle", "10Gi", "10Gi", true);
        let refused = metrics_disk(&app, "5Gi").await;
        assert_eq!(refused[0]["at"], METRICS_DISK, "{refused}");
        assert_eq!(
            refused[0]["summary"],
            json!({"key": "problem.summary.diskShrinks", "params": {"size": "10Gi"}})
        );

        let (_, app) = with_store("VMSingle", "5Gi", "5Gi", false);
        let refused = metrics_disk(&app, "10Gi").await;
        assert_eq!(refused[0]["at"], METRICS_DISK, "{refused}");
        assert_eq!(
            refused[0]["summary"],
            json!({
                "key": "problem.summary.diskFixed",
                "params": {"size": "5Gi", "storageClass": "disks"},
            })
        );
    }

    #[tokio::test]
    async fn a_step_with_a_refused_disk_size_is_not_written() {
        // The catalog's log store has a disk of 10Gi.
        let (cluster, app) = with_store("VLSingle", "5Gi", "5Gi", false);
        let (status, plan) = call_for(&app, "victoria-logs", "plan", "install", "").await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        let problems = &release_of(&plan, "logs")["problems"];
        assert_eq!(problems[0]["at"], "storage", "{plan}");
        assert!(plan.get("next").is_none(), "{plan}");

        let step = json!({
            "action": "install", "catalogVersion": catalog_version(), "step": plan.pointer("/steps/0"), "settingsVersions":versions(&plan),
        });
        let path = "/api/v1/cluster/components/victoria-logs/apply";
        let (status, refused) = send(&app, "POST", path, Some(&step)).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{refused}");
        assert_eq!(
            refused["summary"]["key"], "problem.summary.diskFixed",
            "{refused}"
        );
        assert_eq!(cluster.inspect(|s| s.writes.len()), Some(0));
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
        let request = json!({"action":"install","settingsVersions":versions(&plan),
            "values":{"victoria-logs":{"releases":{"logs":{"storageClass":"slow"}}}}});
        let mut object = dynamic(&cluster, "VLSingle", "victoria-logs").unwrap();
        object
            .get_mut("metadata")
            .unwrap()
            .as_object_mut()
            .unwrap()
            .insert("resourceVersion".to_owned(), json!("12"));
        object
            .as_object_mut()
            .unwrap()
            .insert("status".to_owned(), json!({"ready":true}));
        put(&cluster, object.clone());
        let check = || component(&app, "victoria-logs", "plan", "", request.clone());
        let (status, refreshed) = check().await;
        assert_eq!(status, StatusCode::OK, "{refreshed}");
        assert_eq!(
            release_of(&refreshed, "logs").pointer("/settingsVersion/resourceVersion"),
            Some(&json!("12"))
        );
        let upgrade = json!({"action":"install","settingsVersions":versions(&refreshed)});
        *object
            .pointer_mut("/metadata/annotations/catalog.zeabur.com~1inputs")
            .unwrap() = json!(json!({"storageClass":"other"}).to_string());
        put(&cluster, object.clone());
        changed(check().await);
        *object
            .pointer_mut("/metadata/annotations/catalog.zeabur.com~1inputs")
            .unwrap() = json!("{}");
        put(&cluster, object);
        changed(component(&app, "victoria-logs", "plan", "", upgrade).await);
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

    /// The Components page of a person whose only reads are those of the role it offers.
    async fn opened_with_the_offered_role(cluster: &MemoryCluster) -> (StatusCode, Value) {
        let app = app(cluster, false);
        grant_offered_role(cluster, &app, "components").await;
        send(&app, "GET", "/api/v1/cluster/capabilities", None).await
    }

    #[tokio::test]
    async fn the_offered_role_opens_the_components_page() {
        let (status, page) = opened_with_the_offered_role(&cluster()).await;
        assert_eq!(status, StatusCode::OK, "{page}");
    }

    #[tokio::test]
    async fn the_offered_role_reads_the_objects_of_installed_components() {
        let cluster = cluster();
        has_crd(&cluster, "clusters.postgresql.cnpg.io");
        cnpg_chart(&cluster, "cnpg", "cloudnative-pg");
        has_crd(&cluster, "vmsingles.operator.victoriametrics.com");
        cluster.update(|s| {
            s.served.extend([
                served(
                    "postgresql.cnpg.io",
                    "clusterimagecatalogs",
                    "ClusterImageCatalog",
                    false,
                ),
                ServedResource {
                    version: "v1beta1".to_owned(),
                    ..served("operator.victoriametrics.com", "vmrules", "VMRule", true)
                },
            ]);
        });
        put(&cluster, rules(Some("older")));

        let (status, page) = opened_with_the_offered_role(&cluster).await;
        assert_eq!(status, StatusCode::OK, "{page}");
        let installation = |component: &str| {
            page["items"]
                .as_array()
                .unwrap()
                .iter()
                .flat_map(|c| c["installations"].as_array().unwrap())
                .find(|i| i["component"] == component)
                .unwrap()
        };
        assert_eq!(
            installation("cloudnative-pg")["unstarted"],
            json!(["plugin-barman-cloud", "image-catalog"])
        );
        assert_eq!(installation("victoria-metrics")["outdated"], true);
    }

    #[tokio::test]
    async fn an_install_is_sent_with_its_catalog_id_when_its_last_step_is_written() {
        let cluster = cluster();
        let (used, seen) = recorder();
        let app = TestApi::new(&cluster)
            .signed_in(TOKEN)
            .with_catalog(Arc::new(Api::default()))
            .with_used(used)
            .router();
        call(&app, "apply", "install", &catalog_version()).await;
        call(&app, "apply", "install", &catalog_version()).await;
        assert_eq!(taken(&seen), Vec::<Feature>::new());
        chart_installed(&cluster);
        let (status, applied) = call(&app, "apply", "install", &catalog_version()).await;
        assert_eq!(status, StatusCode::OK, "{applied}");
        let installed = [Feature::ComponentInstalled("cert-manager".to_owned())];
        assert_eq!(taken(&seen), installed);
        call(&app, "apply", "install", &catalog_version()).await;
        call(&app, "apply", "remove", &catalog_version()).await;
        call(&app, "apply", "remove", &catalog_version()).await;
        assert_eq!(taken(&seen), installed);
    }

    #[tokio::test]
    async fn a_refused_last_step_is_not_sent() {
        let cluster = cluster();
        let (used, seen) = recorder();
        let app = TestApi::new(&cluster)
            .signed_in(TOKEN)
            .with_catalog(Arc::new(Api::default()))
            .with_used(used)
            .router();
        call(&app, "apply", "install", &catalog_version()).await;
        chart_installed(&cluster);
        cluster.update(|s| {
            s.forbidden_writes
                .insert("ClusterIssuer/letsencrypt".to_owned());
        });
        let (status, _) = call(&app, "apply", "install", &catalog_version()).await;
        assert_ne!(status, StatusCode::OK);
        assert_eq!(taken(&seen), Vec::<Feature>::new());
    }
}
