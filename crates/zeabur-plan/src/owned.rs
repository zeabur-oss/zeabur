//! What deleting a service offers to take with it: the objects only the service uses, as the
//! dependency graph (`zeabur-graph`) says.
//!
//! - **Used by this service only.** A Kubernetes Service that selects its pods, a route to such a
//!   Service, a ConfigMap, Secret or claim it reads or mounts (a claim its StatefulSet's template
//!   made included), the certificate Secret of a route that goes, and nothing else uses. Who made
//!   the object does not count: one the service made, one a template made and one made with
//!   `kubectl` are offered the same way.
//! - **Not offered.** An object something else also uses stays as `shared`: another workload's pod
//!   template, or the own spec of a live pod that is not the workload's (a pod made with `kubectl
//!   run`, an old pod of another workload's rollout). A pod is the workload's only when its
//!   controller chain leads to it by uid (`zeabur_graph::Controller`). A Kubernetes Service that
//!   also selects another pod and a route that also leads to one stay too, as does a route to a
//!   Service that stays. An object with an `ownerReference` is not offered: what leads to the
//!   workload goes with it through the garbage collector, and the deletion lists it already; what
//!   another object or controller owns (a database's Secrets) stays, as do the objects Helm, Argo
//!   CD or Flux manage.
//! - **Builds.** A Zeabur Builder `Build` is the service's when Zeabur labelled it for the service
//!   or when the service runs its newest image, by repository and by digest or tag. An image of the
//!   same repository alone does not count. Its Git credentials go with it.
//! - **The person chooses.** An offered object Zeabur made is chosen by default: one labelled
//!   `zeabur.com/service: <service>`, which "Deploy an image", "Deploy from Git", "Add domain" and
//!   Zeabur's other writes for a service put on what they create, or one a template's install
//!   labelled `templates.zeabur.com/template`, and the `<route>-tls` Secret that cert-manager
//!   filled for such a route. A person's own certificate can have that name. The label is in the
//!   object, so YAML exported from Zeabur and applied again with `kubectl` or a GitOps tool keeps
//!   it. `app.kubernetes.io/name` alone does not count: other tools and hand-written YAML write it
//!   too. An older object Zeabur made before it wrote `zeabur.com/service`, and a route named
//!   `<service>-<host>` without the label, are offered but not chosen by default, as is any other
//!   offered object: the graph cannot see an app that reads it through the Kubernetes API. A
//!   PersistentVolumeClaim, which holds data, is never chosen by default. A delete change can name
//!   the objects to take (`with`); an offered object not chosen stays, named with
//!   [`KeptReason::NotSelected`].

use std::collections::BTreeSet;

use k8s_openapi::Resource as _;
use k8s_openapi::api::core::v1::Service as KubeService;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_builder_api::labels::GIT_CREDENTIALS;
use zeabur_graph::{
    Controller, Evidence, Snapshot, controller_of, ingress_backends, ingress_routes_only_to,
    is_machinery_secret, workloads,
};
use zeabur_model::adapters::label;
use zeabur_model::adapters::provenance::{Tool, detect_tool};
use zeabur_model::http_route::HttpRoute;
use zeabur_model::kernel::object::owned_by_kind;
use zeabur_model::{HttpRouteExt, Relation, RelationKind, WorkloadKind, WorkloadRef};

use crate::certificates::CERT_MANAGER;
use crate::change::{KeptReason, ObjectName, Warning};
use crate::checks::ResourceRef;
use crate::rules::LABEL_SERVICE;

/// The label a template's install puts on every object it creates.
const TEMPLATE_LABEL: &str = "templates.zeabur.com/template";

/// The ConfigMap kube-apiserver publishes into every namespace.
const ROOT_CA_CONFIG_MAP: &str = "kube-root-ca.crt";

/// The Certificate that cert-manager filled a Secret for, which it writes on each such Secret
/// (`CertificateNameKey`) [cm-secret]. A Certificate made for an Ingress has the name of the
/// Secret.
///
/// [cm-secret]: https://github.com/cert-manager/cert-manager/blob/v1.22.0/pkg/controller/certificates/issuing/internal/secret.go
const CERTIFICATE_NAME: &str = "cert-manager.io/certificate-name";

/// What deleting a workload offers to delete besides it, and what it uses that stays.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Owned {
    /// The objects offered, routes first and claims last.
    pub offered: Vec<(ResourceRef, String)>,
    /// The offered objects Zeabur made, which are chosen by default.
    pub made: BTreeSet<ObjectName>,
    /// The local Services each offered route forwards to.
    pub backends: BTreeSet<(ObjectName, String)>,
    /// Builds with no link beyond the repository.
    pub repository_only: BTreeSet<String>,
    /// The certificate Secret of each offered Ingress, as `(secret, ingress)`.
    pub certificates: BTreeSet<(String, String)>,
    /// A [`Warning::Stays`] for each object it uses that stays whatever the person chooses.
    pub stays: Vec<Warning>,
}

impl Owned {
    /// Offers the object of `meta`, chosen by default when Zeabur `made` it, or says why it
    /// stays: `users` use it, or a tool or another object manages it.
    pub(crate) fn offer(
        &mut self,
        resource: ResourceRef,
        meta: &ObjectMeta,
        name: &str,
        made: bool,
        users: Vec<WorkloadRef>,
    ) {
        let kind = kind_of(&resource);
        let at = Stay::new(kind, name);
        if !users.is_empty() {
            self.stays.push(at.shared(users, Vec::new()));
        } else if let Some(tool) = detect_tool(meta) {
            self.stays.push(at.managed(tool));
        } else if let Some(owner) = controller_of(meta) {
            self.stays.push(at.controlled(&owner.kind, &owner.name));
        } else {
            if made {
                self.made.insert(ObjectName::of(kind, name));
            }
            self.offered.push((resource, name.to_owned()));
        }
    }

    /// The offered objects `with` chooses, and what stays: a [`KeptReason::NotSelected`]
    /// warning for each other offered object, a [`KeptReason::UsedByRoute`] warning for a chosen
    /// certificate Secret of an Ingress that is not chosen, then [`Owned::stays`] but an object a
    /// chosen one owns, which goes with it. Without `with`, the objects Zeabur made
    /// ([`Owned::made`]) but a PersistentVolumeClaim are chosen.
    #[must_use]
    pub fn choose(
        &self,
        with: Option<&[ObjectName]>,
    ) -> (Vec<(ResourceRef, String)>, Vec<Warning>) {
        let mut chosen = Vec::new();
        let mut stays = Vec::new();
        for (resource, name) in &self.offered {
            let kind = kind_of(resource);
            let made = self.made.contains(&ObjectName::of(kind, name));
            if chosen_by(with, resource, made, kind, name) {
                chosen.push((resource.clone(), name.clone()));
            } else {
                let reason = if kind == "Build" && self.repository_only.contains(name) {
                    KeptReason::RepositoryOnly
                } else {
                    KeptReason::NotSelected
                };
                stays.push(Stay::new(kind, name).because(reason));
            }
        }
        let selected = |service: &str| {
            chosen
                .iter()
                .any(|(r, n)| kind_of(r) == "Service" && n == service)
        };
        let kept_routes: BTreeSet<_> = self
            .backends
            .iter()
            .filter(|(_, service)| !selected(service))
            .map(|(route, _)| route)
            .collect();
        chosen.retain(|(resource, name)| {
            let kind = kind_of(resource);
            if kept_routes.contains(&ObjectName::of(kind, name)) {
                stays.push(Stay::new(kind, name).because(KeptReason::RoutesElsewhere));
                return false;
            }
            true
        });
        let chosen_ingress = |name: &str| {
            chosen
                .iter()
                .any(|(r, n)| kind_of(r) == "Ingress" && n == name)
        };
        // A certificate Secret goes only with every offered Ingress that serves it.
        let kept: Vec<(&str, &str)> = self
            .certificates
            .iter()
            .filter(|(_, ingress)| !chosen_ingress(ingress))
            .map(|(secret, ingress)| (secret.as_str(), ingress.as_str()))
            .collect();
        chosen.retain(|(r, n)| {
            let Some((_, ingress)) = kept
                .iter()
                .find(|(secret, _)| kind_of(r) == "Secret" && secret == n)
            else {
                return true;
            };
            stays.push(Stay::new("Secret", n).used_by_route(ingress));
            false
        });
        let goes = |owner: &ObjectName| {
            chosen
                .iter()
                .any(|(r, n)| kind_of(r) == owner.kind && *n == owner.name)
        };
        stays.extend(
            self.stays
                .iter()
                .filter(|w| !matches!(w, Warning::Stays { owner: Some(owner), .. } if goes(owner)))
                .cloned(),
        );
        (chosen, stays)
    }
}

/// Whether `with` chooses offered object `kind` `name`, or, without `with`, whether it is chosen
/// by default: one Zeabur `made`, but a PersistentVolumeClaim, which holds data.
fn chosen_by(
    with: Option<&[ObjectName]>,
    resource: &ResourceRef,
    made: bool,
    kind: &str,
    name: &str,
) -> bool {
    with.map_or_else(
        || made && !(resource.group.is_empty() && resource.resource == "persistentvolumeclaims"),
        |with| with.iter().any(|o| o.kind == kind && o.name == name),
    )
}

/// The kind of an offered object's resource.
pub(crate) fn kind_of(resource: &ResourceRef) -> &'static str {
    match resource.resource.as_str() {
        "services" => "Service",
        "ingresses" => "Ingress",
        "httproutes" => "HTTPRoute",
        "configmaps" => "ConfigMap",
        "secrets" => "Secret",
        "networkpolicies" => "NetworkPolicy",
        "builds" => "Build",
        _ => "PersistentVolumeClaim",
    }
}

fn resource(group: &str, version: &str, plural: &str) -> ResourceRef {
    ResourceRef {
        group: group.to_owned(),
        version: version.to_owned(),
        resource: plural.to_owned(),
    }
}

/// Whether `relation` is a Kubernetes Service selecting the workload's pods.
fn selects_pods(relation: &Relation) -> bool {
    relation.kind == RelationKind::Selector
        && relation.object.group == KubeService::GROUP
        && relation.object.kind == KubeService::KIND
}

/// The workload `resource` `name` names, when `resource` is a workload kind.
#[must_use]
pub fn workload_of(resource: &ResourceRef, name: &str) -> Option<WorkloadRef> {
    let kind = match (resource.group.as_str(), resource.resource.as_str()) {
        ("apps", "deployments") => WorkloadKind::Deployment,
        ("apps", "statefulsets") => WorkloadKind::StatefulSet,
        ("apps", "daemonsets") => WorkloadKind::DaemonSet,
        ("batch", "cronjobs") => WorkloadKind::CronJob,
        ("batch", "jobs") => WorkloadKind::Job,
        _ => return None,
    };
    Some(WorkloadRef {
        kind,
        name: name.to_owned(),
    })
}

/// How the graph relates one object to the workload being deleted.
#[derive(Default)]
struct Use {
    /// The workload uses it, or the graph counts it as the workload's (see [`Use::owned`], and
    /// a claim its StatefulSet's claim template made).
    by_this: bool,
    /// The graph leads from it to the workload through its owners.
    owned: bool,
    /// The other workloads that use it.
    others: BTreeSet<WorkloadRef>,
    /// The pods of no workload in the snapshot that use it.
    pods: BTreeSet<String>,
}

/// Whether the object of `meta` was made for one owner: an owner reference names the `uid` of the
/// owner, or the object has the `label` that Zeabur writes on what it makes for that owner.
///
/// Every deletion that the person did not name asks this. A name alone does not count, because
/// another object can have it.
#[must_use]
pub fn made_for(meta: &ObjectMeta, uid: Option<&str>, label: Option<(&str, &str)>) -> bool {
    let owned = uid.is_some_and(|uid| {
        zeabur_graph::OwnerGraph::references(meta)
            .iter()
            .any(|o| o.uid == uid)
    });
    owned
        || label.is_some_and(|(key, value)| {
            zeabur_model::adapters::label(meta.labels.as_ref(), key) == Some(value)
        })
}

/// Whether Zeabur made the object of `meta` for service `name`, or a template's install made it.
fn labelled(meta: &ObjectMeta, name: &str) -> bool {
    made_for(meta, None, Some((LABEL_SERVICE, name))) || of_template(meta)
}

/// Whether the object of `meta` is one of a Zeabur Catalog template.
pub(crate) fn of_template(meta: &ObjectMeta) -> bool {
    label(meta.labels.as_ref(), TEMPLATE_LABEL).is_some()
}

/// The objects `snapshot` (and `http_routes`) offers to delete with `workload`.
///
/// What `evidence` ties to it decides. Only evidence read from the fields of Kubernetes objects
/// counts: an inferred connection has no place in [`Evidence`].
#[must_use]
pub fn owned(
    snapshot: &Snapshot,
    evidence: &Evidence,
    http_routes: &[HttpRoute],
    workload: &WorkloadRef,
) -> Owned {
    let mut out = Owned::default();
    let Some(this) = workloads(snapshot)
        .into_iter()
        .find(|w| w.kind() == workload.kind && w.name() == workload.name)
    else {
        return out;
    };
    let uid = this.meta().uid.as_deref();
    let name = workload.name.as_str();
    let decide = offer_if_unused(evidence, workload, uid);
    let mut services: BTreeSet<&str> = BTreeSet::new();
    for service in &snapshot.services {
        if decide(&mut out, ("", "Service"), &service.metadata, false) {
            let object = service.metadata.name.as_deref().unwrap_or_default();
            services.insert(object);
            if labelled(&service.metadata, name) {
                out.made.insert(ObjectName::of("Service", object));
            }
        }
    }
    let (certificates, kept_certificates, made_certificates) =
        offer_ingresses(&mut out, snapshot, name, &services, &decide);
    offer_http_routes(
        &mut out,
        http_routes,
        evidence.relations(),
        workload,
        uid,
        &services,
    );
    out.offered.extend(
        services
            .iter()
            .map(|s| (resource("", "v1", "services"), (*s).to_owned())),
    );

    for map in &snapshot.config_maps {
        if map.metadata.name.as_deref() == Some(ROOT_CA_CONFIG_MAP) {
            continue;
        }
        if decide(&mut out, ("", "ConfigMap"), &map.metadata, false) {
            let object = map.metadata.name.clone().unwrap_or_default();
            if labelled(&map.metadata, name) {
                out.made.insert(ObjectName::of("ConfigMap", &object));
            }
            out.offered.push((resource("", "v1", "configmaps"), object));
        }
    }
    for secret in &snapshot.secrets {
        let object = secret.metadata.name.as_deref().unwrap_or_default();
        let builds = label(secret.metadata.labels.as_ref(), GIT_CREDENTIALS).is_some();
        if is_machinery_secret(secret) || builds || kept_certificates.contains(object) {
            continue;
        }
        let certificate = certificates.contains(object);
        // cert-manager's own Secret goes with its Certificate, which goes with the Ingress.
        let issued = controller_of(&secret.metadata)
            .is_some_and(|c| owned_by_kind(c, CERT_MANAGER, "Certificate"));
        if certificate && issued {
            continue;
        }
        if decide(&mut out, ("", "Secret"), &secret.metadata, certificate) {
            let filled = label(secret.metadata.annotations.as_ref(), CERTIFICATE_NAME);
            let issued = made_certificates.contains(object) && filled == Some(object);
            if labelled(&secret.metadata, name) || issued {
                out.made.insert(ObjectName::of("Secret", object));
            }
            out.offered
                .push((resource("", "v1", "secrets"), object.to_owned()));
        }
    }
    for claim in &snapshot.persistent_volume_claims {
        let object = claim.metadata.name.as_deref().unwrap_or_default();
        if decide(
            &mut out,
            ("", "PersistentVolumeClaim"),
            &claim.metadata,
            false,
        ) {
            out.offered.push((
                resource("", "v1", "persistentvolumeclaims"),
                object.to_owned(),
            ));
        }
    }
    out
}

fn offer_if_unused<'a>(
    evidence: &'a Evidence,
    workload: &'a WorkloadRef,
    uid: Option<&'a str>,
) -> impl Fn(&mut Owned, (&str, &str), &ObjectMeta, bool) -> bool + 'a {
    let relations = evidence.relations();
    let use_of =
        move |group: &str, kind: &str, object: &str| -> Use {
            let mut found = Use::default();
            for r in relations.iter().filter(|r| {
                r.object.group == group && r.object.kind == kind && r.object.name == object
            }) {
                if &r.workload == workload {
                    found.by_this = true;
                    found.owned |= r.kind == RelationKind::Owner;
                } else {
                    found.others.insert(r.workload.clone());
                }
            }
            // A live pod: an old one of another workload's rollout, or one of no workload the
            // snapshot holds, which may be this workload's when its chain does not resolve.
            for used in evidence.pods().iter().filter(|u| {
                u.object.group == group && u.object.kind == kind && u.object.name == object
            }) {
                match &used.controller {
                    Controller::Workload(this) if this == workload => {}
                    Controller::Workload(other) => {
                        found.others.insert(other.clone());
                    }
                    Controller::NoWorkload | Controller::Absent(_) | Controller::Unresolved => {
                        found.pods.insert(used.pod.clone());
                    }
                }
            }
            found
        };
    // Whether the object is offered; when it stays, its warning is pushed.
    move |out: &mut Owned,
          (group, kind): (&str, &str),
          meta: &ObjectMeta,
          through_route: bool|
          -> bool {
        let object = meta.name.as_deref().unwrap_or_default();
        let found = use_of(group, kind, object);
        if !(found.by_this || through_route) {
            return false;
        }
        let owners = zeabur_graph::OwnerGraph::references(meta);
        // What an ownerReference ties to the workload, the garbage collector deletes with it.
        if found.owned && !owners.is_empty() || owners.iter().any(|o| Some(o.uid.as_str()) == uid) {
            return false;
        }
        let at = Stay::new(kind, object);
        let warning = if !(found.others.is_empty() && found.pods.is_empty()) {
            at.shared(
                found.others.into_iter().collect(),
                found.pods.into_iter().collect(),
            )
        } else if let Some(tool) = detect_tool(meta) {
            at.managed(tool)
        } else if let Some(owner) = controller_of(meta).or_else(|| owners.first()) {
            at.controlled(&owner.kind, &owner.name)
        } else {
            return true;
        };
        out.stays.push(warning);
        false
    }
}

fn offer_ingresses(
    out: &mut Owned,
    snapshot: &Snapshot,
    name: &str,
    services: &BTreeSet<&str>,
    decide: impl Fn(&mut Owned, (&str, &str), &ObjectMeta, bool) -> bool,
) -> (BTreeSet<String>, BTreeSet<String>, BTreeSet<String>) {
    let mut certificates: BTreeSet<String> = BTreeSet::new();
    let mut kept_certificates: BTreeSet<String> = BTreeSet::new();
    // The Secret `<route>-tls` that a route Zeabur made has cert-manager fill.
    let mut made_certificates: BTreeSet<String> = BTreeSet::new();
    for ingress in &snapshot.ingresses {
        let object = ingress.metadata.name.as_deref().unwrap_or_default();
        let tls = ingress
            .spec
            .iter()
            .flat_map(|s| s.tls.iter().flatten())
            .filter_map(|t| t.secret_name.clone());
        let made = labelled(&ingress.metadata, name);
        let offered = decide(
            out,
            ("networking.k8s.io", "Ingress"),
            &ingress.metadata,
            false,
        );
        let backends: BTreeSet<&str> = ingress_backends(ingress)
            .into_iter()
            .map(|(service, _)| service)
            .collect();
        let gone = offered && ingress_routes_only_to(ingress, |s| services.contains(s));
        if offered && !gone {
            out.stays
                .push(Stay::new("Ingress", object).because(KeptReason::RoutesElsewhere));
        }
        if gone {
            out.backends.extend(
                backends
                    .into_iter()
                    .map(|s| (ObjectName::of("Ingress", object), s.to_owned())),
            );
            out.offered.push((
                resource("networking.k8s.io", "v1", "ingresses"),
                object.to_owned(),
            ));
            if made {
                out.made.insert(ObjectName::of("Ingress", object));
                made_certificates.insert(format!("{object}-tls"));
            }
            out.certificates
                .extend(tls.clone().map(|secret| (secret, object.to_owned())));
            certificates.extend(tls);
        } else {
            kept_certificates.extend(tls);
        }
    }
    (certificates, kept_certificates, made_certificates)
}

fn offer_http_routes(
    out: &mut Owned,
    http_routes: &[HttpRoute],
    relations: &[Relation],
    workload: &WorkloadRef,
    uid: Option<&str>,
    services: &BTreeSet<&str>,
) {
    let name = workload.name.as_str();
    // The Services that select this workload's pods, whether they go or stay.
    let selecting: BTreeSet<&str> = relations
        .iter()
        .filter(|r| &r.workload == workload && selects_pods(r))
        .map(|r| r.object.name.as_str())
        .collect();

    for route in http_routes {
        let meta = &route.metadata;
        let route_object = meta.name.clone().unwrap_or_default();
        let backends: BTreeSet<&str> = route.local_services().collect();
        if !backends.iter().any(|b| selecting.contains(b)) {
            continue;
        }
        if zeabur_graph::OwnerGraph::references(meta)
            .iter()
            .any(|o| Some(o.uid.as_str()) == uid)
        {
            continue;
        }
        let others: BTreeSet<WorkloadRef> = relations
            .iter()
            .filter(|r| {
                selects_pods(r)
                    && backends.contains(r.object.name.as_str())
                    && &r.workload != workload
            })
            .map(|r| r.workload.clone())
            .collect();
        let made = labelled(meta, name);
        let at = Stay::new("HTTPRoute", &route_object);
        if !others.is_empty() {
            out.stays
                .push(at.shared(others.into_iter().collect(), Vec::new()));
        } else if let Some(tool) = detect_tool(meta) {
            out.stays.push(at.managed(tool));
        } else if let Some(owner) =
            controller_of(meta).or_else(|| zeabur_graph::OwnerGraph::references(meta).first())
        {
            out.stays.push(at.controlled(&owner.kind, &owner.name));
        } else if !route.routes_only_to(|b| services.contains(b)) {
            out.stays.push(at.because(KeptReason::RoutesElsewhere));
        } else {
            if made {
                out.made.insert(ObjectName::of("HTTPRoute", &route_object));
            }
            out.backends.extend(
                backends
                    .into_iter()
                    .map(|s| (ObjectName::of("HTTPRoute", &route_object), s.to_owned())),
            );
            out.offered.push((
                resource("gateway.networking.k8s.io", "v1", "httproutes"),
                route_object,
            ));
        }
    }
}

/// A [`Warning::Stays`] of one object.
pub(crate) struct Stay(ObjectName);
impl Stay {
    pub(crate) fn new(kind: &str, name: &str) -> Self {
        Self(ObjectName {
            kind: kind.to_owned(),
            name: name.to_owned(),
        })
    }

    fn warning(
        self,
        reason: KeptReason,
        workloads: Vec<WorkloadRef>,
        owner: Option<ObjectName>,
        tool: Option<Tool>,
    ) -> Warning {
        Warning::Stays {
            object: self.0,
            reason,
            workloads,
            owner,
            tool,
            database: None,
            pods: Vec::new(),
        }
    }

    pub(crate) fn because(self, reason: KeptReason) -> Warning {
        self.warning(reason, Vec::new(), None, None)
    }

    /// Stays as `shared`: `workloads` and `pods`, pods of no workload in the snapshot, use it.
    pub(crate) fn shared(self, workloads: Vec<WorkloadRef>, pods: Vec<String>) -> Warning {
        let mut warning = self.warning(KeptReason::Shared, workloads, None, None);
        if let Warning::Stays { pods: at, .. } = &mut warning {
            *at = pods;
        }
        warning
    }

    /// Stays as `usedByRoute`: Ingress `route`, which stays, serves it.
    pub(crate) fn used_by_route(self, route: &str) -> Warning {
        let route = ObjectName::of("Ingress", route);
        self.warning(KeptReason::UsedByRoute, Vec::new(), Some(route), None)
    }

    fn managed(self, tool: Tool) -> Warning {
        self.warning(KeptReason::Managed, Vec::new(), None, Some(tool))
    }

    fn controlled(self, kind: &str, name: &str) -> Warning {
        let owner = ObjectName {
            kind: kind.to_owned(),
            name: name.to_owned(),
        };
        self.warning(KeptReason::Controlled, Vec::new(), Some(owner), None)
    }
}
