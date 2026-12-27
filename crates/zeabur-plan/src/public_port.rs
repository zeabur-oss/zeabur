//! A port of a workload open to the internet, without a domain: a `LoadBalancer` Service
//! [k8s-lb].
//!
//! - **One Service per port and protocol**, named `<service>-public-<port>`, with `-udp` or `-sctp`
//!   after it when the port is not TCP, with the selector and the port of the workload's Service.
//!   Its `port` is the external port, the Service port unless the change names another; its
//!   `targetPort` is the one of the workload's Service. On k3s and RKE2, `ServiceLB` gives it the
//!   nodes' addresses and listens on the external port on each node [k3s-servicelb]. Another load
//!   balancer controller gives it its own address. When the port is already in use on the nodes,
//!   the Service waits without an address.
//! - **It goes with the service.** It selects only the service's pods, so deleting the service
//!   offers it too.
//! - **Closing** deletes the Service that opens the port on the protocol asked for, and only one
//!   this module would have made ([`zeabur_graph::opened_port`]).
//!
//! [k8s-lb]: https://kubernetes.io/docs/concepts/services-networking/service/#loadbalancer
//! [k3s-servicelb]: https://docs.k3s.io/networking/networking-services#service-load-balancer

use std::collections::{BTreeMap, BTreeSet};

use k8s_openapi::api::core::v1::{Service as KubeService, ServicePort, ServiceSpec};
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use k8s_openapi::apimachinery::pkg::util::intstr::IntOrString;
use zeabur_model::kernel::dns::is_dns_label;
pub use zeabur_model::kernel::names::public_service_name;
use zeabur_model::{Health, LocalObjectRef, Message, RelationKind, TransportProtocol, WorkloadRef};

use crate::change::{PublicPortChange, Target, Warning};
use crate::image_service::refused;
use crate::plan::{ErrorKind, PlanError, Planner, Working, refusal, to_json};
use crate::rules::{LABEL_SERVICE, service_labels};

pub(crate) fn service_target(name: &str) -> Target {
    Target {
        api_version: "v1".to_owned(),
        kind: "Service".to_owned(),
        plural: "services".to_owned(),
        name: name.to_owned(),
    }
}

fn is_load_balancer(object: &KubeService) -> bool {
    object
        .spec
        .as_ref()
        .and_then(|s| s.type_.as_deref())
        .is_some_and(|t| t == "LoadBalancer")
}

fn protocol(port: &ServicePort) -> TransportProtocol {
    TransportProtocol::of(port.protocol.as_deref())
}

/// A copy of `port` on `external`, without its node port, which Kubernetes assigns again.
fn port_entry(port: &ServicePort, external: i32) -> ServicePort {
    ServicePort {
        port: external,
        name: port.name.clone(),
        protocol: port.protocol.clone(),
        app_protocol: port.app_protocol.clone(),
        // Without `targetPort`, Kubernetes targets `port`, which is the external port here.
        target_port: port
            .target_port
            .clone()
            .or_else(|| (external != port.port).then_some(IntOrString::Int(port.port))),
        ..ServicePort::default()
    }
}

/// The `LoadBalancer` copy of a Service port, labelled with the workload it opens.
///
/// [k8s-lb-nodeport]: https://kubernetes.io/docs/concepts/services-networking/service/#load-balancer-nodeport-allocation
fn public_service(
    name: &str,
    namespace: &str,
    workload: &str,
    selector: &BTreeMap<String, String>,
    port: ServicePort,
) -> KubeService {
    KubeService {
        metadata: ObjectMeta {
            name: Some(name.to_owned()),
            namespace: Some(namespace.to_owned()),
            labels: Some(service_labels(workload)),
            ..ObjectMeta::default()
        },
        spec: Some(ServiceSpec {
            type_: Some("LoadBalancer".to_owned()),
            // A node port as well, so the port is reachable on a cluster whose load balancer
            // gives no address, whatever the cluster's default [k8s-lb-nodeport].
            allocate_load_balancer_node_ports: Some(true),
            selector: Some(selector.clone()),
            ports: Some(vec![port]),
            ..ServiceSpec::default()
        }),
        ..KubeService::default()
    }
}

#[expect(
    clippy::multiple_inherent_impl,
    reason = "the planner's change kinds are split across modules by area"
)]
impl<'a> Planner<'a> {
    pub(crate) fn public_port(&mut self, change: &PublicPortChange) -> Result<(), PlanError> {
        let reference = &change.workload;
        let found = self.workload(reference)?;
        Self::refuse_managed(found.meta(), reference.kind.as_str(), &reference.name)?;
        let opened = self.opened(change);
        if change.remove {
            return self.close_public_port(change, opened);
        }
        let name = public_service_name(&change.service, change.port, change.protocol);
        if change.external.is_some_and(|p| !(1..=65535).contains(&p)) {
            return Err(refused("invalid_port", "A port is 1 to 65535.", "external"));
        }
        if let Some(existing) = opened.or_else(|| self.kube_service(&name)) {
            if let Some(refused) = Self::other_protocol_open(change, existing) {
                return Err(refused);
            }
            let existing = existing.metadata.name.clone().unwrap_or_default();
            return Err(refusal(
                ErrorKind::Conflict,
                "already_public",
                format!("A Service named {existing} already exists."),
                Message::new("problem.summary.publicPort.alreadyPublic").with("name", existing),
                Message::new("problem.publicPort.fix.alreadyPublic"),
            ));
        }
        if !is_dns_label(&name) {
            return Err(refusal(
                ErrorKind::BadRequest,
                "name_too_long",
                format!("{name} is longer than the 63 characters a Service name can have."),
                Message::new("problem.summary.publicPort.nameTooLong").with("name", name),
                Message::new("problem.publicPort.fix.nameTooLong"),
            ));
        }
        let unknown = || {
            let port = change.protocol.label(change.port);
            refusal(
                ErrorKind::NotFound,
                "unknown_port",
                format!("Service {} has no port {port}.", change.service),
                Message::new("problem.summary.publicPort.unknownPort").with("port", port),
                Message::new("problem.publicPort.fix.unknownPort"),
            )
        };
        let source = self.kube_service(&change.service).ok_or_else(unknown)?;
        let spec = source.spec.as_ref().ok_or_else(unknown)?;
        let port = spec
            .ports
            .iter()
            .flatten()
            .find(|p| p.port == change.port && protocol(p) == change.protocol)
            .ok_or_else(unknown)?;
        let Some(selector) = spec.selector.as_ref().filter(|s| !s.is_empty()) else {
            return Err(refusal(
                ErrorKind::Invalid,
                "no_selector",
                format!(
                    "Service {} selects no pods, so a copy of it would reach nothing.",
                    change.service
                ),
                Message::new("problem.summary.publicPort.noSelector")
                    .with("service", change.service.clone()),
                Message::new("problem.publicPort.fix.noSelector"),
            ));
        };
        let external = change.external.unwrap_or(change.port);
        let entry = port_entry(port, external);
        self.public_port_impact(change, &change.service)?;
        self.refuse_taken(&entry)?;
        let body = public_service(
            &name,
            &self.input.snapshot.namespace,
            &reference.name,
            selector,
            entry,
        );
        self.objects.push(Working {
            target: service_target(&name),
            original: None,
            current: to_json(&body)?,
            operations: Vec::new(),
            deleted: false,
        });
        Ok(())
    }

    fn public_port_impact(
        &mut self,
        change: &PublicPortChange,
        service: &str,
    ) -> Result<(), PlanError> {
        let object = LocalObjectRef::of::<KubeService>(service);
        let selected: BTreeSet<_> = self
            .evidence
            .relations_to(&object)
            .filter(|r| r.kind == RelationKind::Selector)
            .map(|r| (r.workload.kind, r.workload.name.as_str()))
            .collect();
        if !selected.contains(&(change.workload.kind, change.workload.name.as_str())) {
            return Err(refusal(
                ErrorKind::Invalid,
                "service_mismatch",
                format!(
                    "Service {service} doesn't select {}. Choose a port of that workload.",
                    change.workload.name
                ),
                Message::new("problem.summary.publicPort.mismatch")
                    .with("service", service)
                    .with("name", change.workload.name.clone()),
                Message::new("problem.publicPort.fix.noSelector"),
            ));
        }
        for service in &self.project.services {
            let workload = &service.workload;
            if !selected.contains(&(workload.kind, workload.name.as_str())) {
                continue;
            }
            let workload = WorkloadRef {
                kind: workload.kind,
                name: workload.name.clone(),
            };
            self.impact.insert(workload.clone());
            if change.remove {
                continue;
            }
            let data_store = service.data_store;
            self.warnings.push(Warning::PublicPort {
                workload,
                port: change.external.unwrap_or(change.port),
                protocol: change.protocol,
                data_store,
                health: if data_store.is_some() {
                    Health::Fail
                } else {
                    Health::Warn
                },
            });
        }
        Ok(())
    }

    /// Refuses `port` when another `LoadBalancer` Service of the project is open on it.
    fn refuse_taken(&self, port: &ServicePort) -> Result<(), PlanError> {
        let taken = self.input.snapshot.services.iter().any(|s| {
            is_load_balancer(s)
                && s.spec
                    .iter()
                    .flat_map(|spec| spec.ports.iter().flatten())
                    .any(|p| p.port == port.port && protocol(p) == protocol(port))
        });
        if !taken {
            return Ok(());
        }
        let port = protocol(port).label(port.port);
        Err(refusal(
            ErrorKind::Conflict,
            "port_taken",
            format!("Another Service of this project is already open on port {port}."),
            Message::new("problem.summary.publicPort.portTaken").with("port", port),
            Message::new("problem.publicPort.fix.portTaken"),
        ))
    }

    /// The refusal while `existing`, which has the name of the port of `change`, opens the same
    /// number on another protocol: v0.3 named the ports of every protocol alike.
    fn other_protocol_open(change: &PublicPortChange, existing: &KubeService) -> Option<PlanError> {
        let opened = zeabur_graph::opened_port(existing)?;
        (opened.protocol != change.protocol).then(|| {
            let port = opened.protocol.label(opened.port);
            refusal(
                ErrorKind::Conflict,
                "other_protocol_open",
                format!("Port {port} is open and has the name that this port needs."),
                Message::new("problem.summary.publicPort.otherProtocolOpen")
                    .with("port", port.clone()),
                Message::new("problem.publicPort.fix.otherProtocolOpen").with("port", port),
            )
        })
    }

    /// The Service that opens the port of `change` on its protocol.
    fn opened(&self, change: &PublicPortChange) -> Option<&'a KubeService> {
        self.input.snapshot.services.iter().find(|object| {
            zeabur_graph::opened_port(object).is_some_and(|opened| {
                opened.service == change.service
                    && opened.port == change.port
                    && opened.protocol == change.protocol
            })
        })
    }

    fn close_public_port(
        &mut self,
        change: &PublicPortChange,
        opened: Option<&KubeService>,
    ) -> Result<(), PlanError> {
        let Some(object) = opened.filter(|object| {
            crate::made_for(
                &object.metadata,
                None,
                Some((LABEL_SERVICE, &change.workload.name)),
            )
        }) else {
            let port = change.protocol.label(change.port);
            return Err(refusal(
                ErrorKind::NotFound,
                "not_public",
                format!(
                    "Port {port} of {} is not open to the internet.",
                    change.service
                ),
                Message::new("problem.summary.publicPort.notPublic").with("port", port),
                Message::new("problem.publicPort.fix.notPublic"),
            ));
        };
        let name = object.metadata.name.clone().unwrap_or_default();
        self.public_port_impact(change, &name)?;
        let object = to_json(object)?;
        self.objects.push(Working {
            target: service_target(&name),
            original: Some(object.clone()),
            current: object,
            operations: Vec::new(),
            deleted: true,
        });
        Ok(())
    }

    pub(crate) fn kube_service(&self, name: &str) -> Option<&'a KubeService> {
        self.input
            .snapshot
            .services
            .iter()
            .find(|s| s.metadata.name.as_deref() == Some(name))
    }
}
