//! A port of a workload open to the internet, without a domain: a `LoadBalancer` Service
//! [k8s-lb].
//!
//! - **One Service per port**, named `<service>-public-<port>`, with the selector and the port of
//!   the workload's Service. Its `port` is the external port, the Service port unless the change
//!   names another; its `targetPort` is the one of the workload's Service. On k3s and RKE2,
//!   `ServiceLB` gives it the nodes' addresses and listens on the external port on each node
//!   [k3s-servicelb]. Another load balancer controller gives it its own address. When the port is
//!   already in use on the nodes, the Service waits without an address.
//! - **A list of allowed addresses** (`loadBalancerSourceRanges`) turns the node port off:
//!   kube-proxy never checks the list there [kube-proxy-sources]. Without a node port, traffic
//!   comes in only through an address of the load balancer, where kube-proxy checks it, and through
//!   k3s's `ServiceLB` pods, which check it themselves [klipper-lb]. kube-proxy reads only the
//!   entries of the Service's own IP family, and with none it lets everyone in, so an entry of the
//!   other family is refused. The change is refused on a cluster that may ignore the list
//!   ([`ClusterInputs::source_ranges`](crate::ClusterInputs)).
//! - **It goes with the service.** It selects only the service's pods, so deleting the service
//!   offers it too. For a database or object store, the operator's object owns it, and the garbage
//!   collector deletes it [k8s-gc].
//! - **Opening it again** changes the external port and the allowed addresses.
//! - **Closing** deletes the Service, and only one this module would have made: a `LoadBalancer`
//!   Service with that name.
//!
//! [k8s-lb]: https://kubernetes.io/docs/concepts/services-networking/service/#loadbalancer
//! [k8s-gc]: https://kubernetes.io/docs/concepts/architecture/garbage-collection/#owners-dependents
//! [klipper-lb]: https://github.com/k3s-io/klipper-lb/blob/v0.4.18/entry
//! [kube-proxy-sources]: https://github.com/kubernetes/kubernetes/blob/v1.37.0/pkg/proxy/iptables/proxier.go
//! [k3s-servicelb]: https://docs.k3s.io/networking/networking-services#service-load-balancer

use std::collections::BTreeMap;

use k8s_openapi::api::core::v1::{Service as KubeService, ServicePort, ServiceSpec};
use k8s_openapi::apimachinery::pkg::apis::meta::v1::{ObjectMeta, OwnerReference};
use k8s_openapi::apimachinery::pkg::util::intstr::IntOrString;
use serde::Serialize;
#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
use serde_json::Value;
use zeabur_model::kernel::dns::is_dns_label;
pub use zeabur_model::kernel::names::public_service_name;
use zeabur_model::{Health, Message};

use crate::change::{PortOwner, PublicPortChange, RootRef, Target, Warning};
use crate::image_service::refused;
use crate::ip_limits;
use crate::json::{add, meta_of, read_at, remove, replace, test};
use crate::plan::{ErrorKind, PlanError, Planner, Words, Working, error, to_json};
use crate::rules::service_labels;

/// A refusal a client words from `summary` and `fix`.
fn refusal(
    kind: ErrorKind,
    code: &str,
    detail: String,
    summary: Message,
    fix: Message,
) -> PlanError {
    PlanError {
        words: Some(Box::new(Words { summary, fix })),
        ..error(kind, code, detail)
    }
}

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

/// The port's protocol; Kubernetes defaults it to `TCP`.
fn protocol(port: &ServicePort) -> &str {
    port.protocol.as_deref().unwrap_or("TCP")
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

/// What a public port is opened with, from the change and the Service it copies.
struct Opening<'s> {
    selector: &'s BTreeMap<String, String>,
    port: ServicePort,
    /// The addresses that may connect, as CIDR ranges; empty for any.
    source_ranges: Vec<String>,
    /// The IP families of the public Service.
    families: Vec<String>,
}

impl Opening<'_> {
    /// Only an open port gets a node port as well: it reaches a cluster whose load balancer gives
    /// no address, whatever the cluster's default [k8s-lb-nodeport], and no list of addresses
    /// holds on it.
    ///
    /// [k8s-lb-nodeport]: https://kubernetes.io/docs/concepts/services-networking/service/#load-balancer-nodeport-allocation
    const fn node_port(&self) -> bool {
        self.source_ranges.is_empty()
    }

    fn spec(&self) -> ServiceSpec {
        ServiceSpec {
            type_: Some("LoadBalancer".to_owned()),
            allocate_load_balancer_node_ports: Some(self.node_port()),
            load_balancer_source_ranges: (!self.source_ranges.is_empty())
                .then(|| self.source_ranges.clone()),
            selector: Some(self.selector.clone()),
            ports: Some(vec![self.port.clone()]),
            // The list holds for these families only, so the Service gets no other.
            ip_families: (!self.source_ranges.is_empty()).then(|| self.families.clone()),
            ..ServiceSpec::default()
        }
    }
}

/// Refuses an entry of `ranges` that the Services of `families` ignore: kube-proxy reads only the
/// entries of a Service's own family.
fn refuse_other_family(ranges: &[String], families: &[String]) -> Result<(), PlanError> {
    let of_family = |range: &String| {
        let family = if range.contains(':') { "IPv6" } else { "IPv4" };
        families.iter().any(|f| f == family)
    };
    let covered = |family: &String| {
        ranges
            .iter()
            .any(|range| range.contains(':') == (family == "IPv6"))
    };
    if ranges.is_empty() || (ranges.iter().all(of_family) && families.iter().all(covered)) {
        return Ok(());
    }
    Err(refused_ranges(
        "other_ip_family",
        format!(
            "The Service uses {}. Addresses of another IP version do not limit it.",
            families.join(" and ")
        ),
        Message::new("problem.summary.publicPort.otherFamily")
            .with("families", families.join(", ")),
        Message::new("problem.publicPort.fix.otherFamily"),
    ))
}

/// A refusal of the addresses that may connect.
fn refused_ranges(code: &str, detail: String, summary: Message, fix: Message) -> PlanError {
    PlanError {
        field: Some("sourceRanges".to_owned()),
        ..refusal(ErrorKind::Invalid, code, detail, summary, fix)
    }
}

/// The JSON Patch operations that turn the field `path` from `was` to `to`, testing `was` first.
#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
fn set<T: Serialize + PartialEq>(
    path: &str,
    was: Option<&T>,
    to: Option<&T>,
) -> Result<Vec<Value>, PlanError> {
    if was == to {
        return Ok(Vec::new());
    }
    let tested = was.map(to_json).transpose()?.map(|was| test(path, was));
    let edit = match to {
        Some(to) if was.is_some() => replace(path, to_json(to)?),
        Some(to) => add(path, to_json(to)?),
        None => remove(path),
    };
    Ok(tested.into_iter().chain([edit]).collect())
}

#[expect(
    clippy::multiple_inherent_impl,
    reason = "the planner's change kinds are split across modules by area"
)]
impl<'a> Planner<'a> {
    pub(crate) fn public_port(&mut self, change: &PublicPortChange) -> Result<(), PlanError> {
        let metadata = self.port_metadata(&change.owner)?;
        let name = public_service_name(&change.service, change.port);
        let existing = self.kube_service(&name);
        if change.remove {
            return self.close_public_port(change, &name, existing);
        }
        if change.external.is_some_and(|p| !(1..=65535).contains(&p)) {
            return Err(refused("invalid_port", "A port is 1 to 65535.", "external"));
        }
        if existing.is_some_and(|service| !is_load_balancer(service)) {
            return Err(refusal(
                ErrorKind::Conflict,
                "already_public",
                format!("A Service named {name} already exists."),
                Message::new("problem.summary.publicPort.alreadyPublic").with("name", name),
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
        let opening = self.opening(change, existing)?;
        self.refuse_taken(&name, &opening.port)?;
        let external = opening.port.port;
        let limited = !opening.source_ranges.is_empty();
        match existing {
            Some(service) => self.reopen(&name, service, &opening)?,
            None => self.created(
                service_target(&name),
                &KubeService {
                    metadata: ObjectMeta {
                        name: Some(name.clone()),
                        namespace: Some(self.input.snapshot.namespace.clone()),
                        ..metadata
                    },
                    spec: Some(opening.spec()),
                    ..KubeService::default()
                },
            )?,
        }
        if let PortOwner::Workload { workload } = &change.owner {
            self.impact.insert(workload.clone());
        }
        if !limited {
            self.warn_public(&change.owner, external);
        }
        Ok(())
    }

    /// The labels and owner of the Service that opens a port of `owner`, once `owner` is known to
    /// be there and to be Zeabur's to change.
    fn port_metadata(&self, owner: &PortOwner) -> Result<ObjectMeta, PlanError> {
        match owner {
            PortOwner::Workload { workload } => {
                let found = self.workload(workload)?;
                Self::refuse_managed(found.meta(), workload.kind.as_str(), &workload.name)?;
                Ok(ObjectMeta {
                    labels: Some(service_labels(&workload.name)),
                    ..ObjectMeta::default()
                })
            }
            PortOwner::Root { root } => Ok(ObjectMeta {
                owner_references: Some(vec![self.root_owner(root)?]),
                ..ObjectMeta::default()
            }),
        }
    }

    /// An owner reference to the operator's object, which the request read.
    fn root_owner(&self, root: &RootRef) -> Result<OwnerReference, PlanError> {
        let unknown = || {
            error(
                ErrorKind::NotFound,
                "unknown_object",
                format!(
                    "There is no {} named {}.",
                    root.resource.resource, root.name
                ),
            )
        };
        let object = self
            .input
            .reads
            .objects
            .iter()
            .find(|f| f.resource == root.resource && f.name == root.name)
            .map(|f| &f.object)
            .ok_or_else(unknown)?;
        let kind: String = read_at(object, "/kind")?.ok_or_else(unknown)?;
        let meta = meta_of(object)?;
        Self::refuse_managed(&meta, &kind, &root.name)?;
        Ok(OwnerReference {
            api_version: root.resource.api_version(),
            kind,
            name: root.name.clone(),
            uid: meta.uid.ok_or_else(unknown)?,
            ..OwnerReference::default()
        })
    }

    /// What `change` opens: the port of the Service it names, with that Service's selector.
    /// `existing` is the public Service, when the port is open already.
    fn opening(
        &self,
        change: &PublicPortChange,
        existing: Option<&KubeService>,
    ) -> Result<Opening<'a>, PlanError> {
        let unknown = || {
            refusal(
                ErrorKind::NotFound,
                "unknown_port",
                format!("Service {} has no port {}.", change.service, change.port),
                Message::new("problem.summary.publicPort.unknownPort")
                    .with("port", change.port.to_string()),
                Message::new("problem.publicPort.fix.unknownPort"),
            )
        };
        let source = self.kube_service(&change.service).ok_or_else(unknown)?;
        let spec = source.spec.as_ref().ok_or_else(unknown)?;
        let port = spec
            .ports
            .iter()
            .flatten()
            .find(|p| p.port == change.port)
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
        let source_ranges =
            ip_limits::checked(&change.source_ranges, true).map_err(|refused| PlanError {
                field: Some("sourceRanges".to_owned()),
                ..refused
            })?;
        if !source_ranges.is_empty() && !self.input.cluster.source_ranges {
            return Err(refused_ranges(
                "source_ranges_ignored",
                "This cluster may ignore the list, and let other addresses connect.".to_owned(),
                Message::new("problem.summary.publicPort.rangesIgnored"),
                Message::new("problem.publicPort.fix.rangesIgnored"),
            ));
        }
        if let Some(any) = source_ranges.iter().find(|r| r.ends_with("/0")) {
            return Err(refused_ranges(
                "any_address",
                format!("{any} lets every address connect."),
                Message::new("problem.summary.publicPort.anyAddress").with("range", any.clone()),
                Message::new("problem.publicPort.fix.anyAddress"),
            ));
        }
        let families = existing
            .and_then(|s| s.spec.as_ref())
            .and_then(|s| s.ip_families.clone())
            .or_else(|| {
                spec.ip_families
                    .as_ref()
                    .map(|families| families.iter().take(1).cloned().collect())
            })
            .unwrap_or_else(|| vec!["IPv4".to_owned()]);
        refuse_other_family(&source_ranges, &families)?;
        Ok(Opening {
            selector,
            port: port_entry(port, change.external.unwrap_or(change.port)),
            source_ranges,
            families,
        })
    }

    /// Edits the open port `name` to `opening`.
    fn reopen(
        &mut self,
        name: &str,
        existing: &KubeService,
        opening: &Opening<'_>,
    ) -> Result<(), PlanError> {
        Self::refuse_managed(&existing.metadata, "Service", name)?;
        let before = existing.spec.clone().unwrap_or_default();
        let after = opening.spec();
        let mut operations = Vec::new();
        // The node port Kubernetes gave is no difference while the port keeps one. It is freed by
        // leaving it out of `ports` as node ports are turned off [k8s-lb-nodeport].
        let ports = |spec: &ServiceSpec| -> Vec<ServicePort> {
            spec.ports
                .iter()
                .flatten()
                .map(|port| ServicePort {
                    node_port: port.node_port.filter(|_| !opening.node_port()),
                    ..port.clone()
                })
                .collect()
        };
        if ports(&before) != ports(&after) {
            operations.extend(set(
                "/spec/ports",
                before.ports.as_ref(),
                after.ports.as_ref(),
            )?);
        }
        operations.extend(set(
            "/spec/allocateLoadBalancerNodePorts",
            before.allocate_load_balancer_node_ports.as_ref(),
            after.allocate_load_balancer_node_ports.as_ref(),
        )?);
        operations.extend(set(
            "/spec/loadBalancerSourceRanges",
            before.load_balancer_source_ranges.as_ref(),
            after.load_balancer_source_ranges.as_ref(),
        )?);
        let index = self.working(service_target(name), to_json(existing)?);
        self.patch(index, operations)
    }

    /// Warns that anyone can connect to `owner` on `port`.
    fn warn_public(&mut self, owner: &PortOwner, port: i32) {
        let data_store = match owner {
            PortOwner::Workload { workload } => self
                .project
                .services
                .iter()
                .find(|s| s.workload.kind == workload.kind && s.workload.name == workload.name)
                .and_then(|s| s.data_store),
            PortOwner::Root { .. } => None,
        };
        self.warnings.push(Warning::PublicPort {
            owner: owner.clone(),
            port,
            data_store,
            health: if data_store.is_some() || matches!(owner, PortOwner::Root { .. }) {
                Health::Fail
            } else {
                Health::Warn
            },
        });
    }

    /// Refuses `port` when a `LoadBalancer` Service of the project other than `name` is open on it.
    fn refuse_taken(&self, name: &str, port: &ServicePort) -> Result<(), PlanError> {
        let taken = self.input.snapshot.services.iter().any(|s| {
            is_load_balancer(s)
                && s.metadata.name.as_deref() != Some(name)
                && s.spec
                    .iter()
                    .flat_map(|spec| spec.ports.iter().flatten())
                    .any(|p| p.port == port.port && protocol(p) == protocol(port))
        });
        if !taken {
            return Ok(());
        }
        Err(refusal(
            ErrorKind::Conflict,
            "port_taken",
            format!(
                "Another Service of this project is already open on port {}.",
                port.port
            ),
            Message::new("problem.summary.publicPort.portTaken")
                .with("port", port.port.to_string()),
            Message::new("problem.publicPort.fix.portTaken"),
        ))
    }

    fn close_public_port(
        &mut self,
        change: &PublicPortChange,
        name: &str,
        existing: Option<&KubeService>,
    ) -> Result<(), PlanError> {
        let Some(object) = existing.filter(|o| is_load_balancer(o)) else {
            return Err(refusal(
                ErrorKind::NotFound,
                "not_public",
                format!(
                    "Port {} of {} is not open to the internet.",
                    change.port, change.service
                ),
                Message::new("problem.summary.publicPort.notPublic")
                    .with("port", change.port.to_string()),
                Message::new("problem.publicPort.fix.notPublic"),
            ));
        };
        let object = to_json(object)?;
        self.objects.push(Working {
            target: service_target(name),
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
