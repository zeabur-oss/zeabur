//! The way traffic travels to a service, hop by hop ([`zeabur_gaps::trace`]): each domain and
//! each private address, from DNS to a ready pod, with what was expected and what was seen.
//!
//! The trace is its own read: it looks the domains up from where Zeabur runs and lists the
//! cluster's ingress controllers, `IngressClasses` and the namespace's cert-manager `Certificates`,
//! which a polled document should not pay for. The first hop that fails on each address becomes a
//! diagnosis, with a plan where Zeabur can write the fix: a Service whose `targetPort` names no
//! port of the containers, when the containers declare exactly one, is pointed at it.

use axum::extract::State;
use gateway_api::httproutes::HttpRoute;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use zeabur_gaps::{Certificates, TraceInput};
use zeabur_kube::ResourceRef;
use zeabur_kube::k8s_openapi::apimachinery::pkg::util::intstr::IntOrString;
use zeabur_model::{Diagnosis, HopStatus, HopStep, RouteTrace, Service, WorkloadKind, id};
use zeabur_plan::{Change, PlanRequest};

use crate::error::{ApiError, Problems};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};
use crate::projects::{ProjectRead, not_found};
use crate::views::UnreadableView;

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
    /// The first failed hop of each address, as a diagnosis, once per cause.
    pub diagnoses: Vec<Diagnosis>,
    /// Reads the person was refused; hops that needed them are unknown.
    pub unreadable: Vec<UnreadableView>,
    /// The addresses the project's Ingresses are served on: where a new domain's DNS should
    /// point. Empty when no Ingress has an address in its status.
    pub ingress_addresses: Vec<String>,
}

fn certificates() -> ResourceRef {
    ResourceRef::new("cert-manager.io", "v1", "certificates", "Certificate")
}

fn challenges() -> ResourceRef {
    ResourceRef::new("acme.cert-manager.io", "v1", "challenges", "Challenge")
}

/// The conditions of a cert-manager `Certificate`, as far as `ready` reads them.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Conditioned {
    status: ConditionStatus,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct ConditionStatus {
    conditions: Vec<Condition>,
}

#[derive(Deserialize)]
struct Condition {
    #[serde(rename = "type")]
    type_: String,
    status: String,
}

/// Whether the Certificate has the condition `Ready` set to `True`. `certificate` is a raw wire
/// format and an edge: `zeabur_gaps::TraceInput` takes the cert-manager objects as JSON.
fn ready(certificate: &serde_json::Value) -> bool {
    Conditioned::deserialize(certificate).is_ok_and(|c| {
        c.status
            .conditions
            .iter()
            .any(|c| c.type_ == "Ready" && c.status == "True")
    })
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
    let cluster = cluster.as_ref();
    let read = crate::projects::read(cluster, &project, (state.clock)()).await?;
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

/// The trace of `service`, read from `read` and the reads only a trace makes.
pub(crate) async fn of_service(
    state: &AppState,
    cluster: &dyn zeabur_kube::Cluster,
    read: &ProjectRead,
    service: &Service,
) -> Result<ServiceTrace, ApiError> {
    let project = &read.document.project.namespace;
    let mut unreadable = read.document.unreadable.clone();
    let refused = unreadable.len();
    let classes = crate::gaps::ingress_class_facts(cluster, &mut unreadable).await?;
    let classes_readable = unreadable.len() == refused;
    let components = crate::incidents::components(cluster, &mut unreadable).await?;
    // The listed objects are JSON for `zeabur_gaps::TraceInput`, which reads them itself.
    let resource = certificates();
    let listed = match cluster.list_objects(&resource, Some(project)).await {
        Ok(Some(objects)) => Some(
            objects
                .into_iter()
                .filter_map(|o| serde_json::to_value(o).ok())
                .collect::<Vec<_>>(),
        ),
        Ok(None) => None,
        Err(error) => {
            let refusal = error
                .into_unreadable(&resource.key())
                .map_err(|other| ApiError::from(other.into_problem("Certificates")))?;
            unreadable.push(refusal.into());
            Some(Vec::new())
        }
    };
    let certificate_refused = unreadable.iter().any(|u| u.resource == resource.key());
    let certificates = match &listed {
        _ if certificate_refused => Certificates::Unreadable,
        Some(listed) => Certificates::Listed(listed),
        None => Certificates::NotInstalled,
    };
    // The challenges say what an issuing certificate waits for; read only while one is.
    let mut challenge_values = Vec::new();
    if let Certificates::Listed(listed) = certificates
        && listed.iter().any(|c| !ready(c))
    {
        let resource = challenges();
        match cluster.list_objects(&resource, Some(project)).await {
            Ok(Some(objects)) => {
                challenge_values = objects
                    .into_iter()
                    .filter_map(|o| serde_json::to_value(o).ok())
                    .collect();
            }
            Ok(None) => {}
            Err(error) => {
                let refusal = error
                    .into_unreadable(&resource.key())
                    .map_err(|other| ApiError::from(other.into_problem("Challenges")))?;
                unreadable.push(refusal.into());
            }
        }
    }
    let readable = |resource: &str| {
        !read
            .document
            .unreadable
            .iter()
            .any(|u| u.resource == resource)
    };
    let http_routes: Vec<HttpRoute> = read
        .http_routes
        .iter()
        .filter_map(|route| serde_json::from_value(route.clone()).ok())
        .collect();
    let mut input = TraceInput {
        snapshot: &read.snapshot,
        http_routes: &http_routes,
        classes: classes_readable.then_some(classes.as_slice()),
        components: components.as_deref(),
        certificates,
        challenges: &challenge_values,
        resolved: &std::collections::BTreeMap::new(),
        services_readable: readable("services"),
        secrets_readable: readable("secrets"),
    };
    let names = zeabur_gaps::names_to_resolve(&input, service);
    let resolved = crate::resolve::all(state.resolver.as_ref(), names).await;
    input.resolved = &resolved;
    let traces = zeabur_gaps::trace(&input, service);
    let diagnoses = zeabur_gaps::trace_diagnoses(&traces, service);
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
        unreadable,
        ingress_addresses: zeabur_gaps::ingress_addresses(&read.snapshot),
    })
}

/// The plan that fixes the first failed hop of `trace`, where Zeabur can write one: a target port
/// pointed at the one port the containers declare.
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
    let ports: Vec<i32> = workload
        .pod_spec()?
        .containers
        .iter()
        .flat_map(|c| c.ports.iter().flatten().map(|p| p.container_port))
        .collect();
    let [port] = ports.as_slice() else {
        return None;
    };
    let mut object = read
        .snapshot
        .services
        .iter()
        .find(|s| s.metadata.name.as_deref() == Some(endpoint.as_str()))?
        .clone();
    let mut changed = false;
    for entry in object.spec.as_mut()?.ports.iter_mut().flatten() {
        let target = match &entry.target_port {
            Some(IntOrString::Int(n)) => n.to_string(),
            Some(IntOrString::String(name)) => name.clone(),
            None => entry.port.to_string(),
        };
        if target == wrong {
            entry.target_port = Some(IntOrString::Int(*port));
            changed = true;
        }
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
            spec_only: false,
        }],
    })
}
