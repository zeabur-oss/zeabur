//! [`TestApi`]: the API over an in-memory cluster, with what a test changes from the defaults.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::http::StatusCode;
use axum::http::request::Parts;
use secrecy::SecretString;
use serde_json::{Value, json};
use zeabur_api::access::{ClusterAccess, Handoff, SingleCluster};
pub(crate) use zeabur_api::cluster::catalog::Fixture as FixtureCatalog;
use zeabur_api::images::Inspector;
use zeabur_api::resolve::Resolve;
use zeabur_api::sealing::PlanKey;
use zeabur_api::used::Used;
use zeabur_api::{Options, Settings};
use zeabur_core::problem::Problem;
use zeabur_kube::k8s_openapi::api::apps::v1::ReplicaSet;
use zeabur_kube::k8s_openapi::jiff::{SignedDuration, Timestamp};
use zeabur_kube::memory::{MemoryCluster, State};
use zeabur_kube::{Cluster, Identity};
use zeabur_telemetry::Feature;

use crate::common::{apply_body, send};

/// The `resume` the browser sends once the apply of `planned` stopped with `problem`; `earlier`
/// is that of `planned`, when it was itself of what was left.
pub(crate) fn resume_of(planned: &Value, problem: &Value, earlier: &[Value]) -> Vec<Value> {
    let applied = problem["applied"].as_array().map_or(&[][..], Vec::as_slice);
    let planned: Vec<Value> = planned["objects"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
        .map(|(index, o)| {
            let done = applied.get(index);
            json!({"target": o["target"], "deletes": o["write"]["type"] == "delete",
                "done": done.is_some(), "uid": done.map_or(&o["uid"], |a| &a["uid"])})
        })
        .collect();
    let before = earlier
        .iter()
        .filter(|o| !planned.iter().any(|p| p["target"] == o["target"]));
    before.cloned().chain(planned.clone()).collect()
}

/// The features a test's API reported.
pub(crate) type Seen = Arc<Mutex<Vec<Feature>>>;

/// A `used` callback and what it was given.
pub(crate) fn recorder() -> (Used, Seen) {
    let seen = Seen::default();
    let log = Arc::clone(&seen);
    (
        Arc::new(move |feature| log.lock().unwrap().push(feature)),
        seen,
    )
}

/// What `seen` holds once it has `count` features: an apply reports after its answer.
pub(crate) async fn sent(seen: &Seen, count: usize) -> Vec<Feature> {
    tokio::time::timeout(Duration::from_secs(10), async {
        while taken(seen).len() < count {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("{count} features were not sent: {:?}", taken(seen)));
    taken(seen)
}

/// What `seen` holds now.
pub(crate) fn taken(seen: &Seen) -> Vec<Feature> {
    seen.lock().unwrap().clone()
}

/// Plans and applies `changes` for `project`, both answered `200`; the plan that applied. Nothing
/// else writes to the in-memory cluster, so a plan refused as stale is a bug.
pub(crate) async fn planned_and_applied(app: &Router, project: &str, changes: Value) -> Value {
    let (status, planned) = send(
        app,
        "POST",
        &format!("/api/v1/projects/{project}/plan"),
        Some(&json!({"changes": changes})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{planned}");
    let (status, applied) = send(
        app,
        "POST",
        &format!("/api/v1/projects/{project}/apply"),
        Some(&apply_body(&changes, &planned)),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{applied}");
    planned
}

pub(crate) fn now() -> Timestamp {
    "2026-12-20T08:00:00Z".parse().unwrap()
}

pub(crate) fn fixed_app<C: Cluster + Clone + 'static>(cluster: &C) -> Router {
    crate::common::app_at(cluster, now)
}

/// Deletes web with its managed objects and reads the remaining rules.
pub(crate) async fn delete_web(cluster: &MemoryCluster, kind: &str) -> Vec<String> {
    let changes = json!([{"op": "delete", "name": "web", "owned": true,
        "resource": {"group": "apps", "version": "v1", "resource": "deployments"}}]);
    let deployments = || {
        cluster
            .inspect(|s| {
                s.objects["shop"]
                    .deployments
                    .iter()
                    .map(|d| d.metadata.name.clone().unwrap())
                    .collect::<Vec<_>>()
            })
            .unwrap()
    };
    let mut kept = deployments();
    assert!(kept.iter().any(|d| d == "web"));
    kept.retain(|d| d != "web");
    planned_and_applied(&crate::common::app(cluster), "shop", changes).await;
    assert_eq!(deployments(), kept);
    cluster
        .inspect(|s| {
            s.dynamic
                .iter()
                .filter(|o| o.types.as_ref().is_some_and(|t| t.kind == kind))
                .map(|o| o.metadata.name.clone().unwrap())
                .collect()
        })
        .unwrap()
}

/// The API over one cluster, as one person, with [`Options::local`] but for each `with_*`.
pub(crate) struct TestApi {
    cluster: Arc<dyn Cluster>,
    token: Option<&'static str>,
    options: Options,
}

impl TestApi {
    pub(crate) fn new<C: Cluster + Clone + 'static>(cluster: &C) -> Self {
        Self {
            cluster: Arc::new(cluster.clone()),
            token: None,
            options: Options {
                catalog: Some(Arc::new(FixtureCatalog::default())),
                ..Options::local()
            },
        }
    }

    /// As a person signed in to the in-cluster server, whose `token`, expiring ten minutes after
    /// the clock, is handed to tools pods.
    pub(crate) const fn signed_in(mut self, token: &'static str) -> Self {
        self.token = Some(token);
        self
    }

    pub(crate) fn with_settings(mut self, settings: Settings) -> Self {
        self.options.settings = settings;
        self
    }

    pub(crate) fn with_clock(mut self, clock: fn() -> Timestamp) -> Self {
        self.options.clock = clock;
        self
    }

    /// Domains resolve to `answers` only.
    pub(crate) fn with_dns(self, answers: BTreeMap<String, Vec<String>>) -> Self {
        self.with_resolver(zeabur_api::resolve::Fixed(answers))
    }

    pub(crate) fn with_resolver(mut self, resolver: impl Resolve + 'static) -> Self {
        self.options.resolver = Arc::new(resolver);
        self
    }

    /// `zeabur` is the server's ServiceAccount.
    pub(crate) fn with_service_account<C: Cluster + Clone + 'static>(mut self, zeabur: &C) -> Self {
        self.options.service_account = Some(Arc::new(zeabur.clone()));
        self
    }

    pub(crate) fn with_store_http(
        mut self,
        http: Arc<dyn zeabur_api::history::ServiceHttp>,
    ) -> Self {
        self.options
            .settings
            .namespace
            .get_or_insert_with(|| "zeabur".to_owned());
        self.options
            .service_account
            .get_or_insert_with(|| Arc::new(MemoryCluster::new(State::default())));
        self.options.store_http = Some(zeabur_api::history::StoreHttp::with_transport(http));
        self
    }

    pub(crate) fn with_images(mut self, images: Inspector) -> Self {
        self.options.images = Some(Arc::new(images));
        self
    }

    /// Services' sites are asked with `sites`.
    pub(crate) fn with_sites(
        mut self,
        sites: Arc<dyn zeabur_api::services::response::Sites>,
    ) -> Self {
        self.options.sites = Some(sites);
        self
    }

    pub(crate) const fn with_terminal_idle(mut self, idle: Duration) -> Self {
        self.options.terminal_idle = idle;
        self
    }

    pub(crate) fn with_plan_key(mut self, key: PlanKey) -> Self {
        self.options.plan_key = Some(Arc::new(key));
        self
    }

    /// The issuer's page for sign-in methods is `url`.
    pub(crate) fn with_sign_in(mut self, url: Option<&str>) -> Self {
        self.options.sign_in = Arc::new(zeabur_api::account::Fixed(url.map(str::to_owned)));
        self
    }

    /// `used` receives each feature a successful write used.
    pub(crate) fn with_used(mut self, used: Used) -> Self {
        self.options.used = Some(used);
        self
    }

    /// What happens to each change of one Deployment goes to `changes`.
    pub(crate) fn with_changes(mut self, changes: zeabur_api::measure::Changes) -> Self {
        self.options.changes = Some(changes);
        self
    }

    pub(crate) fn with_catalog(
        mut self,
        fetch: Arc<dyn zeabur_api::cluster::catalog::Fetch>,
    ) -> Self {
        self.options.catalog = Some(fetch);
        self
    }

    /// The API runs on the person's computer, with this terminal.
    pub(crate) fn with_own_terminal(mut self, own: zeabur_api::own_terminal::OwnTerminal) -> Self {
        self.options.own_terminal = Some(own);
        self
    }

    pub(crate) fn router(self) -> Router {
        let access: Arc<dyn ClusterAccess> = match self.token {
            Some(token) => Arc::new(Signed {
                cluster: self.cluster,
                token,
                clock: self.options.clock,
            }),
            None => Arc::new(SingleCluster(self.cluster)),
        };
        zeabur_api::router_with(access, self.options)
    }
}

struct Signed {
    cluster: Arc<dyn Cluster>,
    token: &'static str,
    clock: fn() -> Timestamp,
}

impl ClusterAccess for Signed {
    fn for_request(&self, _parts: &Parts) -> Result<Arc<dyn Cluster>, Box<Problem>> {
        Ok(Arc::clone(&self.cluster))
    }

    fn handoff(&self, _parts: &Parts) -> Option<Handoff> {
        Some(Handoff {
            token: zeabur_kube::UserToken::new(SecretString::from(self.token)).unwrap(),
            expires_at: (self.clock)() + SignedDuration::from_mins(10),
        })
    }
}

/// The templates of [`FixtureCatalog`] Zeabur offers.
pub(crate) fn fixture_templates() -> zeabur_catalog::Catalog {
    zeabur_catalog::Catalog::new(&zeabur_catalog::api::fixture().unwrap()).0
}

/// Zeabur Catalog v0.7.0 with one component and no templates: Velero's file, that provides the
/// registry `host` with its CA in the `ca.crt` of the Secret `zot/zot-tls`.
pub(crate) struct RegistryCatalog {
    pub(crate) host: String,
}

impl zeabur_api::cluster::catalog::Fetch for RegistryCatalog {
    fn get(
        &self,
        url: String,
        _etag: Option<String>,
    ) -> futures_util::future::BoxFuture<'_, Result<zeabur_api::cluster::catalog::Fetched, String>>
    {
        Box::pin(async move {
            let bytes = if url.ends_with("/catalog.json") {
                let mut index: Value = serde_json::from_slice(
                    &zeabur_catalog::api::fixture_file("catalog.json").unwrap(),
                )
                .unwrap();
                index["components"]
                    .as_array_mut()
                    .unwrap()
                    .retain(|c| c["id"] == "velero");
                index["templates"] = serde_json::json!([]);
                serde_json::to_vec(&index).unwrap()
            } else {
                let mut file: Value = serde_json::from_slice(
                    &zeabur_catalog::api::fixture_file("components/velero.json").unwrap(),
                )
                .unwrap();
                file["declaration"]["provides"]["registry"] = serde_json::json!({
                    "host": self.host,
                    "caSecretRef": {"name": "zot-tls", "key": "ca.crt", "namespace": "zot"},
                });
                serde_json::to_vec(&file).unwrap()
            };
            Ok(zeabur_api::cluster::catalog::Fetched::Body { bytes, etag: None })
        })
    }
}

/// The Events that `cluster` holds as they were written.
pub(crate) fn node_events(cluster: &MemoryCluster) -> Vec<Value> {
    let objects = cluster.inspect(|s| serde_json::to_value(&s.dynamic).unwrap());
    let Some(Value::Array(objects)) = objects else {
        return Vec::new();
    };
    objects
        .into_iter()
        .filter(|object| object["kind"] == "Event")
        .collect()
}

/// ReplicaSet `name` of Deployment `deployment`, by metadata: its uid is `{name}-uid`, and the
/// Deployment's must be `{deployment}-uid`.
pub(crate) fn replica_set(deployment: &str, name: &str) -> ReplicaSet {
    serde_json::from_value(serde_json::json!({"metadata": {
        "name": name, "uid": format!("{name}-uid"),
        "ownerReferences": [{"apiVersion": "apps/v1", "kind": "Deployment",
            "name": deployment, "uid": format!("{deployment}-uid"), "controller": true}]}}))
    .unwrap()
}

/// The `ownerReferences` of a pod ReplicaSet `name` ([`replica_set`]) controls.
pub(crate) fn of_replica_set(name: &str) -> Value {
    serde_json::json!([{"apiVersion": "apps/v1", "kind": "ReplicaSet", "name": name,
        "uid": format!("{name}-uid"), "controller": true}])
}

/// Leaves the person of `cluster` only the reads of the `ClusterRole` that `page` offers.
pub(crate) async fn grant_offered_role(cluster: &MemoryCluster, app: &Router, page: &str) {
    let uri = format!("/api/v1/cluster/roles/{page}");
    let (status, role) = send(app, "GET", &uri, None).await;
    assert_eq!(status, StatusCode::OK, "{role}");
    let reads = role["rules"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|rule| {
            let words = |key: &str| {
                rule[key]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|word| word.as_str().unwrap().to_owned())
                    .collect::<Vec<_>>()
            };
            let suffix = match rule["group"].as_str().unwrap() {
                "" => String::new(),
                group => format!(".{group}"),
            };
            let resources = words("resources");
            words("verbs").into_iter().flat_map(move |verb| {
                resources
                    .iter()
                    .map(|resource| format!("{verb} {resource}{suffix}"))
                    .collect::<Vec<_>>()
            })
        })
        .collect();
    cluster.update(|s| s.granted_reads = Some(reads));
}

/// Every request that `answer` says was refused.
pub(crate) fn refused_requests(answer: &Value) -> Vec<&Value> {
    match answer {
        Value::Object(fields) => fields
            .iter()
            .flat_map(|(key, value)| {
                if key == "denied" && !value.is_null() {
                    vec![value]
                } else {
                    refused_requests(value)
                }
            })
            .collect(),
        Value::Array(items) => items.iter().flat_map(refused_requests).collect(),
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => Vec::new(),
    }
}

/// Projects, each with a Deployment `web` behind the Kubernetes Service
/// `storefront`, and a Deployment `worker` without one.
/// A cluster whose kube-apiserver knows the person, as every real one does.
pub(crate) fn alice() -> State {
    State {
        identity: Identity {
            username: "alice".to_owned(),
            ..Identity::default()
        },
        ..State::default()
    }
}

/// [`alice`], with the project `shop`.
pub(crate) fn alice_with_shop() -> State {
    State {
        namespaces: vec![project_since("shop", "2026-01-01T00:00:00Z")],
        ..alice()
    }
}

/// The Namespace of `project`, created at `since`.
pub(crate) fn project_since(
    project: &str,
    since: &str,
) -> zeabur_kube::k8s_openapi::api::core::v1::Namespace {
    serde_json::from_value(json!({"metadata": {"name": project, "creationTimestamp": since}}))
        .unwrap()
}

pub(crate) fn history_cluster(projects: &[&str]) -> MemoryCluster {
    use serde_json::from_value;
    use zeabur_kube::NamespaceObjects;
    let deployment = |project: &str, name: &str| {
        json!({
            "metadata": {"name": name, "namespace": project},
            "spec": {"selector": {"matchLabels": {"app": name}},
                "template": {"metadata": {"labels": {"app": name}},
                    "spec": {"containers": [{"name": "app", "image": "example/web:2"}]}}}
        })
    };
    let memory = MemoryCluster::new(alice());
    memory.update(|s| {
        for &project in projects {
            s.namespaces
                .push(project_since(project, "2026-01-01T00:00:00Z"));
            let service = json!({
                "metadata": {"name": "storefront", "namespace": project},
                "spec": {"selector": {"app": "web"}, "ports": [{"port": 80}]}
            });
            s.objects.insert(
                project.to_owned(),
                NamespaceObjects {
                    namespace: project.to_owned(),
                    deployments: ["web", "worker"]
                        .map(|name| from_value(deployment(project, name)).unwrap())
                        .to_vec(),
                    services: vec![from_value(service).unwrap()],
                    ..NamespaceObjects::default()
                },
            );
        }
    });
    memory
}
