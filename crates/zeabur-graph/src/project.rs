//! The whole namespace as a project.

use std::collections::{BTreeMap, BTreeSet};

use k8s_openapi::api::batch::v1::CronJob;
use k8s_openapi::api::core::v1::{
    ConfigMap, PersistentVolumeClaim, PodSpec, Probe, ResourceRequirements, Secret,
    SecurityContext, Service as KubeService,
};
use k8s_openapi::api::networking::v1::Ingress;
use k8s_openapi::apimachinery::pkg::api::resource::Quantity;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use k8s_openapi::apimachinery::pkg::util::intstr::IntOrString;
use zeabur_model::adapters::provenance::{detect_tool, managed_by};
use zeabur_model::adapters::{Conventions, error_pages, label, traefik};
use zeabur_model::http_route::{
    HttpRoute, HttpRouteRules, HttpRouteRulesBackendRefs, PathMatchType, maintenance_backend,
};
use zeabur_model::kernel::names::{LABEL_SERVICE, public_port_of};
use zeabur_model::kernel::object::owned_by;
use zeabur_model::{
    Attribution, Container, ContainerResources, Endpoint, NamespaceAttribution, ObjectReference,
    OpenedPort, PageServer, PodSecurityLevel, ProbeHandler, ProbeSummary, Probes, Project,
    Provenance, Resource, ResourceKind, ResourceList, Route, RouteMiddleware, RouteRule, RouteTls,
    RunAs, Service, ServiceRole, StartCommand, TransportProtocol, WorkloadRef, WorkloadSelector,
    tls_entry,
};

use crate::attribution::{attribution_of, ingress_backends, relations_of};
use crate::connections::{connections, data_store};
use crate::env::{env, env_from_in, key_count};
use crate::mounts::mounts_in;
use crate::network::{ports, route_rules};
use crate::ownership::controller_of;
use crate::pod_security::{self, Violation};
use crate::pods::{WorkloadPods, summaries};
use crate::restart::Writes;
use crate::snapshot::{ByName, Snapshot, name_of};
use crate::workload::{Workload, containers, summarise_with, workloads};

/// Which tool manages an object, from its labels and annotations.
///
/// Any tool found means a direct edit is likely to be reverted on its next sync or upgrade, so
/// a client warns before making one.
#[must_use]
pub fn provenance(meta: &ObjectMeta) -> Provenance {
    let tool = detect_tool(meta);
    Provenance {
        tool,
        managed_by: managed_by(meta).map(str::to_owned),
    }
}

/// One namespace as a project.
///
/// A service per workload with its containers, every Kubernetes Service
/// and Ingress that reaches a workload (once, which the services name), and every ConfigMap,
/// Secret, PVC, Service and Ingress with the workloads it belongs to.
///
/// The references between workloads and resources ([`crate::relations`]) decide who owns what, but
/// are not part of the project.
#[must_use]
pub fn project(snapshot: &Snapshot) -> Project {
    project_with(snapshot, &Conventions::ZEABUR)
}

/// [`project`] under the labels and field manager of `conventions`.
#[must_use]
pub fn project_with(snapshot: &Snapshot, conventions: &Conventions) -> Project {
    let all = workloads(snapshot);
    let graph = crate::OwnerGraph::new(snapshot);
    let attribution = attribution_of(snapshot, &all, &relations_of(snapshot, &all, &graph));
    let index = Index::new(snapshot, &attribution);
    let mut writes = Writes::default();
    let services: Vec<Service> = all
        .into_iter()
        .map(|workload| {
            service(
                snapshot,
                &attribution,
                &index,
                &mut writes,
                workload,
                conventions,
            )
        })
        .collect();
    let owned = |owners: Option<&Attribution>| owners.is_some_and(|a| !a.owners.is_empty());
    let endpoints = snapshot
        .services
        .iter()
        .filter(|o| owned(attribution.of::<KubeService>(name_of(&o.metadata))))
        .map(endpoint);
    let mut maintained: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for (owner, hosts) in snapshot.ingresses.iter().filter_map(crate::maintenance_of) {
        maintained.entry(&owner.uid).or_default().extend(hosts);
    }
    let routes = snapshot
        .ingresses
        .iter()
        .filter(|o| crate::maintenance_of(o).is_none())
        .filter(|o| owned(attribution.of::<Ingress>(name_of(&o.metadata))))
        .map(|o| {
            let uid = o.metadata.uid.as_deref();
            let hosts = uid.and_then(|uid| maintained.remove(uid));
            route(o, hosts.unwrap_or_default())
        });
    let owners = crate::owners(snapshot, &graph, &services);
    Project {
        namespace: snapshot.namespace.clone(),
        connections: connections(&snapshot.namespace, &services),
        services,
        endpoints: by_name(endpoints, |e| &e.name),
        routes: by_name(routes, |r| &r.name),
        resources: resources(snapshot, &attribution),
        page_server: page_server(snapshot),
        owners,
    }
}

/// The one Service and the one ConfigMap with [`error_pages::PAGE_SERVER_LABEL`].
fn page_server(snapshot: &Snapshot) -> Option<PageServer> {
    let only = |mut names: Vec<String>| (names.len() == 1).then(|| names.remove(0));
    let labelled =
        |meta: &ObjectMeta| error_pages::is_page_server(meta).then(|| name_of(meta).to_owned());
    Some(PageServer {
        service: only(
            snapshot
                .services
                .iter()
                .filter_map(|o| labelled(&o.metadata))
                .collect(),
        )?,
        pages: only(
            snapshot
                .config_maps
                .iter()
                .filter_map(|o| labelled(&o.metadata))
                .collect(),
        ),
    })
}

/// `items` sorted by name, the first of each name kept.
fn by_name<T>(items: impl Iterator<Item = T>, name: impl Fn(&T) -> &String) -> Vec<T> {
    let mut out: Vec<T> = items.collect();
    out.sort_by(|a, b| name(a).cmp(name(b)));
    out.dedup_by(|a, b| name(a) == name(b));
    out
}

/// What every workload's service looks up, built once for all of them: the objects by name, the
/// pods of each workload, and the Services and Ingresses each workload is an owner of.
///
/// A service names its Services and Ingresses; their details are in the project once. Copied
/// into every owner's service, they would grow with the square of the workloads when every
/// Service selects every workload.
struct Index<'a> {
    objects: ByName<'a>,
    newest: BTreeMap<&'a str, Workload<'a>>,
    pods: WorkloadPods<'a>,
    replaced: BTreeSet<&'a str>,
    endpoints: BTreeMap<&'a WorkloadRef, Vec<&'a str>>,
    routes: BTreeMap<&'a WorkloadRef, Vec<&'a str>>,
}

fn newest_runs(snapshot: &Snapshot) -> BTreeMap<&str, Workload<'_>> {
    use crate::owners::{created, run_order};
    let mut runs = BTreeMap::new();
    for job in &snapshot.jobs {
        let Some(owner) = controller_of(&job.metadata).filter(|o| owned_by::<CronJob>(o)) else {
            continue;
        };
        let run = Workload::Job(job);
        let latest = runs.entry(owner.uid.as_str()).or_insert(run);
        if run_order(created(run.meta()), run.name())
            > run_order(created(latest.meta()), latest.name())
        {
            *latest = run;
        }
    }
    runs
}

impl<'a> Index<'a> {
    fn new(snapshot: &'a Snapshot, attribution: &'a NamespaceAttribution) -> Self {
        let mut endpoints: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for object in &snapshot.services {
            let name = name_of(&object.metadata);
            if let Some(owners) = attribution.of::<KubeService>(name) {
                for owner in &owners.owners {
                    endpoints.entry(owner).or_default().push(name);
                }
            }
        }
        let mut routes: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for object in &snapshot.ingresses {
            let name = name_of(&object.metadata);
            if let Some(owners) = attribution.of::<Ingress>(name) {
                for owner in &owners.owners {
                    routes.entry(owner).or_default().push(name);
                }
            }
        }
        Self {
            objects: ByName::new(snapshot),
            newest: newest_runs(snapshot),
            pods: WorkloadPods::new(snapshot),
            replaced: crate::replaced_pods(snapshot),
            endpoints,
            routes,
        }
    }

    fn status(
        &self,
        snapshot: &Snapshot,
        workload: Workload<'_>,
        summary: &zeabur_model::WorkloadSummary,
        pods: &[zeabur_model::PodSummary],
    ) -> zeabur_model::ServiceStatus {
        let stage = crate::workload::stage(snapshot, workload);
        if let Workload::CronJob(cron) = workload
            && let Some(job) = cron
                .metadata
                .uid
                .as_deref()
                .and_then(|uid| self.newest.get(uid))
                .copied()
        {
            let run = crate::workload::stage(snapshot, job);
            if run == crate::Stage::Completed {
                return crate::health::status(summary, stage, &[], snapshot.now);
            }
            let current = summaries(snapshot, self.pods.of(job));
            let stage = if run == crate::Stage::Failed {
                run
            } else {
                stage
            };
            return crate::health::status(summary, stage, &current, snapshot.now);
        }
        let current = pods
            .iter()
            .filter(|pod| !self.replaced.contains(pod.name.as_str()));
        crate::health::status(summary, stage, current, snapshot.now)
    }

    /// The names of the Services or Ingresses in `by_owner` that `owner` is an owner of, sorted,
    /// each once.
    fn names(by_owner: &BTreeMap<&WorkloadRef, Vec<&str>>, owner: &WorkloadRef) -> Vec<String> {
        let mut out: Vec<String> = by_owner
            .get(owner)
            .into_iter()
            .flatten()
            .map(|&name| name.to_owned())
            .collect();
        out.sort();
        out.dedup();
        out
    }
}

/// The user and groups `spec`'s pods run as, and whether the kubelet checks that it is not root:
/// its first container's security context, else the pod's; `None` when it sets none.
fn run_as(spec: &PodSpec) -> Option<RunAs> {
    let pod = spec.security_context.as_ref();
    let container = spec
        .containers
        .first()
        .and_then(|c| c.security_context.as_ref());
    let run_as = RunAs {
        user: container
            .and_then(|c| c.run_as_user)
            .or_else(|| pod.and_then(|p| p.run_as_user)),
        group: container
            .and_then(|c| c.run_as_group)
            .or_else(|| pod.and_then(|p| p.run_as_group)),
        fs_group: pod.and_then(|p| p.fs_group),
        non_root: container
            .and_then(|c| c.run_as_non_root)
            .or_else(|| pod.and_then(|p| p.run_as_non_root)),
    };
    (run_as != RunAs::default()).then_some(run_as)
}

/// The profile of a pod whose `violations` are given: `restricted` when it meets that level,
/// `baseline` when it meets that one and nothing in it stops an image that runs as root.
fn security_profile(spec: &PodSpec, violations: &[Violation]) -> Option<PodSecurityLevel> {
    match pod_security::level(violations) {
        PodSecurityLevel::Restricted => Some(PodSecurityLevel::Restricted),
        PodSecurityLevel::Baseline if lets_root_run(spec) => Some(PodSecurityLevel::Baseline),
        PodSecurityLevel::Baseline | PodSecurityLevel::Privileged => None,
    }
}

/// Whether the pod and its containers have none of the settings of `restricted` that stop an
/// image that runs as root: `runAsNonRoot: true` and the dropped `ALL`.
fn lets_root_run(spec: &PodSpec) -> bool {
    let non_root = spec
        .security_context
        .as_ref()
        .and_then(|c| c.run_as_non_root);
    let compatible = |own: &SecurityContext| {
        own.run_as_non_root != Some(true)
            && !own
                .capabilities
                .iter()
                .flat_map(|c| c.drop.iter().flatten())
                .any(|name| name == "ALL")
    };
    non_root != Some(true)
        && spec
            .init_containers
            .iter()
            .flatten()
            .chain(&spec.containers)
            .filter_map(|container| container.security_context.as_ref())
            .all(compatible)
}

/// The Service port that `object` opens to the internet, when it is a public port.
///
/// A public port is a `LoadBalancer` Service with a [public name][public_port_of], one port
/// and the workload label [`LABEL_SERVICE`].
#[must_use]
pub fn opened_port(object: &KubeService) -> Option<OpenedPort> {
    let (service, port) = public_port_of(name_of(&object.metadata))?;
    label(object.metadata.labels.as_ref(), LABEL_SERVICE)?;
    let spec = object.spec.as_ref()?;
    let [only] = spec.ports.as_deref()? else {
        return None;
    };
    (spec.type_.as_deref() == Some("LoadBalancer")).then(|| OpenedPort {
        service: service.to_owned(),
        port,
        protocol: TransportProtocol::of(only.protocol.as_deref()),
    })
}

/// A Kubernetes Service as an endpoint, as [`project`] lists it. It reads the Service alone, so
/// one endpoint serves every workload the Service selects.
#[must_use]
pub fn endpoint(object: &KubeService) -> Endpoint {
    let name = name_of(&object.metadata);
    Endpoint {
        name: name.to_owned(),
        type_: object.spec.as_ref().and_then(|spec| spec.type_.clone()),
        cluster_ip: object
            .spec
            .as_ref()
            .and_then(|spec| spec.cluster_ip.clone()),
        ports: ports(object),
        opens: opened_port(object),
        provenance: provenance(&object.metadata),
        origin: ObjectReference::object("Service", name),
    }
}

/// An Ingress as a route, with every one of its rules. It reads the Ingress alone, so one route
/// serves every workload it reaches. `maintenance` is the hostnames its maintenance Ingresses
/// serve.
fn route(object: &Ingress, mut maintenance: Vec<String>) -> Route {
    let name = name_of(&object.metadata);
    let mut backends: Vec<String> = ingress_backends(object)
        .into_iter()
        .map(|(service, _path)| service.to_owned())
        .collect();
    backends.sort();
    backends.dedup();
    let hostnames: Vec<String> = object
        .spec
        .iter()
        .flat_map(|spec| spec.rules.iter().flatten())
        .filter_map(|rule| rule.host.clone())
        .collect();
    let entries = object
        .spec
        .as_ref()
        .and_then(|spec| spec.tls.as_deref())
        .unwrap_or_default();
    let tls_hosts: BTreeSet<&String> = entries
        .iter()
        .flat_map(|entry| entry.hosts.iter().flatten())
        .chain(&hostnames)
        .collect();
    let tls: Vec<RouteTls> = tls_hosts
        .into_iter()
        .filter_map(|host| {
            Some(RouteTls {
                host: host.clone(),
                secret_name: tls_entry(entries, host)?.1.secret_name.clone(),
            })
        })
        .collect();
    let issuer = object.metadata.annotations.as_ref().and_then(|a| {
        a.get("cert-manager.io/cluster-issuer")
            .or_else(|| a.get("cert-manager.io/issuer"))
            .cloned()
    });
    let middlewares = traefik::middlewares(&object.metadata);
    let mut redirects: Vec<RouteMiddleware> = hostnames
        .iter()
        .filter_map(|host| {
            Some(RouteMiddleware {
                host: Some(host.clone()),
                middleware: traefik::listed_redirect(&middlewares, name, host)?,
                to: None,
                permanent: None,
            })
        })
        .collect();
    redirects.sort_by(|a, b| a.host.cmp(&b.host));
    redirects.dedup();
    let basic_auth = Some(traefik::basic_auth_name(name))
        .filter(|m| middlewares.contains(m))
        .map(|middleware| RouteMiddleware {
            host: None,
            middleware,
            to: None,
            permanent: None,
        });
    let ip_allow = Some(traefik::ip_allow_name(name))
        .filter(|m| middlewares.contains(m))
        .map(|middleware| RouteMiddleware {
            host: None,
            middleware,
            to: None,
            permanent: None,
        });
    let error_pages = Some(traefik::error_pages_name(name))
        .filter(|m| middlewares.contains(m))
        .map(|middleware| RouteMiddleware {
            host: None,
            middleware,
            to: None,
            permanent: None,
        });
    Route {
        name: name.to_owned(),
        hostnames,
        backends,
        class: ingress_class(object),
        rules: route_rules(object),
        tls_hosts: tls.iter().map(|entry| entry.host.clone()).collect(),
        redirects,
        basic_auth,
        ip_allow,
        error_pages,
        maintenance: {
            maintenance.sort();
            maintenance.dedup();
            maintenance
        },
        issuer,
        tls,
        errors: Vec::new(),
        provenance: provenance(&object.metadata),
        origin: ObjectReference::object("Ingress", name),
    }
}

/// Adds the Gateway API `HTTPRoute`s of the namespace to `project`.
///
/// Each is named by the services whose Kubernetes Services it sends to. A route named as an Ingress
/// is left out: the document names routes by name alone.
pub fn with_http_routes(
    project: &mut Project,
    http_routes: &[HttpRoute],
    services: &[KubeService],
) {
    let page = project.page_server.as_ref().and_then(|p| {
        services
            .iter()
            .find(|s| name_of(&s.metadata) == p.service)
            .and_then(error_pages::page_server)
    });
    for route in http_routes
        .iter()
        .filter_map(|r| http_route(r, page.as_ref()))
    {
        if project.route(&route.name).is_some() {
            continue;
        }
        for service in &mut project.services {
            if service
                .endpoint_names
                .iter()
                .any(|e| route.backends.contains(e))
            {
                service.route_names.push(route.name.clone());
                service.route_names.sort();
                service.route_names.dedup();
                service.role = service.role_now();
            }
        }
        project.routes.push(route);
        project.routes.sort_by(|a, b| a.name.cmp(&b.name));
    }
}

/// An `HTTPRoute` as a route. While it shows the maintenance page of page server `page`, its
/// other `backendRefs` have weight 0 and still name the services it returns to.
fn http_route(object: &HttpRoute, page: Option<&error_pages::PageServer>) -> Option<Route> {
    let meta = &object.metadata;
    let name = meta.name.clone()?;
    let hostnames = object.spec.hostnames.clone().unwrap_or_default();
    let rules = object.spec.rules.as_deref().unwrap_or_default();
    let maintenance =
        |b: &HttpRouteRulesBackendRefs| maintenance_backend(b, meta.namespace.as_deref(), page);
    let shown = rules
        .iter()
        .flat_map(|rule| rule.backend_refs.iter().flatten())
        .any(maintenance);
    let route_rules = http_route_rules(&name, &hostnames, rules, &|b| {
        maintenance(b) || !zeabur_model::http_route::is_local_service(b, meta.namespace.as_deref())
    });
    let mut backends: Vec<String> = route_rules.iter().map(|r| r.service.clone()).collect();
    backends.sort();
    backends.dedup();
    let redirects = http_route_redirects(&name, &hostnames, rules);
    Some(Route {
        maintenance: if shown { hostnames.clone() } else { Vec::new() },
        hostnames,
        backends,
        class: None,
        rules: route_rules,
        tls_hosts: Vec::new(),
        redirects,
        basic_auth: None,
        ip_allow: None,
        error_pages: None,
        issuer: None,
        tls: Vec::new(),
        errors: object.errors.clone(),
        provenance: provenance(meta),
        origin: ObjectReference::object("HTTPRoute", &name),
        name,
    })
}

/// The rules of `HTTPRoute` `name` that send to a Service of its namespace, for each hostname and
/// path, except the backends for which `skipped` is true.
fn http_route_rules(
    name: &str,
    hostnames: &[String],
    rules: &[HttpRouteRules],
    skipped: &dyn Fn(&HttpRouteRulesBackendRefs) -> bool,
) -> Vec<RouteRule> {
    let hosts: Vec<Option<String>> = if hostnames.is_empty() {
        vec![None]
    } else {
        hostnames.iter().cloned().map(Some).collect()
    };
    let mut route_rules = Vec::new();
    for (r, rule) in rules.iter().enumerate() {
        let paths: Vec<(String, String)> = rule
            .matches
            .iter()
            .flatten()
            .filter_map(|m| m.path.as_ref())
            .map(|p| {
                let value = p.value.as_deref().unwrap_or("/");
                (value.to_owned(), path_type(p.r#type).to_owned())
            })
            .collect();
        let paths = if paths.is_empty() {
            vec![("/".to_owned(), "Prefix".to_owned())]
        } else {
            paths
        };
        for (b, backend) in rule.backend_refs.iter().flatten().enumerate() {
            let Some(service) = backend.name.as_deref().filter(|n| !n.is_empty()) else {
                continue;
            };
            if skipped(backend) {
                continue;
            }
            for host in &hosts {
                for (path, kind) in &paths {
                    route_rules.push(RouteRule {
                        host: host.clone(),
                        path: Some(path.clone()),
                        path_type: Some(kind.clone()),
                        service: service.to_owned(),
                        port: backend.port.map(|p| p.to_string()),
                        origin: ObjectReference::field(
                            "HTTPRoute",
                            name,
                            format!("spec.rules[{r}].backendRefs[{b}]"),
                        ),
                    });
                }
            }
        }
    }
    route_rules
}

/// The redirect of each hostname of an `HTTPRoute` whose rules redirect.
fn http_route_redirects(
    name: &str,
    hostnames: &[String],
    rules: &[HttpRouteRules],
) -> Vec<RouteMiddleware> {
    let redirect = rules
        .iter()
        .flat_map(|rule| rule.filters.iter().flatten())
        .find_map(|f| f.request_redirect.as_ref());
    redirect.map_or_else(Vec::new, |redirect| {
        hostnames
            .iter()
            .map(|host| RouteMiddleware {
                host: Some(host.clone()),
                middleware: name.to_owned(),
                to: redirect.hostname.clone(),
                permanent: Some(matches!(redirect.status_code, Some(301 | 308))),
            })
            .collect()
    })
}

/// The Ingress `pathType` for a Gateway API path match type. An absent type is `PathPrefix`; a
/// type Zeabur does not know is left to the implementation, as `ImplementationSpecific` is.
const fn path_type(kind: Option<PathMatchType>) -> &'static str {
    match kind {
        Some(PathMatchType::Exact) => "Exact",
        None | Some(PathMatchType::PathPrefix) => "Prefix",
        Some(PathMatchType::RegularExpression | PathMatchType::Unknown) => "ImplementationSpecific",
    }
}

fn service<'a>(
    snapshot: &Snapshot,
    attribution: &NamespaceAttribution,
    index: &Index<'a>,
    writes: &mut Writes<'a>,
    workload: Workload<'_>,
    conventions: &Conventions,
) -> Service {
    // Ephemeral containers belong to running pods, not to the workload's template.
    let mut projected: Vec<Container> = workload
        .pod_spec()
        .into_iter()
        .flat_map(containers)
        .filter(|view| view.list != "ephemeralContainers")
        .filter_map(|view| {
            let name = view.name;
            Some(Container {
                name: name.to_owned(),
                image: view.image.map(str::to_owned),
                init: view.is_init(),
                start_command: StartCommand::of(view.command, view.args, view.env, view.env_from),
                env: env(workload, name)?,
                imported_env: env_from_in(
                    snapshot,
                    &index.objects,
                    workload,
                    name,
                    &conventions.field_manager,
                )?,
                mounts: mounts_in(&index.objects, attribution, workload, name)?,
                resources: view.resources.and_then(container_resources),
                probes: probes(view.probes),
                ports: view.ports.iter().map(container_port).collect(),
                origin: workload.origin(view.path(workload)),
            })
        })
        .collect();
    // The first container is the service's own; a screen that takes `containers[0]` must not get
    // an init container.
    projected.sort_by_key(|c| c.init);
    let pods = index.pods.of(workload);
    crate::restart::mark(&index.objects, writes, pods, &mut projected);
    let me = workload.reference();
    let summary = summarise_with(snapshot, workload, conventions);
    let pods = summaries(snapshot, pods);
    let violations = workload.pod_spec().map_or_default(pod_security::violations);
    let pod_security = workload
        .pod_spec()
        .and_then(|spec| security_profile(spec, &violations));
    let mut service = Service {
        id: zeabur_model::id::service(&snapshot.namespace, me.kind, &me.name),
        status: index.status(snapshot, workload, &summary, &pods),
        display_name: zeabur_model::display_name(workload.meta().annotations.as_ref(), conventions),
        app_name: label(workload.meta().labels.as_ref(), "app.kubernetes.io/name")
            .filter(|name| *name != workload.name())
            .map(str::to_owned),
        workload: summary,
        pods,
        containers: projected,
        image_pull_secrets: workload
            .pod_spec()
            .and_then(|spec| spec.image_pull_secrets.as_ref())
            .into_iter()
            .flatten()
            .map(|secret| secret.name.clone())
            .collect(),
        build_sources: BTreeMap::new(),
        endpoint_names: Index::names(&index.endpoints, &me),
        route_names: Index::names(&index.routes, &me),
        data_store: None,
        config_reload: workload
            .meta()
            .annotations
            .as_ref()
            .and_then(zeabur_model::ConfigReload::from_annotations),
        image_updates: None,
        run_as: workload.pod_spec().and_then(run_as),
        reaches_host: violations.iter().any(Violation::reaches_host),
        breaks_restricted: match pod_security {
            Some(_) => Vec::new(),
            None => violations.into_iter().map(|v| v.setting).collect(),
        },
        pod_security,
        selector: workload.selector().map(|selector| WorkloadSelector {
            match_labels: selector.match_labels.clone().unwrap_or_default(),
            expressions: selector
                .match_expressions
                .as_ref()
                .is_some_and(|e| !e.is_empty()),
        }),
        diagnoses: Vec::new(),
        role: ServiceRole::default(),
    };
    service.image_updates = image_updates(workload, &service.containers);
    service.data_store = data_store(&service);
    service.role = service.role_now();
    service
}

/// A long-running workload's Keel setting, and the policies its regular containers' images allow.
fn image_updates(
    workload: Workload<'_>,
    containers: &[Container],
) -> Option<zeabur_model::ImageUpdates> {
    if matches!(
        workload.kind(),
        zeabur_model::WorkloadKind::Job | zeabur_model::WorkloadKind::CronJob
    ) {
        return None;
    }
    Some(zeabur_model::ImageUpdates::read(
        workload.meta().annotations.iter().flatten(),
        containers
            .iter()
            .filter(|c| !c.init)
            .filter_map(|c| c.image.as_deref()),
    ))
}

/// A declared port, without the default protocol.
fn container_port(port: &k8s_openapi::api::core::v1::ContainerPort) -> zeabur_model::ContainerPort {
    zeabur_model::ContainerPort {
        name: port.name.clone(),
        port: port.container_port,
        protocol: port.protocol.clone().filter(|p| p != "TCP"),
    }
}

/// A container's requests and limits for CPU and memory, as written; `None` when it sets
/// neither.
fn container_resources(resources: &ResourceRequirements) -> Option<ContainerResources> {
    let pick = |map: Option<&BTreeMap<String, Quantity>>| {
        ResourceList::written(
            map.and_then(|m| m.get("cpu")).map(|q| q.0.clone()),
            map.and_then(|m| m.get("memory")).map(|q| q.0.clone()),
        )
    };
    let out = ContainerResources {
        requests: pick(resources.requests.as_ref()),
        limits: pick(resources.limits.as_ref()),
    };
    (!out.requests.is_empty() || !out.limits.is_empty()).then_some(out)
}

/// An Ingress's class: `spec.ingressClassName`, else the deprecated `kubernetes.io/ingress.class`
/// annotation, which older manifests still use.
fn ingress_class(ingress: &Ingress) -> Option<String> {
    ingress
        .spec
        .as_ref()
        .and_then(|spec| spec.ingress_class_name.clone())
        .or_else(|| {
            ingress
                .metadata
                .annotations
                .as_ref()
                .and_then(|a| a.get("kubernetes.io/ingress.class"))
                .cloned()
        })
}

/// A container's liveness, readiness and startup probes; `None` when it sets none.
fn probes([liveness, readiness, startup]: [Option<&Probe>; 3]) -> Option<Probes> {
    let out = Probes {
        liveness: liveness.and_then(probe),
        readiness: readiness.and_then(probe),
        startup: startup.and_then(probe),
    };
    (!out.is_empty()).then_some(out)
}

/// What a probe checks; `None` for a probe with no handler, which Kubernetes rejects.
fn probe(probe: &Probe) -> Option<ProbeSummary> {
    let written = |port: &IntOrString| match port {
        IntOrString::Int(number) => number.to_string(),
        IntOrString::String(name) => name.clone(),
    };
    let (handler, port) = if let Some(http) = &probe.http_get {
        (ProbeHandler::HttpGet, Some(written(&http.port)))
    } else if let Some(tcp) = &probe.tcp_socket {
        (ProbeHandler::TcpSocket, Some(written(&tcp.port)))
    } else if let Some(grpc) = &probe.grpc {
        (ProbeHandler::Grpc, Some(grpc.port.to_string()))
    } else {
        probe.exec.as_ref()?;
        (ProbeHandler::Exec, None)
    };
    Some(ProbeSummary {
        handler,
        port,
        path: probe.http_get.as_ref().and_then(|http| http.path.clone()),
        command: probe.exec.as_ref().and_then(|exec| exec.command.clone()),
        period_seconds: probe.period_seconds,
        failure_threshold: probe.failure_threshold,
    })
}

/// Every attributed resource, sorted by kind then name.
fn resources(snapshot: &Snapshot, attribution: &NamespaceAttribution) -> Vec<Resource> {
    let mut out = Vec::new();
    let mut push = |kind: ResourceKind, meta: &ObjectMeta, owners: &Attribution, keys| {
        let name = name_of(meta);
        out.push(Resource {
            id: zeabur_model::id::resource(&snapshot.namespace, kind, name),
            kind,
            name: name.to_owned(),
            attribution: owners.clone(),
            provenance: provenance(meta),
            key_count: keys,
            origin: ObjectReference::object(kind.as_str(), name),
        });
    };
    for object in &snapshot.config_maps {
        if let Some(owners) = attribution.of::<ConfigMap>(name_of(&object.metadata)) {
            let keys = key_count(object);
            push(
                ResourceKind::ConfigMap,
                &object.metadata,
                owners,
                Some(keys),
            );
        }
    }
    for object in &snapshot.secrets {
        let name = name_of(&object.metadata);
        if let Some(owners) = attribution.of::<Secret>(name) {
            let keys = snapshot.secret_key_counts.get(name).copied();
            push(ResourceKind::Secret, &object.metadata, owners, keys);
        }
    }
    for object in &snapshot.persistent_volume_claims {
        if let Some(owners) = attribution.of::<PersistentVolumeClaim>(name_of(&object.metadata)) {
            push(
                ResourceKind::PersistentVolumeClaim,
                &object.metadata,
                owners,
                None,
            );
        }
    }
    for object in &snapshot.services {
        if let Some(owners) = attribution.of::<KubeService>(name_of(&object.metadata)) {
            push(ResourceKind::Service, &object.metadata, owners, None);
        }
    }
    for object in &snapshot.ingresses {
        if let Some(owners) = attribution.of::<Ingress>(name_of(&object.metadata)) {
            push(ResourceKind::Ingress, &object.metadata, owners, None);
        }
    }
    out.sort_by(|a, b| (a.kind, &a.name).cmp(&(b.kind, &b.name)));
    out
}

#[cfg(test)]
mod tests {
    use k8s_openapi::api::core::v1::PodSpec;
    use serde_json::json;
    use zeabur_model::{PodSecurityLevel, RunAs, TransportProtocol};

    use super::{endpoint, run_as, security_profile};
    use crate::pod_security::{Violation, violations};

    #[test]
    fn a_public_port_opens_one_protocol_of_its_number() {
        let opens = |name: &str, ports: serde_json::Value| {
            let service = serde_json::from_value(json!({
                "metadata": {"name": name,
                    "labels": {"app.kubernetes.io/name": "web", "zeabur.com/service": "web"}},
                "spec": {"type": "LoadBalancer", "ports": ports},
            }))
            .unwrap();
            endpoint(&service)
                .opens
                .map(|opened| (opened.service, opened.port, opened.protocol))
        };
        let tcp = json!({"name": "https", "port": 443});
        let udp = json!({"name": "https", "port": 443, "protocol": "UDP"});
        let web = |protocol| Some(("web".to_owned(), 443, protocol));
        assert_eq!(
            opens("web-public-443", json!([tcp])),
            web(TransportProtocol::Tcp)
        );
        assert_eq!(
            opens("web-public-443-udp", json!([udp])),
            web(TransportProtocol::Udp)
        );
        assert_eq!(
            opens("web-public-443", json!([udp])),
            web(TransportProtocol::Udp),
            "the Service says what is open, not its name"
        );
        assert_eq!(opens("web-public-443", json!([tcp, udp])), None);
    }

    #[test]
    fn a_container_user_wins_over_the_pod_and_the_groups_come_along() {
        let spec: PodSpec = serde_json::from_value(json!({
            "securityContext": {"runAsUser": 1000, "fsGroup": 1000, "runAsNonRoot": true},
            "containers": [{"name": "app", "image": "app", "securityContext": {
                "runAsUser": 1001, "runAsGroup": 1002}}]
        }))
        .unwrap();
        assert_eq!(
            run_as(&spec),
            Some(RunAs {
                user: Some(1001),
                group: Some(1002),
                fs_group: Some(1000),
                non_root: Some(true),
            })
        );
        let plain: PodSpec =
            serde_json::from_value(json!({"containers": [{"name": "app", "image": "app"}]}))
                .unwrap();
        assert_eq!(run_as(&plain), None);
    }

    #[test]
    fn a_profile_is_named_only_when_the_pod_and_every_container_have_its_settings() {
        let profile_with = |change: fn(&mut PodSpec)| {
            let locked =
                json!({"allowPrivilegeEscalation": false, "capabilities": {"drop": ["ALL"]}});
            let mut spec: PodSpec = serde_json::from_value(json!({
                "securityContext": {"runAsNonRoot": true, "seccompProfile": {"type": "RuntimeDefault"}},
                "initContainers": [{"name": "migrate", "image": "app", "securityContext": locked}],
                "containers": [{"name": "app", "image": "app", "securityContext": locked}]
            }))
            .unwrap();
            change(&mut spec);
            security_profile(&spec, &violations(&spec))
        };
        assert_eq!(profile_with(|_| {}), Some(PodSecurityLevel::Restricted));
        // The init container alone still drops every capability.
        assert_eq!(
            profile_with(|spec| {
                spec.security_context = None;
                spec.containers[0].security_context = None;
            }),
            None
        );
        assert_eq!(
            profile_with(|spec| {
                spec.security_context = None;
                spec.init_containers = None;
                spec.containers[0].security_context = None;
            }),
            Some(PodSecurityLevel::Baseline)
        );
        assert_eq!(profile_with(|spec| spec.security_context = None), None);
        assert_eq!(
            profile_with(|spec| {
                let own = spec.containers[0].security_context.as_mut().unwrap();
                own.capabilities.as_mut().unwrap().add = Some(vec!["CHOWN".to_owned()]);
            }),
            None
        );
    }

    #[test]
    fn a_pod_that_can_reach_the_host_has_no_profile() {
        let judged = |spec: serde_json::Value| {
            let spec = serde_json::from_value::<PodSpec>(spec).unwrap();
            let found = violations(&spec);
            let reaches = found.iter().any(Violation::reaches_host);
            (security_profile(&spec, &found), reaches)
        };
        let container = |context: serde_json::Value| json!([{"name": "app", "image": "app", "securityContext": context}]);
        for reaches in [
            json!({"containers": container(json!({"privileged": true}))}),
            json!({"containers": container(json!({"capabilities": {"add": ["SYS_ADMIN"]}}))}),
            json!({"containers": container(json!({})),
                   "initContainers": container(json!({"privileged": true}))}),
            json!({"containers": container(json!({})), "hostNetwork": true}),
            json!({"containers": container(json!({})), "hostPID": true}),
            json!({"containers": container(json!({})), "hostIPC": true}),
            json!({"containers": container(json!({})),
                   "volumes": [{"name": "logs", "hostPath": {"path": "/var/log"}}]}),
        ] {
            assert_eq!(judged(reaches.clone()), (None, true), "{reaches}");
        }
        assert_eq!(
            judged(json!({"containers": container(json!({"privileged": false,
                "capabilities": {"add": ["NET_BIND_SERVICE"]}})), "hostNetwork": false})),
            (Some(PodSecurityLevel::Baseline), false)
        );
    }
}
