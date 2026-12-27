//! The objects of projects that are older than the chart's `zeabur-project-*` and
//! `zeabur-system-hosts` policies, or than a namespace with a longer name, and that these policies
//! would refuse now.
//!
//! An admission policy looks only at writes, so an older object keeps running. The rules are those
//! of `templates/project-rules.yaml` and `templates/system-hosts.yaml`;
//! `scripts/e2e-project-rules.sh` sends one object to both, for each rule. The ports that an
//! administrator reserves in the chart's values are not known here.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::de::{DeserializeOwned, IgnoredAny, MapAccess, Visitor};
use serde::{Deserialize, Deserializer};
use zeabur_api::projects::writes::covers;
use zeabur_graph::controller_of;
use zeabur_kube::k8s_openapi::api::admissionregistration::v1::ValidatingAdmissionPolicyBinding;
use zeabur_kube::k8s_openapi::api::apps::v1::{DaemonSet, Deployment, StatefulSet};
use zeabur_kube::k8s_openapi::api::batch::v1::{CronJob, Job};
use zeabur_kube::k8s_openapi::api::core::v1::{
    Namespace, Pod, PodSpec, PodTemplateSpec, Secret, Service,
};
use zeabur_kube::k8s_openapi::api::networking::v1::{Ingress, IngressRule, IngressSpec};
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_kube::{
    Cluster, ClusterError, ClusterExt as _, ObjectTarget, ResourceRef, WriteBody, WriteRequest,
};

use super::{Check, Status, unread};

const NAME: &str = "project-rules";
/// Objects of one kind that are read. A cluster with more says so.
const LIMIT: usize = 5_000;
const HOSTS: &str = "zeabur-system-hosts";
const HOSTS_OF_HTTP_ROUTES: &str = "zeabur-system-hosts-httproutes";

/// A custom resource, with the fields of `S`.
#[derive(Deserialize)]
struct Custom<S> {
    metadata: ObjectMeta,
    spec: Option<S>,
}

/// A Secret without its values.
#[derive(Deserialize)]
struct SecretName {
    metadata: ObjectMeta,
    #[serde(default, rename = "type")]
    type_: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Named {
    name: String,
    kind: String,
    namespace: String,
}

impl Named {
    fn leaves(&self, namespace: &str) -> bool {
        self.name.contains('@') || !(self.namespace.is_empty() || self.namespace == namespace)
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Chain {
    middlewares: Vec<Named>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct ErrorPages {
    service: PageService,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct PageService {
    #[serde(flatten)]
    named: Named,
    middlewares: Option<IgnoredAny>,
    servers_transport: Option<IgnoredAny>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RateLimit {
    redis: Option<IgnoredAny>,
}

#[derive(Deserialize)]
struct Middleware {
    chain: Option<Chain>,
    errors: Option<ErrorPages>,
    #[serde(rename = "rateLimit")]
    rate_limit: Option<RateLimit>,
    /// The names of the other fields: each type of Middleware is a field.
    #[serde(flatten, deserialize_with = "keys")]
    other: BTreeSet<String>,
}

/// The keys of a map, without its values.
fn keys<'de, D: Deserializer<'de>>(deserializer: D) -> Result<BTreeSet<String>, D::Error> {
    struct Keys;
    impl<'de> Visitor<'de> for Keys {
        type Value = BTreeSet<String>;

        fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            formatter.write_str("a map")
        }

        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut found = BTreeSet::new();
            while let Some((key, IgnoredAny)) = map.next_entry()? {
                found.insert(key);
            }
            Ok(found)
        }
    }
    deserializer.deserialize_map(Keys)
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Route {
    hostnames: Vec<String>,
    rules: Vec<RouteRule>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct RouteRule {
    matches: Vec<RouteMatch>,
    backend_refs: Vec<Backend>,
    filters: Vec<Filter>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct RouteMatch {
    path: Text,
    headers: Vec<Text>,
    query_params: Vec<Text>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Text {
    name: String,
    value: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Backend {
    name: String,
    kind: String,
    filters: Vec<Filter>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Filter {
    request_mirror: Option<Mirror>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Mirror {
    backend_ref: Named,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct StoreUser {
    seaweed_ref: Named,
    cluster_ref: Named,
}

/// The types of Middleware that change only the request or the answer, as in the policy.
const MIDDLEWARES: [&str; 21] = [
    "addPrefix",
    "basicAuth",
    "buffering",
    "circuitBreaker",
    "compress",
    "contentType",
    "digestAuth",
    "encodedCharacters",
    "grpcWeb",
    "headers",
    "inFlightReq",
    "ipAllowList",
    "ipWhiteList",
    "passTLSClientCert",
    "redirectRegex",
    "redirectScheme",
    "replacePath",
    "replacePathRegex",
    "retry",
    "stripPrefix",
    "stripPrefixRegex",
];

/// The annotations in which Traefik takes names of its objects.
const TRAEFIK_NAMES: [&str; 4] = [
    "traefik.ingress.kubernetes.io/router.middlewares",
    "traefik.ingress.kubernetes.io/router.tls.options",
    "traefik.ingress.kubernetes.io/service.serverstransport",
    "traefik.ingress.kubernetes.io/service.middlewares",
];

/// The ports that a server of a cluster uses itself, as in the policy.
const fn is_server_port(port: i32) -> bool {
    matches!(
        port,
        22 | 2379..=2381 | 6443 | 6444 | 8472 | 9345 | 51820 | 51821 | 10248..=10260
    )
}

fn annotations(metadata: &ObjectMeta) -> impl Iterator<Item = (String, &str)> {
    metadata
        .annotations
        .iter()
        .flatten()
        .map(|(key, value)| (key.to_ascii_lowercase(), value.as_str()))
}

fn list(value: &str) -> impl Iterator<Item = &str> {
    value.split(',').map(str::trim)
}

/// Whether an annotation of Traefik names an object outside `namespace`.
fn names_another(value: &str, namespace: &str) -> bool {
    let own = format!("{namespace}-");
    list(value).any(|name| {
        !(matches!(name, "" | "default")
            || name.starts_with(&own) && name.ends_with("@kubernetescrd"))
    })
}

/// A name as Traefik writes it: a dot and several dashes become one dash.
fn flat(name: &str) -> String {
    let parts: Vec<_> = name.split(['.', '-']).filter(|p| !p.is_empty()).collect();
    parts.join("-")
}

/// The namespaces whose name goes on from a project's, by that project. Traefik names an object
/// `<namespace>-<name>`, so an object of the project can read like one of theirs.
struct Longer(BTreeMap<String, Vec<String>>);

impl Longer {
    fn new(projects: &BTreeSet<String>, namespaces: &[String]) -> Self {
        let of = |project: &String| {
            let own = format!("{}-", flat(project));
            let longer = namespaces
                .iter()
                .filter(|other| *other != project && format!("{}-", flat(other)).starts_with(&own));
            (project.clone(), longer.cloned().collect())
        };
        Self(projects.iter().map(of).collect())
    }

    /// The other namespace that `joined`, a name with its namespace in front, reads like.
    fn read_as(&self, project: &str, joined: &str) -> Option<&String> {
        let joined = flat(joined);
        let mut longer = self.0.get(project)?.iter();
        longer.find(|other| joined.starts_with(&format!("{}-", flat(other))))
    }

    fn of_annotations(&self, metadata: &ObjectMeta, project: &str) -> Vec<String> {
        annotations(metadata)
            .filter(|(key, _)| TRAEFIK_NAMES.contains(&key.as_str()))
            .filter_map(|(key, value)| {
                let name = |name: &str| name.split('@').next().unwrap_or_default().to_owned();
                let other = list(value).find_map(|n| self.read_as(project, &name(n)))?;
                Some(format!(
                    "has the annotation {key}, which names an object like one of the namespace \
                     {other}"
                ))
            })
            .collect()
    }

    fn of_middleware(&self, metadata: &ObjectMeta, project: &str) -> Option<String> {
        let name = metadata.name.as_deref()?;
        let other = self.read_as(project, &format!("{project}-{name}"))?;
        Some(format!(
            "has a name that reads like one of the namespace {other}"
        ))
    }

    /// `backends` are the names of Services, each with the name of its port if that has one.
    fn of_backends<'a>(
        &self,
        backends: impl Iterator<Item = (&'a str, Option<&'a str>)>,
        project: &str,
    ) -> Vec<String> {
        let found: BTreeSet<_> = backends
            .filter_map(|(name, port)| {
                // The last word of the port's name is never part of the Service's.
                let port = port.and_then(|port| port.rsplit_once('-'));
                let port = port.map_or_else(String::new, |(start, _)| format!("-{start}"));
                let other = self.read_as(project, &format!("{project}-{name}{port}"))?;
                Some(format!(
                    "leads to the Service {name}, whose name reads like one of the namespace \
                     {other}"
                ))
            })
            .collect();
        found.into_iter().collect()
    }
}

fn backends_of_ingress(ingress: &Ingress) -> impl Iterator<Item = (&str, Option<&str>)> {
    let rules = ingress.spec.iter().flat_map(|s| s.rules.iter().flatten());
    rules
        .filter_map(|r| r.http.as_ref())
        .flat_map(|http| &http.paths)
        .filter_map(|p| p.backend.service.as_ref())
        .map(|s| {
            let port = s.port.as_ref().and_then(|p| p.name.as_deref());
            (s.name.as_str(), port)
        })
}

fn backends_of_route(route: &Route) -> impl Iterator<Item = (&str, Option<&str>)> {
    route.rules.iter().flat_map(|rule| {
        let mirrors = rule
            .filters
            .iter()
            .filter_map(|f| f.request_mirror.as_ref());
        let mirrors = mirrors.map(|m| m.backend_ref.name.as_str());
        let backends = rule.backend_refs.iter().map(|b| b.name.as_str());
        backends.chain(mirrors).map(|name| (name, None))
    })
}

fn of_service(service: &Service, namespace: &str) -> Vec<String> {
    let Some(spec) = &service.spec else {
        return Vec::new();
    };
    let mut found = Vec::new();
    if spec.external_ips.iter().flatten().next().is_some() {
        found.push("has externalIPs".to_owned());
    }
    if spec.type_.as_deref() == Some("LoadBalancer") {
        let ports = spec.ports.iter().flatten().map(|port| port.port);
        found.extend(
            ports
                .filter(|port| is_server_port(*port))
                .map(|port| format!("opens port {port} of the servers")),
        );
    }
    for (key, value) in annotations(&service.metadata) {
        let outside = matches!(
            key.as_str(),
            "traefik.ingress.kubernetes.io/service.serverstransport"
                | "traefik.ingress.kubernetes.io/service.middlewares"
        ) && names_another(value, namespace);
        if outside || key.starts_with("svccontroller.k3s.cattle.io/") {
            found.push(format!("has the annotation {key}"));
        }
    }
    found
}

fn of_middleware(middleware: &Middleware, namespace: &str) -> Vec<String> {
    let mut found: Vec<String> = middleware
        .other
        .iter()
        .filter(|kind| !MIDDLEWARES.contains(&kind.as_str()))
        .map(|kind| format!("is of the type {kind}"))
        .collect();
    if middleware
        .rate_limit
        .as_ref()
        .is_some_and(|r| r.redis.is_some())
    {
        found.push("counts in Redis".to_owned());
    }
    let mut chain = middleware.chain.iter().flat_map(|c| &c.middlewares);
    if chain.any(|name| name.leaves(namespace)) {
        found.push("names an object of another namespace".to_owned());
    }
    if middleware.errors.as_ref().is_some_and(|pages| {
        let service = &pages.service;
        service.named.leaves(namespace)
            || !is_service(&service.named.kind)
            || service.middlewares.is_some()
            || service.servers_transport.is_some()
    }) {
        found.push("takes error pages from more than a Service of its namespace".to_owned());
    }
    found
}

/// Whether the kind of a reference is a Service, which an absent kind means too.
fn is_service(kind: &str) -> bool {
    matches!(kind, "" | "Service")
}

fn of_ingress(ingress: &Ingress, namespace: &str) -> Vec<String> {
    annotations(&ingress.metadata)
        .filter(|(key, value)| {
            matches!(
                key.as_str(),
                "traefik.ingress.kubernetes.io/router.middlewares"
                    | "traefik.ingress.kubernetes.io/router.tls.options"
            ) && names_another(value, namespace)
        })
        .map(|(key, _)| format!("has the annotation {key}, which names another namespace"))
        .collect()
}

fn of_route(route: &Route) -> Option<String> {
    let mirrors = |filters: &[Filter]| {
        filters
            .iter()
            .filter_map(|f| f.request_mirror.as_ref())
            .any(|m| !is_service(&m.backend_ref.kind))
    };
    let leads = route.rules.iter().any(|rule| {
        mirrors(&rule.filters)
            || rule
                .backend_refs
                .iter()
                .any(|b| !is_service(&b.kind) || mirrors(&b.filters))
    });
    leads.then(|| "leads to an object that is no Service".to_owned())
}

/// Traefik writes a path into its rule between these.
fn has_quote(text: &str) -> bool {
    text.contains(['`', '"'])
}

const QUOTED: &str = "has a backtick or a quote in what it matches";
const EVERY_DOMAIN: &str = "takes requests of every domain";

/// What `zeabur-system-hosts` asks of an Ingress besides its domains.
fn matches_of_ingress(ingress: &Ingress) -> Vec<String> {
    let rules = || {
        let spec = ingress.spec.iter();
        spec.flat_map(|s| s.rules.iter().flatten())
    };
    let default = ingress
        .spec
        .as_ref()
        .is_some_and(|s| s.default_backend.is_some());
    let mut found = Vec::new();
    if default || rules().any(|r| r.host.as_deref().unwrap_or_default().is_empty()) {
        found.push(EVERY_DOMAIN.to_owned());
    }
    let mut paths = rules()
        .filter_map(|r| r.http.as_ref())
        .flat_map(|http| &http.paths)
        .filter_map(|p| p.path.as_deref());
    if paths.any(has_quote) {
        found.push(QUOTED.to_owned());
    }
    found.extend(
        annotations(&ingress.metadata)
            .filter(|(key, value)| {
                key == "traefik.ingress.kubernetes.io/router.pathmatcher"
                    && !matches!(*value, "Path" | "PathPrefix" | "PathRegexp")
            })
            .map(|(key, _)| format!("has another matcher in the annotation {key}")),
    );
    found
}

/// What `zeabur-system-hosts` asks of an HTTPRoute besides its domains.
fn matches_of_route(route: &Route) -> Vec<String> {
    let mut found = Vec::new();
    if route.hostnames.is_empty() {
        found.push(EVERY_DOMAIN.to_owned());
    }
    let quoted = route.rules.iter().flat_map(|r| &r.matches).any(|m| {
        has_quote(&m.path.value)
            || m.headers.iter().any(|h| has_quote(&h.value))
            || m.query_params
                .iter()
                .any(|q| has_quote(&q.name) || has_quote(&q.value))
    });
    if quoted {
        found.push(QUOTED.to_owned());
    }
    found
}

fn of_pods(spec: Option<&PodSpec>) -> Vec<String> {
    spec.and_then(|spec| spec.priority_class_name.as_deref())
        .filter(|class| class.starts_with("system-"))
        .map(|class| format!("has the priority class {class}"))
        .into_iter()
        .collect()
}

fn of_store_user(user: &StoreUser, namespace: &str) -> Vec<String> {
    [&user.seaweed_ref, &user.cluster_ref]
        .into_iter()
        .any(|store| store.leaves(namespace))
        .then(|| "uses an object store of another namespace".to_owned())
        .into_iter()
        .collect()
}

/// The domains that `ingress` serves: those that `zeabur-system-hosts` keeps for its namespace.
fn served(ingress: &Ingress) -> Vec<String> {
    let spec: Option<&IngressSpec> = ingress.spec.as_ref();
    let rules = spec
        .iter()
        .flat_map(|s| s.rules.iter().flatten())
        .filter_map(|r| r.host.clone());
    let tls = spec
        .iter()
        .flat_map(|s| s.tls.iter().flatten())
        .flat_map(|t| t.hosts.iter().flatten().cloned());
    rules.chain(tls).collect()
}

/// The domains that `ingress` serves or asks cert-manager a certificate for.
fn domains(ingress: &Ingress) -> Vec<String> {
    let mut found = served(ingress);
    let asked = annotations(&ingress.metadata)
        .filter(|(key, _)| {
            matches!(
                key.as_str(),
                "cert-manager.io/alt-names" | "cert-manager.io/common-name"
            )
        })
        .flat_map(|(_, value)| list(value).map(|h| h.trim_matches('"').to_ascii_lowercase()));
    found.extend(asked);
    found
}

/// The first of `names` that is a domain of the system or a wildcard over one.
fn system_domain<'a>(names: &'a [String], system: &BTreeSet<String>) -> Option<&'a String> {
    names.iter().find(|name| {
        system.contains(*name)
            || name
                .strip_prefix('*')
                .is_some_and(|parent| system.iter().any(|domain| domain.ends_with(parent)))
    })
}

/// The reads of one run.
struct Reader<'a> {
    cluster: &'a dyn Cluster,
    /// The labelled projects.
    projects: BTreeSet<String>,
    check: Check,
}

impl Reader<'_> {
    /// Adds what `rule` finds in each object of `resource` in a project. A kind that the cluster
    /// does not serve has none.
    async fn look<T: DeserializeOwned>(
        &mut self,
        resource: &ResourceRef,
        rule: impl Fn(&T, &str) -> Vec<String> + Send + Sync,
        metadata: impl Fn(&T) -> &ObjectMeta + Send + Sync,
    ) {
        let projects = &self.projects;
        let read = self
            .cluster
            .list_reduced(resource, None, LIMIT, |object: T| {
                let of = metadata(&object);
                let (Some(namespace), Some(name)) = (&of.namespace, &of.name) else {
                    return Vec::new();
                };
                if !projects.contains(namespace) {
                    return Vec::new();
                }
                rule(&object, namespace)
                    .into_iter()
                    .map(|found| format!("{} {namespace}/{name} {found}", resource.kind))
                    .collect()
            })
            .await;
        match read {
            Ok(None) => {}
            Ok(Some(read)) => {
                if read.items.iter().any(|found| !found.is_empty()) {
                    self.check.raise(Status::Warning);
                }
                self.check.findings.extend(read.items.into_iter().flatten());
                if read.truncated {
                    self.check.findings.push(format!(
                        "only the first {LIMIT} objects of the kind {} were read",
                        resource.kind
                    ));
                }
            }
            Err(error) => self.missed(resource, error),
        }
    }

    fn missed(&mut self, resource: &ResourceRef, error: ClusterError) {
        let what = format!("the objects of the kind {}", resource.kind);
        let missed = unread(NAME, error, &what, resource.listed_in(None));
        if missed.status.weight() >= self.check.status.weight() {
            self.check.status = missed.status;
        }
        self.check.findings.extend(missed.findings);
    }

    /// Names each TLS Secret of a project whose certificate is for a domain of the system.
    async fn certificates(&mut self, system: &BTreeSet<String>) {
        let secrets = ResourceRef::of::<Secret>();
        let read = self.cluster.list_raw(&secrets, None).await;
        let read = match read.and_then(|list| list.typed::<SecretName>()) {
            Ok(read) => read,
            Err(error) => return self.missed(&secrets, error),
        };
        let names: Vec<_> = read
            .into_iter()
            .filter(|secret| secret.type_ == "kubernetes.io/tls")
            .filter_map(|secret| Some((secret.metadata.namespace?, secret.metadata.name?)))
            .filter(|(namespace, _)| self.projects.contains(namespace))
            .collect();
        for (namespace, name) in names {
            let values = match self.cluster.reveal_secret(&namespace, &name).await {
                Ok(values) => values,
                Err(error) if error.is_not_found() => continue,
                Err(error) => return self.missed(&secrets, error),
            };
            let Some(pem) = values.get("tls.crt") else {
                continue;
            };
            if let Some(domain) = system.iter().find(|domain| covers(pem, domain)) {
                self.check.raise(Status::Warning);
                self.check.findings.push(format!(
                    "Secret {namespace}/{name} has a certificate for {domain}, a domain of \
                     Zeabur's own services"
                ));
            }
        }
    }

    async fn routes(&mut self, hosts: &Hosts, longer: &Longer) {
        self.look(
            &ResourceRef::of::<Ingress>(),
            |ingress: &Ingress, namespace| {
                let mut found = of_ingress(ingress, namespace);
                found.extend(longer.of_annotations(&ingress.metadata, namespace));
                found.extend(longer.of_backends(backends_of_ingress(ingress), namespace));
                if hosts.checked {
                    found.extend(matches_of_ingress(ingress));
                }
                found.extend(hosts.taken(&domains(ingress)));
                found
            },
            |i| &i.metadata,
        )
        .await;
        self.look_at_spec(&http_routes(), |route: &Route, namespace| {
            let mut found: Vec<String> = of_route(route).into_iter().collect();
            found.extend(longer.of_backends(backends_of_route(route), namespace));
            if hosts.checked {
                found.extend(matches_of_route(route));
            }
            found.extend(hosts.taken(&route.hostnames));
            found
        })
        .await;
    }

    /// Asks for a route of a project with each domain of the system, as a dry run. kube-apiserver
    /// stops reading a policy's parameters when the policy goes, and does not start again when it
    /// comes back, so a policy that is there can miss a newer domain.
    async fn held(&mut self, system: &BTreeSet<String>) {
        let Some(project) = self.projects.first() else {
            return;
        };
        for domain in system {
            let name = "zeaburctl-doctor".to_owned();
            let ingress = Ingress {
                metadata: ObjectMeta {
                    name: Some(name.clone()),
                    namespace: Some(project.clone()),
                    ..ObjectMeta::default()
                },
                spec: Some(IngressSpec {
                    rules: Some(vec![IngressRule {
                        host: Some(domain.clone()),
                        http: None,
                    }]),
                    ..IngressSpec::default()
                }),
                status: None,
            };
            let Ok(body) = serde_json::to_value(&ingress) else {
                continue;
            };
            let request = WriteRequest {
                target: ObjectTarget {
                    api_version: "networking.k8s.io/v1".to_owned(),
                    kind: "Ingress".to_owned(),
                    plural: "ingresses".to_owned(),
                    namespace: project.clone(),
                    name,
                },
                body: WriteBody::Create(body),
                dry_run: true,
            };
            // Any refusal is fine: the policy's, or that this person may not create a route. A
            // warning is the policy's too, when an administrator chose that.
            let answer = self.cluster.write(&request).await;
            if answer.is_ok_and(|written| written.warnings.is_empty()) {
                self.check.raise(Status::Critical);
                self.check.findings.push(format!(
                    "a project can use {domain}, a domain of Zeabur's own services: kube-apiserver \
                     works with an old list of them"
                ));
                self.check
                    .add_fix("restart kube-apiserver on each control plane server");
                return;
            }
        }
    }

    async fn custom_resources(&mut self, longer: &Longer) {
        for group in ["traefik.io", "traefik.containo.us"] {
            let middlewares = ResourceRef::new(group, "v1alpha1", "middlewares", "Middleware");
            self.look_at_spec(&middlewares, of_middleware).await;
            self.look(
                &middlewares,
                |object: &Custom<IgnoredAny>, namespace| {
                    let found = longer.of_middleware(&object.metadata, namespace);
                    found.into_iter().collect()
                },
                |object| &object.metadata,
            )
            .await;
        }
        for (resource, kind) in [
            ("buckets", "Bucket"),
            ("s3credentials", "S3Credentials"),
            ("s3identities", "S3Identity"),
            ("s3policies", "S3Policy"),
            ("s3policybindings", "S3PolicyBinding"),
        ] {
            let users = ResourceRef::new("seaweed.seaweedfs.com", "v1", resource, kind);
            self.look_at_spec(&users, of_store_user).await;
        }
    }

    async fn look_at_spec<S: DeserializeOwned>(
        &mut self,
        resource: &ResourceRef,
        rule: impl Fn(&S, &str) -> Vec<String> + Send + Sync,
    ) {
        self.look(
            resource,
            |object: &Custom<S>, namespace| {
                let spec = object.spec.as_ref();
                spec.map_or_else(Vec::new, |spec| rule(spec, namespace))
            },
            |object| &object.metadata,
        )
        .await;
    }

    async fn workloads(&mut self) {
        self.pods_of(|d: &Deployment| template(d.spec.as_ref().map(|s| &s.template)))
            .await;
        self.pods_of(|s: &StatefulSet| template(s.spec.as_ref().map(|s| &s.template)))
            .await;
        self.pods_of(|d: &DaemonSet| template(d.spec.as_ref().map(|s| &s.template)))
            .await;
        self.pods_of(|j: &Job| template(j.spec.as_ref().map(|s| &s.template)))
            .await;
        self.pods_of(|c: &CronJob| {
            let job = c.spec.as_ref()?.job_template.spec.as_ref()?;
            template(Some(&job.template))
        })
        .await;
        self.pods_of(|p: &Pod| {
            // A pod of a workload is named by its workload; one of an operator is not.
            let of_workload = controller_of(&p.metadata).is_some_and(|owner| {
                matches!(
                    owner.kind.as_str(),
                    "ReplicaSet" | "StatefulSet" | "DaemonSet" | "Job"
                )
            });
            p.spec.as_ref().filter(|_| !of_workload)
        })
        .await;
    }

    async fn pods_of<K>(&mut self, spec: impl Fn(&K) -> Option<&PodSpec> + Send + Sync)
    where
        K: zeabur_kube::k8s_openapi::Metadata<Ty = ObjectMeta>
            + zeabur_kube::k8s_openapi::Resource
            + DeserializeOwned,
    {
        let resource = ResourceRef::of::<K>();
        self.look(
            &resource,
            |object: &K, _| of_pods(spec(object)),
            K::metadata,
        )
        .await;
    }
}

/// What `zeabur-system-hosts` keeps for the system.
struct Hosts {
    /// Whether the policy is there. Without it, a route may take any domain.
    checked: bool,
    system: BTreeSet<String>,
}

impl Hosts {
    fn taken(&self, names: &[String]) -> Option<String> {
        system_domain(names, &self.system)
            .map(|name| format!("names {name}, a domain of Zeabur's own services"))
    }
}

fn template(template: Option<&PodTemplateSpec>) -> Option<&PodSpec> {
    template?.spec.as_ref()
}

/// The routes that a policy takes the domains of the system from: one kind in one namespace.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Source {
    Ingresses(String),
    HttpRoutes(String),
}

/// Where the policies take the domains of the system from, by their bindings; `None` when no policy
/// of the chart is there.
async fn sources(cluster: &dyn Cluster) -> Result<Option<BTreeSet<Source>>, ClusterError> {
    let bindings = cluster
        .list::<ValidatingAdmissionPolicyBinding>(None)
        .await?;
    let policies = || {
        bindings.iter().filter_map(|binding| {
            let spec = binding.spec.as_ref()?;
            Some((spec.policy_name.as_deref()?, spec))
        })
    };
    let installed = policies().any(|(policy, _)| {
        policy.starts_with("zeabur-project-") && policy != "zeabur-project-namespace"
    });
    Ok(installed.then(|| {
        policies()
            .filter_map(|(policy, spec)| {
                let namespace = || spec.param_ref.as_ref()?.namespace.clone();
                match policy {
                    HOSTS => namespace().map(Source::Ingresses),
                    HOSTS_OF_HTTP_ROUTES => namespace().map(Source::HttpRoutes),
                    _ => None,
                }
            })
            .collect()
    }))
}

/// The domains of the routes in `sources`.
async fn system_domains(
    cluster: &dyn Cluster,
    sources: &BTreeSet<Source>,
) -> Result<BTreeSet<String>, ClusterError> {
    let mut found = BTreeSet::new();
    for source in sources {
        match source {
            Source::Ingresses(namespace) => {
                let ingresses = cluster.list::<Ingress>(Some(namespace)).await?;
                found.extend(ingresses.iter().flat_map(served));
            }
            Source::HttpRoutes(namespace) => {
                let routes = cluster
                    .list_reduced(
                        &http_routes(),
                        Some(namespace),
                        LIMIT,
                        |r: Custom<Route>| r.spec.unwrap_or_default().hostnames,
                    )
                    .await?;
                found.extend(routes.unwrap_or_default().items.into_iter().flatten());
            }
        }
    }
    Ok(found)
}

fn http_routes() -> ResourceRef {
    ResourceRef::new("gateway.networking.k8s.io", "v1", "httproutes", "HTTPRoute")
}

/// The check `project-rules`.
pub(super) async fn project_rules(cluster: &dyn Cluster) -> Check {
    let bindings = ResourceRef::of::<ValidatingAdmissionPolicyBinding>().listed_in(None);
    let system = match sources(cluster).await {
        Ok(Some(system)) => system,
        Ok(None) => {
            let mut check = Check::new(NAME);
            check.status = Status::Skipped;
            check
                .findings
                .push("skipped: the chart's policies for projects are not installed".to_owned());
            return check;
        }
        Err(error) => return unread(NAME, error, "the admission policies", bindings),
    };
    let namespaces = match cluster.list::<Namespace>(None).await {
        Ok(namespaces) => namespaces,
        Err(error) => {
            let read = ResourceRef::of::<Namespace>().listed_in(None);
            return unread(NAME, error, "the namespaces", read);
        }
    };
    let is_project = |n: &&Namespace| {
        let labels = n.metadata.labels.as_ref();
        labels.is_some_and(|labels| labels.contains_key("zeabur.com/project"))
    };
    let name = |n: &Namespace| n.metadata.name.clone();
    let projects = namespaces
        .iter()
        .filter(is_project)
        .filter_map(name)
        .collect();
    let names: Vec<_> = namespaces.iter().filter_map(name).collect();
    let longer = Longer::new(&projects, &names);
    let mut reader = Reader {
        cluster,
        projects,
        check: Check::new(NAME),
    };
    let domains_of_system = match system_domains(cluster, &system).await {
        Ok(found) => found,
        Err(error) => {
            reader.missed(&ResourceRef::of::<Ingress>(), error);
            BTreeSet::new()
        }
    };
    let hosts = Hosts {
        checked: !system.is_empty(),
        system: domains_of_system,
    };
    reader
        .look(
            &ResourceRef::of::<Service>(),
            |service, namespace| {
                let mut found = of_service(service, namespace);
                found.extend(longer.of_annotations(&service.metadata, namespace));
                found
            },
            |s| &s.metadata,
        )
        .await;
    reader.routes(&hosts, &longer).await;
    reader.certificates(&hosts.system).await;
    reader.custom_resources(&longer).await;
    reader.workloads().await;

    if reader.check.status == Status::Warning {
        reader.check.add_fix(
            "these objects still run, but a member could not create them now. Change each one, or \
             leave it if an administrator made it on purpose",
        );
    }
    reader.held(&hosts.system).await;
    reader.check
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};
    use zeabur_kube::ServedResource;
    use zeabur_kube::memory::{MemoryCluster, State};

    use super::*;

    fn binding(name: &str, policy: &str, namespace: Option<&str>) -> Value {
        json!({
            "apiVersion": "admissionregistration.k8s.io/v1",
            "kind": "ValidatingAdmissionPolicyBinding",
            "metadata": {"name": name},
            "spec": {"policyName": policy, "validationActions": ["Deny"],
                     "paramRef": namespace.map(|n| json!({"namespace": n}))},
        })
    }

    fn object(api: &str, kind: &str, namespace: &str, spec: &Value) -> Value {
        json!({"apiVersion": api, "kind": kind,
               "metadata": {"name": "x", "namespace": namespace}, "spec": spec})
    }

    fn noted(mut object: Value, key: &str, value: &str) -> Value {
        object["metadata"]["annotations"] = json!({ key: value });
        object
    }

    fn owned(mut object: Value, kind: &str) -> Value {
        object["metadata"]["ownerReferences"] = json!([{"apiVersion": "example.com/v1",
            "kind": kind, "name": "x", "uid": "1", "controller": true}]);
        object
    }

    /// The answer of `zeabur-system-hosts`.
    fn refusal() -> zeabur_core::problem::Status {
        serde_json::from_value(
            json!({"status": "Failure", "code": 422, "reason": "Invalid",
            "message": "ValidatingAdmissionPolicy 'zeabur-system-hosts' denied request"}),
        )
        .unwrap()
    }

    /// A cluster with the chart's policies, the project `shop`, the namespaces `ops` and `shop-b`
    /// that are no projects and the sign-in page at `login.example.com`.
    fn cluster(objects: Vec<Value>) -> MemoryCluster {
        let served = |group, version, resource, kind, namespaced| {
            ServedResource::readable(group, version, resource, kind, namespaced)
        };
        let page = object(
            "networking.k8s.io/v1",
            "Ingress",
            "zeabur-identity",
            &json!({"rules": [{"host": "login.example.com"}, {"host": "shop.example.test"}]}),
        );
        let named = [
            binding("zeabur-project-services", "zeabur-project-services", None),
            binding("hosts", "zeabur-system-hosts", Some("zeabur-identity")),
            page,
        ];
        MemoryCluster::new(State {
            namespaces: [
                json!({"metadata": {"name": "shop", "labels": {"zeabur.com/project": "true"}}}),
                json!({"metadata": {"name": "ops"}}),
                json!({"metadata": {"name": "shop-b"}}),
            ]
            .map(|n| serde_json::from_value(n).unwrap())
            .into(),
            served: vec![
                served(
                    "admissionregistration.k8s.io",
                    "v1",
                    "validatingadmissionpolicybindings",
                    "ValidatingAdmissionPolicyBinding",
                    false,
                ),
                served("", "v1", "services", "Service", true),
                served("", "v1", "pods", "Pod", true),
                served("apps", "v1", "deployments", "Deployment", true),
                served("apps", "v1", "statefulsets", "StatefulSet", true),
                served("apps", "v1", "daemonsets", "DaemonSet", true),
                served("batch", "v1", "jobs", "Job", true),
                served("batch", "v1", "cronjobs", "CronJob", true),
                served("networking.k8s.io", "v1", "ingresses", "Ingress", true),
                served(
                    "gateway.networking.k8s.io",
                    "v1",
                    "httproutes",
                    "HTTPRoute",
                    true,
                ),
                served("", "v1", "secrets", "Secret", true),
                served("traefik.io", "v1alpha1", "middlewares", "Middleware", true),
                served("seaweed.seaweedfs.com", "v1", "buckets", "Bucket", true),
            ],
            dynamic: named
                .into_iter()
                .chain(objects)
                .map(|o| serde_json::from_value(o).unwrap())
                .collect(),
            create_refusals: [("Ingress".to_owned(), refusal())].into(),
            ..State::default()
        })
    }

    fn cases() -> Vec<(Value, &'static str)> {
        let cases = route_cases().into_iter().chain(other_cases());
        cases.chain(name_cases()).collect()
    }

    /// Objects of `shop` with a name that Traefik reads like one of `shop-b`.
    fn name_cases() -> Vec<(Value, &'static str)> {
        let mut middleware = object("traefik.io/v1alpha1", "Middleware", "shop", &json!({}));
        middleware["metadata"]["name"] = json!("b.x");
        let ingress = |service: Value| {
            object(
                "networking.k8s.io/v1",
                "Ingress",
                "shop",
                &json!({"rules": [{"host": "www.example.com", "http": {"paths": [
                    {"pathType": "Prefix", "backend": {"service": service}}]}}]}),
            )
        };
        let annotation = "traefik.ingress.kubernetes.io/service.serverstransport";
        vec![
            (
                middleware,
                "Middleware shop/b.x has a name that reads like one of the namespace shop-b",
            ),
            (
                noted(
                    object("v1", "Service", "shop", &json!({})),
                    annotation,
                    "shop-b-x@kubernetescrd",
                ),
                "Service shop/x has the annotation \
                 traefik.ingress.kubernetes.io/service.serverstransport, which names an object like \
                 one of the namespace shop-b",
            ),
            (
                ingress(json!({"name": "b-web", "port": {"number": 80}})),
                "Ingress shop/x leads to the Service b-web, whose name reads like one of the \
                 namespace shop-b",
            ),
            (
                ingress(json!({"name": "b", "port": {"name": "web-x"}})),
                "Ingress shop/x leads to the Service b, whose name reads like one of the namespace \
                 shop-b",
            ),
            (
                object(
                    "gateway.networking.k8s.io/v1",
                    "HTTPRoute",
                    "shop",
                    &json!({"hostnames": ["www.example.com"],
                        "rules": [{"backendRefs": [{"name": "b-web"}]}]}),
                ),
                "HTTPRoute shop/x leads to the Service b-web, whose name reads like one of the \
                 namespace shop-b",
            ),
        ]
    }

    fn route_cases() -> Vec<(Value, &'static str)> {
        let ingress = |host: &str| {
            object(
                "networking.k8s.io/v1",
                "Ingress",
                "shop",
                &json!({"rules": [{"host": host}]}),
            )
        };
        vec![
            (
                noted(
                    ingress("www.example.com"),
                    "traefik.ingress.kubernetes.io/router.Middlewares",
                    "shop-a@kubernetescrd,ops-a@kubernetescrd",
                ),
                "Ingress shop/x has the annotation traefik.ingress.kubernetes.io/router.middlewares, \
                 which names another namespace",
            ),
            (
                noted(
                    ingress("www.example.com"),
                    "cert-manager.io/alt-names",
                    "www.example.com, login.example.com",
                ),
                "Ingress shop/x names login.example.com, a domain of Zeabur's own services",
            ),
            (
                object(
                    "gateway.networking.k8s.io/v1",
                    "HTTPRoute",
                    "shop",
                    &json!({"hostnames": ["www.example.com"], "rules": [{"backendRefs":
                        [{"kind": "TraefikService", "name": "a"}]}]}),
                ),
                "HTTPRoute shop/x leads to an object that is no Service",
            ),
            (
                object(
                    "networking.k8s.io/v1",
                    "Ingress",
                    "shop",
                    &json!({"defaultBackend": {"service": {"name": "web"}}}),
                ),
                "Ingress shop/x takes requests of every domain",
            ),
            (
                object(
                    "networking.k8s.io/v1",
                    "Ingress",
                    "shop",
                    &json!({"rules": [{"host": "www.example.com", "http": {"paths": [
                        {"path": "/a`b", "pathType": "Prefix", "backend": {}}]}}]}),
                ),
                "Ingress shop/x has a backtick or a quote in what it matches",
            ),
            (
                noted(
                    ingress("www.example.com"),
                    "traefik.ingress.kubernetes.io/router.pathmatcher",
                    "Host",
                ),
                "Ingress shop/x has another matcher in the annotation \
                 traefik.ingress.kubernetes.io/router.pathmatcher",
            ),
            (
                object(
                    "gateway.networking.k8s.io/v1",
                    "HTTPRoute",
                    "shop",
                    &json!({"hostnames": ["www.example.com"], "rules": [{"matches":
                        [{"headers": [{"name": "a", "value": "b`c"}]}]}]}),
                ),
                "HTTPRoute shop/x has a backtick or a quote in what it matches",
            ),
            (
                object(
                    "gateway.networking.k8s.io/v1",
                    "HTTPRoute",
                    "shop",
                    &json!({"rules": []}),
                ),
                "HTTPRoute shop/x takes requests of every domain",
            ),
        ]
    }

    fn other_cases() -> Vec<(Value, &'static str)> {
        let service = |spec: Value| object("v1", "Service", "shop", &spec);
        let middleware = |spec: Value| object("traefik.io/v1alpha1", "Middleware", "shop", &spec);
        let pods = json!({"containers": [], "priorityClassName": "system-node-critical"});
        vec![
            (
                service(json!({"externalIPs": ["192.0.2.1"]})),
                "Service shop/x has externalIPs",
            ),
            (
                service(json!({"type": "LoadBalancer", "ports": [{"port": 6443}]})),
                "Service shop/x opens port 6443 of the servers",
            ),
            (
                noted(
                    service(json!({})),
                    "svccontroller.k3s.cattle.io/tolerations",
                    "[]",
                ),
                "Service shop/x has the annotation svccontroller.k3s.cattle.io/tolerations",
            ),
            (
                middleware(json!({"plugin": {"any": {}}})),
                "Middleware shop/x is of the type plugin",
            ),
            (
                middleware(json!({"rateLimit": {"average": 1, "redis": {"endpoints": []}}})),
                "Middleware shop/x counts in Redis",
            ),
            (
                middleware(json!({"chain": {"middlewares": [{"name": "a", "namespace": "ops"}]}})),
                "Middleware shop/x names an object of another namespace",
            ),
            (
                middleware(json!({"errors": {"service": {"name": "web", "middlewares": []}}})),
                "Middleware shop/x takes error pages from more than a Service of its namespace",
            ),
            (
                owned(object("v1", "Pod", "shop", &pods), "Cluster"),
                "Pod shop/x has the priority class system-node-critical",
            ),
            (
                object(
                    "seaweed.seaweedfs.com/v1",
                    "Bucket",
                    "shop",
                    &json!({"seaweedRef": {"name": "files", "namespace": "ops"}}),
                ),
                "Bucket shop/x uses an object store of another namespace",
            ),
            (
                object(
                    "apps/v1",
                    "Deployment",
                    "shop",
                    &json!({"selector": {}, "template": {"spec": pods}}),
                ),
                "Deployment shop/x has the priority class system-node-critical",
            ),
        ]
    }

    #[tokio::test]
    async fn an_older_object_that_a_policy_would_refuse_is_named() {
        for (object, finding) in cases() {
            let check = project_rules(&cluster(vec![object])).await;
            assert_eq!(check.findings, [finding]);
            assert_eq!(check.status, Status::Warning);
            assert!(check.fix.is_some());
        }
    }

    #[tokio::test]
    async fn an_object_outside_the_projects_and_an_accepted_one_are_not_named() {
        let mut objects: Vec<Value> = cases()
            .into_iter()
            .map(|(mut object, _)| {
                object["metadata"]["namespace"] = json!("ops");
                object
            })
            .collect();
        // One object of each name: the names of the cases are the same.
        for (n, object) in objects.iter_mut().enumerate() {
            object["metadata"]["name"] = json!(format!("x{n}"));
        }
        objects.extend([
            object(
                "v1",
                "Service",
                "shop",
                &json!({"type": "LoadBalancer", "ports": [{"port": 5432}]}),
            ),
            object(
                "traefik.io/v1alpha1",
                "Middleware",
                "shop",
                &json!({"rateLimit": {"average": 1}, "chain": {"middlewares": [{"name": "a"}]}}),
            ),
            noted(
                object(
                    "networking.k8s.io/v1",
                    "Ingress",
                    "shop",
                    &json!({"rules": [{"host": "www.example.com", "http": {"paths": [
                        {"pathType": "Prefix", "backend": {"service":
                            {"name": "b", "port": {"name": "web"}}}}]}}]}),
                ),
                "traefik.ingress.kubernetes.io/router.middlewares",
                "shop-bx@kubernetescrd",
            ),
            owned(
                object(
                    "v1",
                    "Pod",
                    "shop",
                    &json!({"containers": [], "priorityClassName": "system-node-critical"}),
                ),
                "ReplicaSet",
            ),
        ]);
        let check = project_rules(&cluster(objects)).await;
        assert_eq!(check, Check::new(NAME));
    }

    #[tokio::test]
    async fn a_certificate_for_a_domain_of_the_system_is_named() {
        const CERT: &[u8] =
            include_bytes!("../../../zeabur-api/src/projects/writes/testdata/shop.crt");
        for (namespace, findings) in [
            (
                "shop",
                vec![
                    "Secret shop/x has a certificate for shop.example.test, a domain of Zeabur's \
                     own services",
                ],
            ),
            ("ops", Vec::new()),
        ] {
            let cluster = cluster(vec![json!({
                "apiVersion": "v1", "kind": "Secret", "type": "kubernetes.io/tls",
                "metadata": {"name": "x", "namespace": namespace},
            })]);
            cluster.update(|s| {
                s.secret_values.insert(
                    format!("{namespace}/x"),
                    [("tls.crt".to_owned(), CERT.to_vec())].into(),
                );
            });
            assert_eq!(project_rules(&cluster).await.findings, findings);
        }
    }

    /// The policy keeps the domains that a system Ingress serves, not those it only asks a
    /// certificate for.
    #[test]
    fn only_served_domains_are_kept_for_the_system() {
        let ingress: Ingress = serde_json::from_value(json!({
            "metadata": {"annotations": {"cert-manager.io/alt-names": "other.example.com"}},
            "spec": {"rules": [{"host": "a.example.com"}], "tls": [{"hosts": ["b.example.com"]}]},
        }))
        .unwrap();
        assert_eq!(served(&ingress), ["a.example.com", "b.example.com"]);
        assert_eq!(
            domains(&ingress),
            ["a.example.com", "b.example.com", "other.example.com"]
        );
    }

    #[tokio::test]
    async fn a_domain_of_the_system_that_a_project_can_take_is_critical() {
        let cluster = cluster(Vec::new());
        cluster.update(|s| s.create_refusals.clear());
        let check = project_rules(&cluster).await;
        assert_eq!(check.status, Status::Critical);
        assert_eq!(
            check.findings,
            [
                "a project can use login.example.com, a domain of Zeabur's own services: \
              kube-apiserver works with an old list of them"
            ]
        );
        assert!(check.fix.unwrap().starts_with("restart kube-apiserver"));

        cluster.update(|s| {
            let warned = ["login.example.com".to_owned()].into();
            s.write_warnings
                .insert("Ingress/zeaburctl-doctor".to_owned(), warned);
        });
        assert_eq!(project_rules(&cluster).await.status, Status::Ok);
    }

    /// The policy for the domains of HTTPRoutes is there only with `httpRoute.enabled`.
    #[tokio::test]
    async fn an_http_route_counts_only_when_its_policy_reads_it() {
        let route = || {
            object(
                "gateway.networking.k8s.io/v1",
                "HTTPRoute",
                "zeabur-identity",
                &json!({"hostnames": ["routes.example.com"]}),
            )
        };
        for (binding, expected) in [
            (None, false),
            (
                Some(binding(
                    "routes",
                    "zeabur-system-hosts-httproutes",
                    Some("zeabur-identity"),
                )),
                true,
            ),
        ] {
            let cluster = cluster(binding.into_iter().chain([route()]).collect());
            let sources = sources(&cluster).await.unwrap().unwrap();
            let domains = system_domains(&cluster, &sources).await.unwrap();
            assert!(domains.contains("login.example.com"));
            assert_eq!(domains.contains("routes.example.com"), expected);
        }
    }

    #[tokio::test]
    async fn without_the_policies_the_check_is_skipped() {
        let cluster = cluster(Vec::new());
        cluster.update(|s| s.dynamic.clear());
        assert_eq!(project_rules(&cluster).await.status, Status::Skipped);
    }

    #[tokio::test]
    async fn a_kind_that_cannot_be_read_is_never_ok() {
        let cluster = cluster(Vec::new());
        cluster.update(|s| {
            s.forbidden_resources.insert("services".to_owned());
        });
        let check = project_rules(&cluster).await;
        assert_eq!(check.status, Status::Skipped, "{check:#?}");
        assert!(check.findings[0].contains("services"), "{check:#?}");
    }
}
