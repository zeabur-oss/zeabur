//! The port a container listens on, moved from one number to another: what a person means by
//! "the app listens on 3000, not 8080".
//!
//! - **The port** is a TCP one: an entry of another protocol with the same number is left alone, in
//!   the container and in the Services.
//! - **The container** declares `to` where it declared `from`, or adds it when it declares neither.
//!   When it declares `to` already, its entries are left as they are.
//! - **Its probes** (`httpGet`, `tcpSocket`, `grpc`) that check `from`, by number or by the name of
//!   an entry that declares it, check `to`.
//! - **`PORT`** is set to `to` in the container's own `env`, which wins over every import
//!   [k8s-env], so no import has to be found or changed.
//! - **Each Service** that sends traffic to `from` on its pods (`targetPort`, or `port` without
//!   one), or by the name of such an entry, sends it to `to`. The Service's own `port` stays, so
//!   its address and the routes to it do not change.
//!
//! [k8s-env]: https://kubernetes.io/docs/tasks/inject-data-application/define-environment-variable-container/#using-environment-variables-inside-of-your-config

use std::collections::{BTreeMap, BTreeSet};

use k8s_openapi::api::core::v1::{Container, ContainerPort, Probe, Service as KubeService};
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use k8s_openapi::apimachinery::pkg::util::intstr::IntOrString;
use serde_json::json;
use zeabur_graph::{Workload, WorkloadPods};
use zeabur_model::{Message, WorkloadRef};

use crate::json::{add, replace, test};
use crate::plan::{ErrorKind, PlanError, Planner, error, refusal, to_json};
use crate::public_port::service_target;
use crate::rules::{EnvEdit, EnvSource};

fn selects(selector: &BTreeMap<String, String>, meta: &ObjectMeta) -> bool {
    selector
        .iter()
        .all(|(key, value)| meta.labels.as_ref().and_then(|l| l.get(key)) == Some(value))
}

/// Whether a port entry is TCP, which is the protocol when it names none. The port that moves is a
/// TCP one: a UDP or SCTP port with the same number is another port.
fn is_tcp(protocol: Option<&str>) -> bool {
    matches!(protocol, None | Some("TCP"))
}

/// Whether a port a probe or Service names is the one being moved: its number, or the name of an
/// entry that declares it.
fn is_moved(port: &IntOrString, from: i32, names: &[String]) -> bool {
    match port {
        IntOrString::Int(number) => *number == from,
        IntOrString::String(name) => names.contains(name),
    }
}

/// The probes of `container` with where each checks its port: the probe's field, the handler's
/// field and the port.
fn probe_ports(container: &Container) -> Vec<(&'static str, &'static str, IntOrString)> {
    let probes: [(&str, &Option<Probe>); 3] = [
        ("livenessProbe", &container.liveness_probe),
        ("readinessProbe", &container.readiness_probe),
        ("startupProbe", &container.startup_probe),
    ];
    let mut ports = Vec::new();
    for (field, probe) in probes {
        let Some(probe) = probe else { continue };
        if let Some(http) = &probe.http_get {
            ports.push((field, "httpGet", http.port.clone()));
        }
        if let Some(tcp) = &probe.tcp_socket {
            ports.push((field, "tcpSocket", tcp.port.clone()));
        }
        if let Some(grpc) = &probe.grpc {
            ports.push((field, "grpc", IntOrString::Int(grpc.port)));
        }
    }
    ports
}

#[expect(
    clippy::multiple_inherent_impl,
    reason = "the planner's change kinds are split across modules by area"
)]
impl Planner<'_> {
    pub(crate) fn port(
        &mut self,
        reference: &WorkloadRef,
        container: Option<&str>,
        from: i32,
        to: i32,
    ) -> Result<(), PlanError> {
        if !(1..=65535).contains(&to) || from == to {
            return Err(error(
                ErrorKind::BadRequest,
                "invalid_port",
                format!("{to} is not a port to move {from} to."),
            ));
        }
        let found = self.editable_workload(reference)?;
        let target = self.container(found, reference, container)?;
        let name = target.name.clone();
        let (index, at) = self.container_slot(found, &target)?;
        let names = self.move_declared(index, &at, from, to)?;
        let current = self.container_now(index, &at)?;
        for (probe, handler, port) in probe_ports(&current) {
            if !is_moved(&port, from, &names) {
                continue;
            }
            let field = format!("{at}/{probe}/{handler}/port");
            self.patch(
                index,
                vec![test(&field, json!(port)), replace(&field, json!(to))],
            )?;
        }
        let port = EnvEdit::set("PORT", EnvSource::Value(to.to_string()));
        self.env(reference, Some(&name), &[port])?;
        self.move_target_ports(reference, from, to, &names)
    }

    /// The container at `at` in object `index` as the earlier changes of this request left it.
    #[expect(
        clippy::disallowed_methods,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    fn container_now(&self, index: usize, at: &str) -> Result<Container, PlanError> {
        let value = self.current(index).pointer(at).cloned().unwrap_or_default();
        serde_json::from_value(value).map_err(|e| {
            error(
                ErrorKind::BadRequest,
                "invalid_container",
                format!("The container is not valid: {e}."),
            )
        })
    }

    /// Declares `to` where the container declared `from`, or adds it; nothing changes when it
    /// declares `to` already. Returns the names of the entries that declared `from`, which a probe
    /// or Service may use instead of the number.
    fn move_declared(
        &mut self,
        index: usize,
        at: &str,
        from: i32,
        to: i32,
    ) -> Result<Vec<String>, PlanError> {
        let declared = self.container_now(index, at)?.ports;
        let entries = declared
            .iter()
            .flatten()
            .filter(|e| is_tcp(e.protocol.as_deref()));
        let moved: Vec<usize> = declared
            .iter()
            .flatten()
            .enumerate()
            .filter(|(_, e)| is_tcp(e.protocol.as_deref()) && e.container_port == from)
            .map(|(position, _)| position)
            .collect();
        let names = entries
            .clone()
            .filter(|entry| entry.container_port == from)
            .filter_map(|entry| entry.name.clone())
            .collect();
        if entries.clone().any(|entry| entry.container_port == to) {
            return Ok(names);
        }
        let mut operations: Vec<_> = moved
            .iter()
            .flat_map(|position| {
                let field = format!("{at}/ports/{position}/containerPort");
                [test(&field, json!(from)), replace(&field, json!(to))]
            })
            .collect();
        if moved.is_empty() {
            let port = ContainerPort {
                container_port: to,
                ..ContainerPort::default()
            };
            operations.push(match declared {
                Some(_) => add(&format!("{at}/ports/-"), to_json(&port)?),
                None => add(&format!("{at}/ports"), to_json(&[port])?),
            });
        }
        self.patch(index, operations)?;
        Ok(names)
    }

    /// Every Service as the plan leaves it: those in the snapshot as the earlier changes of this
    /// request left them, and those the request creates.
    fn planned_services(&self) -> Vec<KubeService> {
        let planned = |name: &str| {
            let target = service_target(name);
            let working = self.objects.iter().find(|w| w.target == target)?;
            serde_json::from_value::<KubeService>(working.current.clone()).ok()
        };
        let snapshot = &self.input.snapshot.services;
        let known = |name: &str| {
            snapshot
                .iter()
                .any(|s| s.metadata.name.as_deref() == Some(name))
        };
        let mut services: Vec<KubeService> = snapshot
            .iter()
            .map(|s| {
                planned(s.metadata.name.as_deref().unwrap_or_default()).unwrap_or_else(|| s.clone())
            })
            .collect();
        services.extend(
            self.objects
                .iter()
                .filter(|w| w.target.kind == "Service" && !known(&w.target.name))
                .filter_map(|w| planned(&w.target.name)),
        );
        services
    }

    /// The workloads whose pod templates match a Service's selector.
    fn selected_by(&self, selector: &BTreeMap<String, String>) -> Vec<WorkloadRef> {
        self.workloads()
            .iter()
            .copied()
            .filter(
                |workload| !matches!(workload, Workload::Job(job) if crate::tasks::finished(job)),
            )
            .filter(|workload| {
                workload
                    .pod_template()
                    .and_then(|t| t.metadata.as_ref())
                    .is_some_and(|meta| selects(selector, meta))
            })
            .map(Workload::reference)
            .collect()
    }

    /// Sends the traffic of each Service that selects `reference` and checks `from` to `to`. A
    /// target number is the same for every pod a Service selects, so a Service that selects another
    /// workload or a replica without a known workload is refused.
    fn move_target_ports(
        &mut self,
        reference: &WorkloadRef,
        from: i32,
        to: i32,
        port_names: &[String],
    ) -> Result<(), PlanError> {
        let snapshot = self.input.snapshot;
        let pods = WorkloadPods::new(snapshot);
        let owned: BTreeSet<_> = self
            .workloads()
            .iter()
            .flat_map(|&workload| pods.of(workload))
            .filter_map(|pod| pod.metadata.name.as_deref())
            .collect();
        let standalone: Vec<_> = snapshot
            .pods
            .iter()
            .filter_map(|pod| {
                let phase = pod.status.as_ref().and_then(|s| s.phase.as_deref());
                let name = pod.metadata.name.as_deref()?;
                (!matches!(phase, Some("Succeeded" | "Failed")) && !owned.contains(name))
                    .then_some((name, &pod.metadata))
            })
            .collect();
        for service in self.planned_services() {
            let selector = service.spec.as_ref().and_then(|s| s.selector.as_ref());
            let Some(selector) = selector.filter(|s| !s.is_empty()) else {
                continue;
            };
            let name = service.metadata.name.clone().unwrap_or_default();
            let mut operations = Vec::new();
            let ports = service.spec.iter().flat_map(|s| s.ports.iter().flatten());
            for (position, port) in ports.enumerate() {
                if !is_tcp(port.protocol.as_deref()) {
                    continue;
                }
                let field = format!("/spec/ports/{position}/targetPort");
                match &port.target_port {
                    Some(target) if is_moved(target, from, port_names) => {
                        operations.push(test(&field, json!(target)));
                        operations.push(replace(&field, json!(to)));
                    }
                    None if port.port == from => operations.push(add(&field, json!(to))),
                    _ => {}
                }
            }
            if operations.is_empty() {
                continue;
            }
            let selected = self.selected_by(selector);
            if !selected.contains(reference) {
                continue;
            }
            if selected.len() > 1 {
                return Err(error(
                    ErrorKind::Conflict,
                    "shared_service",
                    format!(
                        "Service {name} also sends traffic to other workloads, so its target port cannot follow this one."
                    ),
                ));
            }
            if let Some(&(replica, _)) = standalone.iter().find(|(_, meta)| selects(selector, meta))
            {
                return Err(refusal(
                    ErrorKind::Conflict,
                    "shared_service",
                    format!(
                        "Service {name} also sends traffic to replica {replica}, so its target port cannot change."
                    ),
                    Message::new("problem.summary.port.shared")
                        .with("service", name)
                        .with("replica", replica),
                    Message::new("problem.port.fix.shared"),
                ));
            }
            Self::refuse_managed(&service.metadata, "Service", &name)?;
            let index = self.working(service_target(&name), to_json(&service)?);
            self.patch(index, operations)?;
        }
        Ok(())
    }
}
