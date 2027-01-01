//! The way traffic travels to a service, hop by hop ([`zeabur_gaps::trace`]): each domain and
//! each private address, from DNS to a ready pod, with what was expected and what was seen.
//!
//! The trace is its own read: it looks the domains up from where Zeabur runs and lists the
//! cluster's ingress controllers, `IngressClasses` and the namespace's cert-manager `Certificates`,
//! which a polled document should not pay for. The first hop that fails on each address becomes a
//! diagnosis, with a plan where Zeabur can write the fix: a Service whose `targetPort` names no
//! port of the containers, when they declare exactly one of its protocol, is pointed at it.

use std::collections::BTreeMap;

use axum::extract::State;
use serde::Serialize;
use utoipa::ToSchema;
use zeabur_core::problem::Status;
use zeabur_gaps::{
    Certificate, Certificates, Challenge, Component, IngressClassFact, Resolved, TargetPort,
    TraceInput, same_protocol, target_port,
};
use zeabur_kube::k8s_openapi::apimachinery::pkg::util::intstr::IntOrString;
use zeabur_kube::{Cluster, ClusterExt as _, ResourceRef};
use zeabur_model::{
    AddressKind, Diagnosis, DnsRecord, HopStatus, HopStep, RouteTrace, Service, WorkloadKind, id,
};
use zeabur_plan::{Change, PlanRequest};

use crate::error::{ApiError, Problems};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};
use crate::projects::{ProjectRead, not_found};

/// One address's way, and the plan that fixes where it stops when Zeabur can write one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RouteTraceView {
    /// The way.
    #[serde(flatten)]
    pub trace: RouteTrace,
    /// The changes that fix its first failed hop, to send to `plan`; absent when Zeabur cannot
    /// write the fix.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fix: Option<PlanRequest>,
}

/// Every way to a service, and the diagnoses where they stop.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ServiceTrace {
    /// `projects/<project>/services/<kind>/<name>/trace`.
    pub id: String,
    /// Its domains, by route and host, then its private addresses.
    pub routes: Vec<RouteTraceView>,
    /// What keeps its private addresses from working, once per cause. A domain has its own in
    /// `routes`, and what the service's diagnoses tell is left out.
    pub diagnoses: Vec<Diagnosis>,
    /// Reads the person was refused; hops that needed them are unknown.
    pub errors: Vec<Status>,
    /// The records a new domain's DNS should have: the ones the cluster's admin set, else made
    /// from the addresses the project's Ingresses are served on. Empty when neither gives one.
    pub ingress_records: Vec<DnsRecord>,
}

fn certificates() -> ResourceRef {
    ResourceRef::new("cert-manager.io", "v1", "certificates", "Certificate")
}

fn challenges() -> ResourceRef {
    ResourceRef::new("acme.cert-manager.io", "v1", "challenges", "Challenge")
}

/// `object` as `T`; the default when it does not read, as the trace reads a cert-manager object.
#[expect(
    clippy::disallowed_types,
    reason = "the cluster port answers objects of any kind"
)]
fn cert_manager<T: Default + serde::de::DeserializeOwned>(object: zeabur_kube::DynamicObject) -> T {
    serde_json::to_value(object)
        .and_then(serde_json::from_value)
        .unwrap_or_default()
}

/// The way traffic travels to one service, hop by hop: DNS, the ingress controller's address and
/// readiness, the certificate, the route, the Service, its target port and the pods' readiness.
#[utoipa::path(get, path = "/api/v1/projects/{project}/services/{kind}/{name}/trace", tag = "services",
    operation_id = "traceService",
    params(("project" = crate::rules::ProjectName, Path),
           ("kind" = String, Path, description = "deployment, statefulset, daemonset, job or cronjob; any case"),
           ("name" = String, Path)),
    responses((status = 200, body = ServiceTrace), Problems<404>))]
pub(crate) async fn trace(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path((project, kind, name)): Path<(String, String, String)>,
) -> Result<Json<ServiceTrace>, ApiError> {
    let Some(workload_kind) = WorkloadKind::parse(&kind) else {
        return Err(not_found(&project, &kind, &name));
    };
    let read = state
        .project_reads
        .get(&cluster, &project, state.clock)
        .await?;
    let cluster = cluster.as_ref();
    let service = read
        .document
        .project
        .services
        .iter()
        .find(|s| s.workload.kind == workload_kind && s.workload.name == name)
        .ok_or_else(|| not_found(&project, workload_kind.as_str(), &name))?;
    let trace = of_service(&state, cluster, &read, service).await?;
    crate::used::tell(&state, zeabur_telemetry::Feature::TraceViewed);
    Ok(Json(trace))
}

/// What the traces of every project compare with.
pub(crate) struct Entrances {
    /// `None` when they could not be listed.
    pub(crate) classes: Option<Vec<IngressClassFact>>,
    /// `None` when their workloads could not be listed.
    pub(crate) components: Option<Vec<Component>>,
    /// The records the cluster's admin set.
    pub(crate) records: Vec<DnsRecord>,
}

/// What cert-manager says of a project's certificates.
pub(crate) enum Issued {
    /// Its `Certificates`, and the challenges the ones that are not ready wait for.
    Listed(Vec<Certificate>, Vec<Challenge>),
    /// cert-manager is not installed.
    NotInstalled,
    /// The person may not list them.
    Refused,
}

impl Issued {
    /// Reads them; what was refused is added to `unreadable`.
    pub(crate) async fn read(
        cluster: &dyn Cluster,
        project: &str,
        unreadable: &mut Vec<Status>,
    ) -> Result<Self, ApiError> {
        let refused = unreadable.len();
        let Some(listed) =
            listed::<Certificate>(cluster, &certificates(), project, unreadable).await?
        else {
            return Ok(if unreadable.len() == refused {
                Self::NotInstalled
            } else {
                Self::Refused
            });
        };
        // The challenges say what an issuing certificate waits for; read only while one is.
        let challenges = if listed.iter().all(Certificate::ready) {
            Vec::new()
        } else {
            listed_challenges(cluster, project, unreadable).await?
        };
        Ok(Self::Listed(listed, challenges))
    }
}

async fn listed_challenges(
    cluster: &dyn Cluster,
    project: &str,
    unreadable: &mut Vec<Status>,
) -> Result<Vec<Challenge>, ApiError> {
    let found = listed(cluster, &challenges(), project, unreadable).await?;
    Ok(found.unwrap_or_default())
}

/// The project's objects of `resource`; `None` when the cluster does not serve it or the person
/// may not list it, which is added to `unreadable`.
async fn listed<T: Default + serde::de::DeserializeOwned>(
    cluster: &dyn Cluster,
    resource: &ResourceRef,
    project: &str,
    unreadable: &mut Vec<Status>,
) -> Result<Option<Vec<T>>, ApiError> {
    match cluster.list_objects(resource, Some(project)).await {
        Ok(objects) => Ok(objects.map(|o| o.into_iter().map(cert_manager).collect())),
        Err(error) => {
            let refusal = error
                .into_unreadable(resource.listed_in(Some(project)))
                .map_err(|other| ApiError::from(other.into_problem(&resource.kind)))?;
            unreadable.push(refusal.into());
            Ok(None)
        }
    }
}

/// What the traces of `read`'s services read.
pub(crate) fn input<'a>(
    read: &'a ProjectRead,
    entrances: &'a Entrances,
    issued: &'a Issued,
    resolved: &'a BTreeMap<String, Resolved>,
) -> TraceInput<'a> {
    let readable = |resource: &str| {
        !read
            .document
            .errors
            .iter()
            .any(|u| u.resource() == resource)
    };
    let (certificates, challenges) = match issued {
        Issued::Listed(certificates, challenges) => {
            (Certificates::Listed(certificates), challenges.as_slice())
        }
        Issued::NotInstalled => (Certificates::NotInstalled, [].as_slice()),
        Issued::Refused => (Certificates::Unreadable, [].as_slice()),
    };
    TraceInput {
        snapshot: &read.snapshot,
        http_routes: &read.http_routes,
        classes: entrances.classes.as_deref(),
        components: entrances.components.as_deref(),
        certificates,
        challenges,
        resolved,
        public_records: &entrances.records,
        services_readable: readable("services"),
        secrets_readable: readable("secrets"),
    }
}

/// The trace of `service`, read from `read` and the reads only a trace makes.
pub(crate) async fn of_service(
    state: &AppState,
    cluster: &dyn Cluster,
    read: &ProjectRead,
    service: &Service,
) -> Result<ServiceTrace, ApiError> {
    let project = &read.document.project.namespace;
    let mut unreadable = read.document.errors.clone();
    let refused = unreadable.len();
    let classes = crate::gaps::ingress_class_facts(cluster, &mut unreadable).await?;
    let classes = (unreadable.len() == refused).then_some(classes);
    let (components, all_components) =
        crate::problems::components(cluster, &mut unreadable).await?;
    let issued = Issued::read(cluster, project, &mut unreadable).await?;
    let (public, unread) = crate::settings::public_addresses::read(cluster, &state.settings).await;
    unreadable.extend(unread);
    let entrances = Entrances {
        classes,
        components: all_components.then_some(components),
        records: public.records,
    };
    let unresolved = BTreeMap::new();
    let names =
        zeabur_gaps::names_to_resolve(&input(read, &entrances, &issued, &unresolved), service);
    // Zeabur uses the displayed ingress records to decide whether to collect
    // CNAME evidence. The trace compares each route with its own records.
    let ingress_records = zeabur_gaps::ingress_records(&read.snapshot, &entrances.records);
    let resolved = crate::resolve::all(state.resolver.as_ref(), names, &ingress_records).await;
    let traces = zeabur_gaps::trace(&input(read, &entrances, &issued, &resolved), service);
    let of_domains = |d: &Diagnosis| {
        let mut domains = traces.iter().filter(|t| t.kind == AddressKind::Domain);
        domains.any(|t| t.problem.as_ref() == Some(d))
    };
    let mut diagnoses = zeabur_gaps::trace_diagnoses(&traces, service);
    diagnoses.retain(|d| !of_domains(d));
    let routes = traces
        .into_iter()
        .map(|trace| RouteTraceView {
            fix: fix(read, service, &trace),
            trace,
        })
        .collect();
    Ok(ServiceTrace {
        id: format!(
            "{}/trace",
            id::service(project, service.workload.kind, &service.workload.name)
        ),
        routes,
        diagnoses,
        errors: unreadable,
        ingress_records,
    })
}

/// The plan that fixes the first failed hop of `trace`, where Zeabur can write one: a named target
/// port that no container has, pointed at the one port they declare for its protocol.
fn fix(read: &ProjectRead, service: &Service, trace: &RouteTrace) -> Option<PlanRequest> {
    let hop = trace.first_failure()?;
    if hop.step != HopStep::TargetPort || hop.status != HopStatus::Failed {
        return None;
    }
    let endpoint = hop.message.params.get("endpoint")?;
    let wrong = hop.saw.as_deref()?;
    let workload = zeabur_graph::workloads(&read.snapshot)
        .into_iter()
        .find(|w| w.kind() == service.workload.kind && w.name() == service.workload.name)?;
    let declared: Vec<_> = workload
        .pod_spec()?
        .containers
        .iter()
        .flat_map(|c| c.ports.iter().flatten())
        .collect();
    let mut object = read
        .snapshot
        .services
        .iter()
        .find(|s| s.metadata.name.as_deref() == Some(endpoint.as_str()))?
        .clone();
    let mut changed = false;
    for entry in object.spec.as_mut()?.ports.iter_mut().flatten() {
        if entry.target_port != Some(IntOrString::String(wrong.to_owned()))
            || target_port(workload, entry) != TargetPort::Missing
        {
            continue;
        }
        let mut same = declared.iter().filter(|p| same_protocol(p, entry));
        let (Some(only), None) = (same.next(), same.next()) else {
            continue;
        };
        entry.target_port = Some(IntOrString::Int(only.container_port));
        changed = true;
    }
    if !changed {
        return None;
    }
    object.metadata.managed_fields = None;
    object.status = None;
    Some(PlanRequest {
        changes: vec![Change::Edit {
            resource: zeabur_plan::ResourceRef {
                group: String::new(),
                version: "v1".to_owned(),
                resource: "services".to_owned(),
            },
            name: endpoint.clone(),
            yaml: serde_json::to_string_pretty(&object).ok()?,
            base: None,
            spec_only: false,
        }],
    })
}
