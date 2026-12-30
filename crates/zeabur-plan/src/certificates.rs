//! Where the certificate of a domain comes from.
//!
//! - **An issuer.** cert-manager reads `cert-manager.io/cluster-issuer` on an Ingress and makes a
//!   `Certificate` for each `spec.tls` entry [cm-ingress]. The annotation is on the Ingress, so a
//!   new issuer applies to every HTTPS hostname of it. Let's Encrypt issues a wildcard only through
//!   the DNS-01 challenge [le-challenges], so a wildcard hostname needs an issuer with a DNS-01
//!   solver, or one that is not ACME.
//! - **The person's own certificate.** It goes into a `kubernetes.io/tls` Secret [k8s-tls] named by
//!   [`own_secret_name`], and the hostname's `tls` entry names it. cert-manager writes the Secret
//!   of every `tls` entry of an Ingress that names an issuer, so the Ingress stops naming one. When
//!   it also serves other hostnames, the hostname moves to a new Ingress of its own, named as "Add
//!   domain" names one. The new Ingress keeps the hostname's rules, class, labels and annotations,
//!   and gets its own error pages when the old one showed them. A password, a redirect or
//!   maintenance belongs to the old Ingress, so the move is refused until they stop. The
//!   `Certificate` stays while any Ingress still names the previous Secret.
//! - Only an Ingress names its certificates. The certificates of an `HTTPRoute` come from the
//!   listener of its Gateway, which is the cluster's, not the project's: such a change is refused.
//!
//! The API checks an own certificate (key, hostname, expiry) before it plans; the plan takes it
//! only as a [`CheckedCertificate`].
//!
//! [cm-ingress]: https://cert-manager.io/docs/usage/ingress/
//! [le-challenges]: https://letsencrypt.org/docs/challenge-types/
//! [k8s-tls]: https://kubernetes.io/docs/concepts/configuration/secret/#tls-secrets

use std::collections::{BTreeMap, BTreeSet};

use k8s_openapi::api::core::v1::Secret;
use k8s_openapi::api::networking::v1::{Ingress, IngressRule, IngressSpec, IngressTLS};
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use k8s_openapi::jiff::Timestamp;
use k8s_openapi::{ByteString, Resource as _};
use serde_json::{Value, json};
use zeabur_graph::Controller;
use zeabur_model::adapters::{label, traefik};
use zeabur_model::{LocalObjectRef, Message};

use crate::access::owner_of;
use crate::change::{CertificateSource, KeptReason, ObjectName, RouteRef, Target, Warning};
use crate::checks::ResourceRef;
use crate::edit::LAST_APPLIED;
use crate::error_pages::errors_spec;
use crate::json::{ReadError, add, meta_of, pointer, remove, replace, test};
use crate::owned::{Stay, made_for};
use crate::plan::{ErrorKind, PlanError, Planner, Working, error, ingress_target, to_json};
use crate::route::read_ingress;
use crate::route_backend::{Feature, backend, unsupported};
use crate::rules::{LABEL_SERVICE, free_name, route_name};

pub(crate) const CLUSTER_ISSUER: &str = "cert-manager.io/cluster-issuer";
pub(crate) const ISSUER: &str = "cert-manager.io/issuer";

/// A `ClusterIssuer` as the plan's reader found it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IssuerRead {
    /// It exists. `wildcards`: it can issue a wildcard certificate (a DNS-01 solver, or not
    /// ACME).
    Found {
        /// Whether it can issue a wildcard certificate.
        wildcards: bool,
    },
    /// It does not exist.
    Missing,
    /// The person may not read it.
    Unreadable,
}

/// An own certificate the API checked: its key matches, it covers the hostname, and it has not
/// expired.
#[derive(Clone, PartialEq, Eq)]
pub struct CheckedCertificate {
    /// When it expires.
    pub not_after: Timestamp,
    /// The certificate and its intermediates, PEM.
    pub certificate: String,
    /// The private key, PEM.
    pub key: String,
}

impl std::fmt::Debug for CheckedCertificate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CheckedCertificate")
            .field("not_after", &self.not_after)
            .finish_non_exhaustive()
    }
}

/// The Secret of the own certificate of `hostname` on Ingress `ingress`. The suffix differs
/// from the `-tls` Secrets cert-manager fills, so the two never share a Secret.
#[must_use]
pub fn own_secret_name(ingress: &str, hostname: &str) -> String {
    let own = route_name("", hostname);
    let mut name = if ingress.ends_with(&own) {
        ingress.to_owned()
    } else {
        route_name(ingress, hostname)
    };
    name.truncate(248);
    name.push_str("-cert");
    name
}

/// The Secret cert-manager fills for `hostname`: `<ingress>-tls` while no other entry names it,
/// else one with the hostname. cert-manager issues nothing for an Ingress in which two entries name
/// one Secret [cm-shim].
///
/// [cm-shim]: https://github.com/cert-manager/cert-manager/blob/v1.21.3/pkg/controller/certificate-shim/sync.go
pub(crate) fn issued_secret_name(ingress: &str, hostname: &str, tls: &[IngressTLS]) -> String {
    let taken = |name: &str| {
        tls.iter().any(|t| {
            t.secret_name.as_deref() == Some(name)
                && !t.hosts.iter().flatten().all(|h| h == hostname)
        })
    };
    let first = format!("{ingress}-tls");
    if taken(&first) {
        free_name(&route_name(ingress, hostname), "-tls", taken)
    } else {
        first
    }
}

fn secrets() -> ResourceRef {
    ResourceRef {
        group: String::new(),
        version: "v1".to_owned(),
        resource: "secrets".to_owned(),
    }
}

fn certificates() -> ResourceRef {
    ResourceRef {
        group: "cert-manager.io".to_owned(),
        version: "v1".to_owned(),
        resource: "certificates".to_owned(),
    }
}

/// The `tls` entries of Ingress `object`.
#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
pub(crate) fn tls_of(object: &Value) -> Result<Vec<IngressTLS>, ReadError> {
    Ok(read_ingress(object)?
        .spec
        .unwrap_or_default()
        .tls
        .unwrap_or_default())
}

/// The `tls` entry that lists `hostname`.
fn listed<'a>(tls: &'a [IngressTLS], hostname: &str) -> Option<&'a IngressTLS> {
    tls.iter()
        .find(|t| t.hosts.iter().flatten().any(|h| h == hostname))
}

/// `tls` with `hostname` in an entry of its own that names `secret`.
fn with_own_entry(tls: &[IngressTLS], hostname: &str, secret: &str) -> Vec<IngressTLS> {
    let mut entries: Vec<IngressTLS> = tls
        .iter()
        .filter_map(|entry| {
            let Some(hosts) = entry
                .hosts
                .as_ref()
                .filter(|h| h.contains(&hostname.to_owned()))
            else {
                return Some(entry.clone());
            };
            let rest: Vec<String> = hosts.iter().filter(|h| *h != hostname).cloned().collect();
            if rest.is_empty() {
                return None;
            }
            Some(IngressTLS {
                hosts: Some(rest),
                ..entry.clone()
            })
        })
        .collect();
    entries.push(IngressTLS {
        hosts: Some(vec![hostname.to_owned()]),
        secret_name: Some(secret.to_owned()),
    });
    entries
}

/// Whether Ingress `object` names an issuer and routes hostnames other than `hostname`.
#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
fn issuing_others(object: &Value, hostname: &str) -> Result<bool, ReadError> {
    let annotations = meta_of(object)?.annotations.unwrap_or_default();
    let named = [CLUSTER_ISSUER, ISSUER]
        .iter()
        .any(|key| annotations.contains_key(*key));
    Ok(named && rule_hosts(object)?.iter().any(|h| h != hostname))
}

/// Refuses to move `hostname` off Ingress `ingress` while the Ingress asks for a password or limits
/// client addresses, or
/// the hostname redirects or is in maintenance: the middlewares for these belong to the Ingress.
fn refuse_move(
    meta: &ObjectMeta,
    ingress: &str,
    hostname: &str,
    in_maintenance: bool,
) -> Result<(), PlanError> {
    let listed = traefik::middlewares(meta);
    let first = if listed.contains(&traefik::basic_auth_name(ingress)) {
        format!("Stop asking for a password on {ingress}")
    } else if listed.contains(&traefik::ip_allow_name(ingress)) {
        format!("Stop limiting the client addresses of {ingress}")
    } else if traefik::listed_redirect(&listed, ingress, hostname).is_some() {
        format!("Stop redirecting {hostname}")
    } else if in_maintenance {
        format!("End maintenance on {hostname}")
    } else {
        return Ok(());
    };
    Err(error(
        ErrorKind::Invalid,
        "certificate_shared",
        format!(
            "Ingress {ingress} asks cert-manager for the certificates of its other hostnames, so \
             {hostname} moves to an Ingress of its own for your certificate. {first} first."
        ),
    ))
}

/// Ingress `name` for `hostname` alone, from Ingress `from`: its rules for the hostname, its
/// class, labels and annotations, without the issuer and the
/// middlewares Zeabur made for `from`. `pages` is the new Ingress's own errors middleware.
#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
fn moved_ingress(
    from: &Value,
    namespace: &str,
    name: &str,
    hostname: &str,
    pages: Option<&str>,
) -> Result<Ingress, ReadError> {
    let meta = meta_of(from)?;
    let ingress = meta.name.as_deref().unwrap_or_default();
    let made = [
        traefik::reference(namespace, &traefik::error_pages_name(ingress)),
        format!("{namespace}-{ingress}-redirect-"),
    ];
    let mut annotations = meta.annotations.clone().unwrap_or_default();
    let mut middlewares: Vec<String> = annotations
        .get(traefik::MIDDLEWARES_ANNOTATION)
        .into_iter()
        .flat_map(|list| list.split(','))
        .map(str::trim)
        .filter(|entry| !entry.is_empty() && !made.iter().any(|m| entry.starts_with(m.as_str())))
        .map(str::to_owned)
        .collect();
    middlewares.extend(pages.map(|p| traefik::reference(namespace, p)));
    for key in [CLUSTER_ISSUER, ISSUER, LAST_APPLIED] {
        annotations.remove(key);
    }
    annotations.remove(traefik::MIDDLEWARES_ANNOTATION);
    if !middlewares.is_empty() {
        annotations.insert(
            traefik::MIDDLEWARES_ANNOTATION.to_owned(),
            middlewares.join(","),
        );
    }
    let source = read_ingress(from)?.spec.unwrap_or_default();
    let rules: Vec<IngressRule> = source
        .rules
        .into_iter()
        .flatten()
        .filter(|r| r.host.as_deref() == Some(hostname))
        .collect();
    Ok(Ingress {
        metadata: ObjectMeta {
            name: Some(name.to_owned()),
            namespace: Some(namespace.to_owned()),
            labels: meta.labels,
            annotations: (!annotations.is_empty()).then_some(annotations),
            ..ObjectMeta::default()
        },
        spec: Some(IngressSpec {
            rules: Some(rules),
            ingress_class_name: source.ingress_class_name,
            ..IngressSpec::default()
        }),
        ..Ingress::default()
    })
}

/// The Secret the `tls` entry of `hostname` names.
#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
fn listed_secret(object: &Value, hostname: &str) -> Result<Option<String>, ReadError> {
    Ok(listed(&tls_of(object)?, hostname).and_then(|t| t.secret_name.clone()))
}

#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
fn rule_hosts(object: &Value) -> Result<Vec<String>, ReadError> {
    crate::route::ingress_hosts(object)
}

#[expect(
    clippy::multiple_inherent_impl,
    reason = "the planner's change kinds are split across modules by area"
)]
impl Planner<'_> {
    /// Fails unless `issuer`, which the person chose, exists and can issue for `hostname`.
    pub(crate) fn check_chosen_issuer(
        &self,
        issuer: &str,
        hostname: &str,
    ) -> Result<(), PlanError> {
        match self.input.reads.issuers.get(issuer) {
            Some(IssuerRead::Found { wildcards }) => {
                if hostname.starts_with("*.") && !wildcards {
                    return Err(error(
                        ErrorKind::Invalid,
                        "wildcard_needs_dns",
                        format!(
                            "ClusterIssuer {issuer} has no DNS-01 solver, and Let's Encrypt \
                             issues a wildcard certificate such as {hostname} only through DNS-01."
                        ),
                    ));
                }
                Ok(())
            }
            Some(IssuerRead::Missing) => Err(error(
                ErrorKind::NotFound,
                "unknown_issuer",
                format!("There is no ClusterIssuer named {issuer}."),
            )),
            Some(IssuerRead::Unreadable) | None => Err(error(
                ErrorKind::Invalid,
                "issuer_unreadable",
                format!("Zeabur could not read ClusterIssuer {issuer} as you."),
            )),
        }
    }

    /// Whether `issuer`, which nobody chose in this request, can issue for `hostname`.
    pub(crate) fn issuer_fits(&self, issuer: &str, hostname: &str) -> bool {
        !hostname.starts_with("*.")
            || self.input.reads.issuers.get(issuer) == Some(&IssuerRead::Found { wildcards: true })
    }

    /// The checked own certificate for `hostname`.
    pub(crate) fn checked(&self, hostname: &str) -> Result<CheckedCertificate, PlanError> {
        self.input
            .reads
            .certificates
            .get(hostname)
            .cloned()
            .ok_or_else(|| {
                error(
                    ErrorKind::BadRequest,
                    "certificate_unchecked",
                    format!("The certificate for {hostname} was not checked."),
                )
            })
    }

    pub(crate) fn certificate(
        &mut self,
        route: &RouteRef,
        hostname: &str,
        source: &CertificateSource,
    ) -> Result<(), PlanError> {
        let hostname = hostname.to_ascii_lowercase();
        let writer = backend(route.kind);
        if !writer.supports(Feature::ChosenCertificate) {
            return Err(unsupported(
                Feature::ChosenCertificate,
                writer,
                &format!(
                    "the certificate of {} comes from its Gateway's listener, which belongs to \
                     the cluster. Change it on the Gateway.",
                    route.name
                ),
            ));
        }
        let (object, meta, services) = self.route(route)?;
        Self::refuse_managed(&meta, "Ingress", &route.name)?;
        if !rule_hosts(&object)?.contains(&hostname) {
            return Err(error(
                ErrorKind::NotFound,
                "unknown_host",
                format!("{} does not route {hostname}.", route.name),
            ));
        }
        let behind = self.behind(&services);
        self.impact.extend(behind);
        let index = self.working(ingress_target(&route.name), object);
        match source {
            CertificateSource::Issuer { name } => {
                self.check_chosen_issuer(name, &hostname)?;
                self.use_issuer(index, &route.name, &hostname, name)
            }
            CertificateSource::Own { .. } if issuing_others(self.current(index), &hostname)? => {
                self.move_to_own(route, index, &hostname)
            }
            CertificateSource::Own { .. } => self.use_own(index, &route.name, &hostname),
        }
    }

    /// Moves `hostname` from Ingress `index`, which asks an issuer for its other hostnames too,
    /// to an Ingress of its own, and serves it there with the person's own certificate.
    fn move_to_own(
        &mut self,
        route: &RouteRef,
        index: usize,
        hostname: &str,
    ) -> Result<(), PlanError> {
        let current = self.current(index);
        let meta = meta_of(current)?;
        let ingress = route.name.as_str();
        let in_maintenance = self.maintenance_ingress(ingress, hostname).is_some();
        refuse_move(&meta, ingress, hostname, in_maintenance)?;
        let services = read_ingress(current)?
            .spec
            .unwrap_or_default()
            .rules
            .into_iter()
            .flatten()
            .filter(|r| r.host.as_deref() == Some(hostname))
            .flat_map(|r| r.http.into_iter().flat_map(|h| h.paths))
            .filter_map(|p| p.backend.service.map(|s| s.name))
            .collect();
        let name = self.own_route_name(&services, ingress, hostname);
        let pages = traefik::middlewares(&meta)
            .contains(&traefik::error_pages_name(ingress))
            .then(|| traefik::error_pages_name(&name));
        if let Some(pages) = &pages {
            let spec = errors_spec(&self.page_server()?);
            self.created_middleware(pages, None, spec)?;
        }
        let current = self.current(index);
        let namespace = self.input.snapshot.namespace.clone();
        let body = moved_ingress(current, &namespace, &name, hostname, pages.as_deref())?;
        let issued = listed_secret(current, hostname)?;
        self.remove_domain(route, hostname)?;
        if let Some(issued) = issued {
            self.delete_issued(&issued, meta.uid.as_deref())?;
        }
        self.created(ingress_target(&name), &body)?;
        self.warnings.push(Warning::DomainMoved {
            hostname: hostname.to_owned(),
            from: ObjectName::of("Ingress", ingress),
            to: ObjectName::of("Ingress", &name),
        });
        let moved = self.objects.len() - 1;
        self.use_own(moved, &name, hostname)
    }

    /// Makes Ingress `index` ask `issuer` for the certificate of `hostname`.
    pub(crate) fn use_issuer(
        &mut self,
        index: usize,
        ingress: &str,
        hostname: &str,
        issuer: &str,
    ) -> Result<(), PlanError> {
        let current = self.current(index);
        let annotations = meta_of(current)?.annotations;
        let tls = tls_of(current)?;
        let own = own_secret_name(ingress, hostname);
        let mut operations = Self::annotate(annotations.as_ref(), Some(issuer));
        let entry = listed(&tls, hostname);
        let replaced = entry.and_then(|t| t.secret_name.as_deref()) == Some(own.as_str());
        if entry.is_none() || replaced {
            let entries =
                with_own_entry(&tls, hostname, &issued_secret_name(ingress, hostname, &tls));
            operations.extend(Self::set_tls(current, &entries)?);
        }
        let changed = !operations.is_empty();
        self.patch(index, operations)?;
        if replaced {
            self.delete_own_secret(index, &own)?;
        }
        let others: Vec<String> = tls
            .iter()
            .flat_map(|t| t.hosts.iter().flatten())
            .filter(|h| *h != hostname)
            .cloned()
            .collect();
        if changed && !others.is_empty() {
            self.warnings.push(Warning::IssuerShared {
                route: ingress.to_owned(),
                issuer: issuer.to_owned(),
                hostnames: others,
            });
        }
        self.warnings.push(Warning::HttpsCertificate {
            hostname: hostname.to_owned(),
            issuer: issuer.to_owned(),
        });
        Ok(())
    }

    /// Serves `hostname` on Ingress `index` with the person's own certificate.
    pub(crate) fn use_own(
        &mut self,
        index: usize,
        ingress: &str,
        hostname: &str,
    ) -> Result<(), PlanError> {
        let checked = self.checked(hostname)?;
        let current = self.current(index);
        let annotations = meta_of(current)?.annotations;
        let named = annotations
            .as_ref()
            .is_some_and(|a| a.contains_key(CLUSTER_ISSUER) || a.contains_key(ISSUER));
        let others: Vec<String> = rule_hosts(current)?
            .into_iter()
            .filter(|h| h != hostname)
            .collect();
        if named && !others.is_empty() {
            return Err(error(
                ErrorKind::Invalid,
                "certificate_shared",
                format!(
                    "Ingress {ingress} asks cert-manager for the certificates of all its \
                     hostnames, also {}.",
                    others.join(", ")
                ),
            ));
        }
        let tls = tls_of(current)?;
        let secret = own_secret_name(ingress, hostname);
        self.check_certificate_name(&secret, hostname)?;
        let previous = listed(&tls, hostname).and_then(|t| t.secret_name.clone());
        let mut operations = Self::annotate(annotations.as_ref(), None);
        if previous.as_deref() != Some(secret.as_str()) {
            operations.extend(Self::set_tls(
                current,
                &with_own_entry(&tls, hostname, &secret),
            )?);
        }
        self.patch(index, operations)?;
        let meta = meta_of(self.current(index))?;
        self.own_secret(&secret, &meta, &checked)?;
        if let Some(previous) = previous.filter(|p| named && *p != secret) {
            self.delete_issued(&previous, meta.uid.as_deref())?;
        }
        self.warnings.push(Warning::OwnCertificate {
            hostname: hostname.to_owned(),
            not_after: checked.not_after,
        });
        Ok(())
    }

    fn check_certificate_name(&self, name: &str, hostname: &str) -> Result<(), PlanError> {
        if self.any_tls(|entry| {
            entry.secret_name.as_deref() == Some(name)
                && entry
                    .hosts
                    .as_deref()
                    .is_none_or(|hosts| hosts.is_empty() || hosts.iter().any(|h| h != hostname))
        })? {
            return Err(crate::plan::refusal(
                ErrorKind::Conflict,
                "certificate_name_taken",
                format!(
                    "Secret {name} already serves another hostname. Use a separate Ingress for {hostname}."
                ),
                Message::new("problem.summary.certificate.nameTaken").with("name", name),
                Message::new("problem.certificate.fix.nameTaken").with("hostname", hostname),
            ));
        }
        Ok(())
    }

    /// Checks the project's TLS entries after the edits so far.
    fn any_tls(&self, matches: impl Fn(&IngressTLS) -> bool) -> Result<bool, ReadError> {
        let mut edited = BTreeSet::new();
        for w in &self.objects {
            if w.target.kind == "Ingress" && w.target.api_version == Ingress::API_VERSION {
                edited.insert(&w.target.name);
                if !w.deleted && tls_of(&w.current)?.iter().any(&matches) {
                    return Ok(true);
                }
            }
        }
        for ingress in &self.input.snapshot.ingresses {
            if ingress
                .metadata
                .name
                .as_ref()
                .is_some_and(|n| edited.contains(n))
            {
                continue;
            }
            if let Some(spec) = &ingress.spec
                && spec.tls.iter().flatten().any(&matches)
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// The operations that make the Ingress name `issuer` only, or no issuer for `None`.
    #[expect(
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    fn annotate(
        annotations: Option<&BTreeMap<String, String>>,
        issuer: Option<&str>,
    ) -> Vec<Value> {
        let mut operations = Vec::new();
        let now = |key: &str| annotations.and_then(|a| a.get(key)).cloned();
        for key in [CLUSTER_ISSUER, ISSUER] {
            let wanted = (key == CLUSTER_ISSUER).then_some(issuer).flatten();
            let before = now(key);
            if before.as_deref() == wanted {
                continue;
            }
            let path = pointer(&["metadata", "annotations", key]);
            match (before, wanted) {
                (Some(before), Some(wanted)) => {
                    operations.extend([test(&path, json!(before)), replace(&path, json!(wanted))]);
                }
                (Some(before), None) => {
                    operations.extend([test(&path, json!(before)), remove(&path)]);
                }
                (None, Some(wanted)) if annotations.is_some() => {
                    operations.push(add(&path, json!(wanted)));
                }
                (None, Some(wanted)) => {
                    operations.push(add("/metadata/annotations", json!({ key: wanted })));
                }
                (None, None) => {}
            }
        }
        operations
    }

    #[expect(
        clippy::disallowed_methods,
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    fn set_tls(current: &Value, entries: &[IngressTLS]) -> Result<Vec<Value>, PlanError> {
        let entries = to_json(&entries)?;
        Ok(current.pointer("/spec/tls").map_or_else(
            || vec![add("/spec/tls", entries.clone())],
            |before| {
                vec![
                    test("/spec/tls", before.clone()),
                    replace("/spec/tls", entries.clone()),
                ]
            },
        ))
    }

    /// Deletes Secret `name`, which Ingress `index` no longer lists for the hostname, when Zeabur
    /// made it for the Ingress and nothing else uses it.
    fn delete_own_secret(&mut self, index: usize, name: &str) -> Result<(), PlanError> {
        let Some(secret) = self.input.snapshot.secret(name) else {
            return Ok(());
        };
        let current = self.current(index);
        let ingress = meta_of(current)?;
        let lists = |tls: &[IngressTLS]| tls.iter().any(|t| t.secret_name.as_deref() == Some(name));
        let route = if lists(&tls_of(current)?) {
            ingress.name.clone()
        } else {
            self.input
                .snapshot
                .ingresses
                .iter()
                .filter(|i| i.metadata.name != ingress.name)
                .find(|i| {
                    let tls = i.spec.as_ref().and_then(|s| s.tls.as_deref());
                    tls.is_some_and(lists)
                })
                .and_then(|i| i.metadata.name.clone())
        };
        let service = label(ingress.labels.as_ref(), LABEL_SERVICE);
        let made = made_for(
            &secret.metadata,
            ingress.uid.as_deref(),
            service.map(|s| (LABEL_SERVICE, s)),
        );
        let workloads = self.users(&ObjectName::of("Secret", name));
        let object = LocalObjectRef::new("", "Secret", name);
        let pods: BTreeSet<String> = self
            .evidence
            .pods()
            .iter()
            .filter(|used| used.object == object)
            .filter(|used| !matches!(used.controller, Controller::Workload(_)))
            .map(|used| used.pod.clone())
            .collect();
        let stays = Stay::new("Secret", name);
        self.warnings.push(if let Some(route) = route {
            stays.used_by_route(&route)
        } else if !(workloads.is_empty() && pods.is_empty()) {
            stays.shared(workloads, pods.into_iter().collect())
        } else if !made || self.input.cluster.users_unread {
            stays.because(KeptReason::NotSelected)
        } else {
            return self.delete(&secrets(), name, None);
        });
        Ok(())
    }

    /// Creates or updates the `kubernetes.io/tls` Secret `name` for the Ingress of `ingress`. The
    /// Ingress owns it. For an Ingress the same plan creates, which has no uid yet, the Secret has
    /// the service label of the Ingress instead.
    fn own_secret(
        &mut self,
        name: &str,
        ingress: &ObjectMeta,
        checked: &CheckedCertificate,
    ) -> Result<(), PlanError> {
        let data = BTreeMap::from([
            (
                "tls.crt".to_owned(),
                ByteString(checked.certificate.clone().into_bytes()),
            ),
            (
                "tls.key".to_owned(),
                ByteString(checked.key.clone().into_bytes()),
            ),
        ]);
        let Some(existing) = self.input.snapshot.secret(name) else {
            let owner = owner_of(ingress);
            let mut metadata = self.owned_metadata(name, owner.as_ref());
            if owner.is_none() {
                metadata.labels = label(ingress.labels.as_ref(), LABEL_SERVICE).map(|service| {
                    BTreeMap::from([(LABEL_SERVICE.to_owned(), service.to_owned())])
                });
            }
            return self.created(
                Target::of::<Secret>(name),
                &Secret {
                    metadata,
                    type_: Some("kubernetes.io/tls".to_owned()),
                    data: Some(data),
                    ..Secret::default()
                },
            );
        };
        if existing.type_.as_deref() != Some("kubernetes.io/tls") {
            return Err(error(
                ErrorKind::Conflict,
                "secret_not_tls",
                format!("Secret {name} exists and is not of type kubernetes.io/tls."),
            ));
        }
        let object = to_json(existing)?;
        let index = self.working(Target::of::<Secret>(name), object);
        self.patch(index, vec![add("/data", to_json(&data)?)])
    }

    /// Deletes the Ingress's issued certificate once no Ingress names its Secret.
    fn delete_issued(&mut self, secret: &str, uid: Option<&str>) -> Result<(), ReadError> {
        let resource = certificates();
        let mut issued = None;
        for f in self.input.reads.objects {
            if f.resource == resource
                && f.name == secret
                && made_for(&meta_of(&f.object)?, uid, None)
            {
                issued = Some(f);
                break;
            }
        }
        let Some(issued) = issued else {
            return Ok(());
        };
        if self.any_tls(|entry| entry.secret_name.as_deref() == Some(secret))? {
            return Ok(());
        }
        let target = Target {
            api_version: resource.api_version(),
            kind: "Certificate".to_owned(),
            plural: resource.resource,
            name: secret.to_owned(),
        };
        self.objects.push(Working {
            target,
            original: Some(issued.object.clone()),
            current: issued.object.clone(),
            operations: Vec::new(),
            deleted: true,
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hostnames_that_read_the_same_in_a_name_get_a_secret_each() {
        let long = format!("{}.example.test", ["a".repeat(60).as_str(); 3].join("."));
        for (ingress, hostnames) in [
            (
                "shop".to_owned(),
                ["shop.test", "a.b.test", "a-b.test", "a-b-test"].map(str::to_owned),
            ),
            (
                "s".repeat(60),
                ["w", "x", "y", "z"].map(|end| format!("{long}.{end}")),
            ),
        ] {
            let mut tls: Vec<IngressTLS> = Vec::new();
            for hostname in &hostnames {
                let secret = issued_secret_name(&ingress, hostname, &tls);
                assert!(secret.len() <= 253, "{secret}");
                tls = with_own_entry(&tls, hostname, &secret);
                assert_eq!(issued_secret_name(&ingress, hostname, &tls), secret);
            }
            let names: BTreeSet<_> = tls.iter().map(|t| &t.secret_name).collect();
            assert_eq!(names.len(), hostnames.len(), "{names:?}");
        }
    }
}
