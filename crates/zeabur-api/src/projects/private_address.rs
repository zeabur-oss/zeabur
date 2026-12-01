//! The private address of a workload that has none: the `ClusterIP` Service
//! `GET /projects/{p}/services/{kind}/{name}/private-address?port=` makes, as `kubectl expose`
//! would.
//!
//! Nothing is written. The client plans the object as a new object (`create`), and shows the
//! same YAML in a `kubectl apply` command for a person who would rather run it.
//!
//! - **Name.** The workload's name, as a Service name: a DNS label that starts with a letter, so
//!   `api.worker` is `api-worker`, a name that starts with a digit gets `svc-` and a name past 63
//!   characters is cut.
//! - **Selector.** The workload's `matchLabels`. A Job, a CronJob and a selector with
//!   `matchExpressions` are refused: the Service would select the wrong pods or none.
//! - **Ports.** The chosen port first, then every other port the containers declare. With more than
//!   one port each is named, as Kubernetes asks.
//! - **Label.** `app.kubernetes.io/name`, so deleting the service deletes the Service too, unless
//!   the workload's name is too long for a label value.

use std::collections::BTreeMap;

use axum::extract::{RawQuery, State};
use serde::Serialize;
use utoipa::ToSchema;
use zeabur_core::problem::{Kind, Problem};
use zeabur_kube::k8s_openapi::api::core::v1::{
    Container, ContainerPort, Service as KubeService, ServicePort, ServiceSpec,
};
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_kube::k8s_openapi::apimachinery::pkg::util::intstr::IntOrString;
use zeabur_model::WorkloadKind;
use zeabur_plan::SERVICE_LABEL;

use crate::error::{ApiError, Problems, project_read, read_problem};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};
use crate::projects::snapshot;

/// The longest Kubernetes name of a Service, and the longest label value.
const LABEL_MAX: usize = 63;

/// The query of [`get`] (for the description; parsed by hand like the other queries).
#[expect(
    dead_code,
    reason = "describes the parameter in the OpenAPI document; parsed by hand"
)]
#[derive(Debug, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub(crate) struct PrivateAddressQuery {
    /// The port the app answers on, 1 to 65535.
    port: i32,
}

/// The Service that gives a workload a private address.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PrivateAddress {
    /// The address inside the cluster: `<service>.<namespace>.svc:<port>`.
    pub address: String,
    /// The Service to create.
    #[schema(value_type = Object)]
    pub object: KubeService,
    /// The Service as YAML.
    pub yaml: String,
    /// A `kubectl apply` command that makes the same Service from `yaml`.
    pub command: String,
    /// The other ports the containers declare, which the Service also has, as `8080` or
    /// `53/UDP`.
    pub also: Vec<String>,
}

/// A port a container declares, once per number and protocol.
fn declared(containers: &[Container]) -> Vec<&ContainerPort> {
    let mut seen = Vec::new();
    containers
        .iter()
        .flat_map(|c| c.ports.iter().flatten())
        .filter(|p| {
            let key = (p.container_port, protocol(p));
            let new = !seen.contains(&key);
            if new {
                seen.push(key);
            }
            new
        })
        .collect()
}

/// The protocol when it is not the default, `TCP`.
fn protocol(port: &ContainerPort) -> Option<&str> {
    port.protocol.as_deref().filter(|p| *p != "TCP")
}

/// The name of a Service for a workload, which must be a DNS label that starts with a letter.
fn service_name(workload: &str) -> String {
    let name = workload.replace('.', "-");
    let lettered = if name.starts_with(|c: char| c.is_ascii_lowercase()) {
        name
    } else {
        format!("svc-{name}")
    };
    let cut = lettered.chars().take(LABEL_MAX).collect::<String>();
    cut.trim_end_matches('-').to_owned()
}

/// `base`, or `base-2`, `base-3` and so on, the first that is not in `taken`; it joins `taken`.
fn free_name(taken: &mut Vec<String>, base: &str) -> String {
    let mut chosen = base.to_owned();
    let mut n = 2;
    while taken.contains(&chosen) {
        chosen = format!("{base}-{n}");
        n += 1;
    }
    taken.push(chosen.clone());
    chosen
}

/// A port to list: its declared name, number and protocol.
type Listed<'a> = (Option<&'a str>, i32, Option<&'a str>);

/// The Service's ports: `port` first, then the other declared ones.
fn service_ports(containers: &[Container], port: i32) -> Vec<ServicePort> {
    let declared = declared(containers);
    let chosen = declared
        .iter()
        .find(|p| p.container_port == port && protocol(p).is_none());
    let first: Listed<'_> = (chosen.and_then(|p| p.name.as_deref()), port, None);
    let rest = declared
        .iter()
        .filter(|p| !chosen.is_some_and(|c| std::ptr::eq(*c, **p)))
        .map(|p| (p.name.as_deref(), p.container_port, protocol(p)));
    let all: Vec<Listed<'_>> = std::iter::once(first).chain(rest).collect();
    let mut taken: Vec<String> = all
        .iter()
        .filter_map(|(name, ..)| name.map(str::to_owned))
        .collect();
    let several = all.len() > 1;
    all.into_iter()
        .map(|(name, number, protocol)| {
            let name = several.then(|| {
                name.map_or_else(
                    || {
                        let kind = protocol.map_or_else(|| "port".to_owned(), str::to_lowercase);
                        free_name(&mut taken, &format!("{kind}-{number}"))
                    },
                    str::to_owned,
                )
            });
            ServicePort {
                name,
                port: number,
                target_port: Some(IntOrString::Int(number)),
                protocol: protocol.map(str::to_owned),
                ..ServicePort::default()
            }
        })
        .collect()
}

/// The Service for `workload`, selecting `selector`.
fn build(
    workload: &str,
    containers: &[Container],
    selector: BTreeMap<String, String>,
    port: i32,
) -> KubeService {
    let labels = (workload.len() <= LABEL_MAX)
        .then(|| BTreeMap::from([(SERVICE_LABEL.to_owned(), workload.to_owned())]));
    KubeService {
        metadata: ObjectMeta {
            name: Some(service_name(workload)),
            labels,
            ..ObjectMeta::default()
        },
        spec: Some(ServiceSpec {
            type_: Some("ClusterIP".to_owned()),
            selector: Some(selector),
            ports: Some(service_ports(containers, port)),
            ..ServiceSpec::default()
        }),
        ..KubeService::default()
    }
}

fn refused(detail: String) -> ApiError {
    ApiError::from(Problem::new(Kind::Invalid, detail))
}

/// The ClusterIP Service that gives a workload a private address on one port, to plan as a new
/// object (`create`), with the same Service as YAML and a `kubectl apply` command. Nothing is
/// written.
#[utoipa::path(get, path = "/api/v1/projects/{project}/services/{kind}/{name}/private-address", tag = "services",
    operation_id = "getPrivateAddress",
    params(("project" = crate::rules::ProjectName, Path),
           ("kind" = String, Path, description = "deployment, statefulset or daemonset; any case"),
           ("name" = String, Path),
           PrivateAddressQuery),
    responses((status = 200, body = PrivateAddress), Problems<404>, Problems<422>))]
pub(crate) async fn get(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path((project, kind, name)): Path<(String, String, String)>,
    RawQuery(query): RawQuery,
) -> Result<Json<PrivateAddress>, ApiError> {
    let missing = || {
        ApiError::from(Problem::new(
            Kind::NotFound,
            format!("Project {project} has no {kind} named {name}, or you cannot see it."),
        ))
    };
    let workload_kind = WorkloadKind::parse(&kind).ok_or_else(missing)?;
    let port = form_urlencoded::parse(query.unwrap_or_default().as_bytes())
        .find(|(key, _)| key == "port")
        .and_then(|(_, value)| value.parse::<i32>().ok())
        .filter(|p| (1..=65535).contains(p))
        .ok_or_else(|| refused("The query needs a port, 1 to 65535.".to_owned()))?;
    let objects = cluster
        .namespace_workloads(&project)
        .await
        .map_err(|e| read_problem(e, &format!("project {project}"), project_read(&project)))?;
    let (snapshot, _) = snapshot(objects, (state.clock)());
    let workload = zeabur_graph::workloads(&snapshot)
        .into_iter()
        .find(|w| w.kind() == workload_kind && w.name() == name)
        .ok_or_else(missing)?;
    let selector = workload.selector().ok_or_else(|| {
        refused(format!(
            "A {kind} has no pod selector for a Service to use."
        ))
    })?;
    let labels = selector
        .match_labels
        .clone()
        .filter(|l| !l.is_empty())
        .filter(|_| selector.match_expressions.as_ref().is_none_or(Vec::is_empty))
        .ok_or_else(|| {
            refused(format!(
                "The pod selector of {name} has no matchLabels, or has matchExpressions, so a Service cannot copy it."
            ))
        })?;
    let containers: Vec<Container> = workload
        .pod_spec()
        .map_or_default(|spec| spec.containers.clone());
    let object = build(&name, &containers, labels, port);
    let yaml = serde_saphyr::to_string(&object).map_err(|e| {
        ApiError::from(Problem::new(
            Kind::Internal,
            format!("Zeabur could not write the Service as YAML: {e}"),
        ))
    })?;
    let also = declared(&containers)
        .into_iter()
        .filter(|p| p.container_port != port || protocol(p).is_some())
        .map(|p| {
            protocol(p).map_or_else(
                || p.container_port.to_string(),
                |protocol| format!("{}/{protocol}", p.container_port),
            )
        })
        .collect();
    Ok(Json(PrivateAddress {
        address: format!("{}.{project}.svc:{}", service_name(&name), port),
        command: format!("kubectl -n {project} apply -f - <<'EOF'\n{yaml}EOF"),
        object,
        yaml,
        also,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn container(ports: &[(Option<&str>, i32, Option<&str>)]) -> Container {
        Container {
            name: "app".to_owned(),
            ports: Some(
                ports
                    .iter()
                    .map(|(name, port, protocol)| ContainerPort {
                        name: name.map(str::to_owned),
                        container_port: *port,
                        protocol: protocol.map(str::to_owned),
                        ..ContainerPort::default()
                    })
                    .collect(),
            ),
            ..Container::default()
        }
    }

    fn selector() -> BTreeMap<String, String> {
        BTreeMap::from([("app".to_owned(), "web".to_owned())])
    }

    #[test]
    fn the_service_is_named_and_labelled_like_the_workload() {
        let service = build("web", &[], selector(), 8080);
        assert_eq!(service.metadata.name.as_deref(), Some("web"));
        assert_eq!(
            service.metadata.labels,
            Some(BTreeMap::from([(
                "app.kubernetes.io/name".to_owned(),
                "web".to_owned()
            )]))
        );
        let ports = service.spec.and_then(|s| s.ports).unwrap_or_default();
        assert_eq!(
            ports,
            [ServicePort {
                port: 8080,
                target_port: Some(IntOrString::Int(8080)),
                ..ServicePort::default()
            }]
        );
    }

    #[test]
    fn a_name_is_made_a_service_name() {
        assert_eq!(service_name("api.worker"), "api-worker");
        assert_eq!(service_name("1st"), "svc-1st");
        let long = format!("{}.b", "a".repeat(62));
        assert_eq!(service_name(&long), "a".repeat(62));
        let service = build(&long, &[], selector(), 80);
        assert_eq!(service.metadata.labels, None);
    }

    #[test]
    fn every_declared_port_follows_the_chosen_one_each_named() {
        let ports = service_ports(
            &[
                container(&[(Some("metrics"), 9090, None), (None, 5353, Some("UDP"))]),
                container(&[(None, 8080, Some("TCP"))]),
            ],
            8080,
        );
        let summary: Vec<_> = ports
            .iter()
            .map(|p| (p.name.as_deref(), p.port, p.protocol.as_deref()))
            .collect();
        assert_eq!(
            summary,
            [
                (Some("port-8080"), 8080, None),
                (Some("metrics"), 9090, None),
                (Some("udp-5353"), 5353, Some("UDP")),
            ]
        );
    }

    #[test]
    fn a_generated_port_name_avoids_the_declared_names() {
        let ports = service_ports(
            &[container(&[
                (None, 8080, None),
                (Some("port-8080"), 9090, None),
                (Some("port-8080-2"), 9091, None),
            ])],
            8080,
        );
        let names: Vec<_> = ports.iter().filter_map(|p| p.name.as_deref()).collect();
        assert_eq!(names, ["port-8080-3", "port-8080", "port-8080-2"]);
    }

    #[test]
    fn a_port_the_containers_do_not_declare_comes_first() {
        let ports = service_ports(&[container(&[(None, 80, None)])], 3000);
        assert_eq!(ports.iter().map(|p| p.port).collect::<Vec<_>>(), [3000, 80]);
    }
}
