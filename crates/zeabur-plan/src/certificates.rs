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
//!   `Certificate` that cert-manager made for the hostname's previous Secret is deleted.
//! - Only an Ingress names its certificates. The certificates of an `HTTPRoute` come from the
//!   listener of its Gateway, which is the cluster's, not the project's: such a change is refused.
//!
//! The API checks an own certificate (key, hostname, expiry) before it plans; the plan takes it
//! only as a [`CheckedCertificate`].
//!
//! [cm-ingress]: https://cert-manager.io/docs/usage/ingress/
//! [le-challenges]: https://letsencrypt.org/docs/challenge-types/
//! [k8s-tls]: https://kubernetes.io/docs/concepts/configuration/secret/#tls-secrets

use std::collections::BTreeMap;

use k8s_openapi::ByteString;
use k8s_openapi::api::core::v1::Secret;
use k8s_openapi::api::networking::v1::{Ingress, IngressRule, IngressSpec, IngressTLS};
use k8s_openapi::apimachinery::pkg::apis::meta::v1::{ObjectMeta, OwnerReference};
use k8s_openapi::jiff::Timestamp;
use serde_json::{Value, json};
use zeabur_model::adapters::traefik;

use crate::access::owner_of;
use crate::change::{CertificateSource, ObjectName, RouteRef, Target, Warning};
use crate::checks::ResourceRef;
use crate::edit::LAST_APPLIED;
use crate::error_pages::errors_spec;
use crate::fields::Step;
use crate::json::{add, meta_of, pointer, remove, replace, test};
use crate::plan::{ErrorKind, PlanError, Planner, Working, error, ingress_target, to_json};
use crate::route::read_ingress;
use crate::route_backend::{Feature, backend, unsupported};
use crate::rules::route_name;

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

/// The Secret cert-manager fills for `hostname`: `<ingress>-tls` while no other entry names it.
pub(crate) fn issued_secret_name(ingress: &str, hostname: &str, tls: &[IngressTLS]) -> String {
    let first = format!("{ingress}-tls");
    let taken = tls.iter().any(|t| {
        t.secret_name.as_deref() == Some(first.as_str())
            && !t.hosts.iter().flatten().all(|h| h == hostname)
    });
    if !taken {
        return first;
    }
    let mut name = route_name(ingress, hostname);
    name.truncate(249);
    name.push_str("-tls");
    name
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
pub(crate) fn tls_of(object: &Value) -> Vec<IngressTLS> {
    read_ingress(object)
        .spec
        .unwrap_or_default()
        .tls
        .unwrap_or_default()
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
fn issuing_others(object: &Value, hostname: &str) -> bool {
    let annotations = meta_of(object).annotations.unwrap_or_default();
    let named = [CLUSTER_ISSUER, ISSUER]
        .iter()
        .any(|key| annotations.contains_key(*key));
    named && rule_hosts(object).iter().any(|h| h != hostname)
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
    } else if listed.contains(&traefik::redirect_name(ingress, hostname)) {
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
) -> Ingress {
    let meta = meta_of(from);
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
    let source = read_ingress(from).spec.unwrap_or_default();
    let rules: Vec<IngressRule> = source
        .rules
        .into_iter()
        .flatten()
        .filter(|r| r.host.as_deref() == Some(hostname))
        .collect();
    Ingress {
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
    }
}

/// The Secret the `tls` entry of `hostname` names.
#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
fn listed_secret(object: &Value, hostname: &str) -> Option<String> {
    listed(&tls_of(object), hostname).and_then(|t| t.secret_name.clone())
}

#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
fn rule_hosts(object: &Value) -> Vec<String> {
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
        if !rule_hosts(&object).contains(&hostname) {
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
            CertificateSource::Own { .. } if issuing_others(&self.current(index), &hostname) => {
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
        let meta = meta_of(&current);
        let ingress = route.name.as_str();
        let in_maintenance = self.maintenance_ingress(ingress, hostname).is_some();
        refuse_move(&meta, ingress, hostname, in_maintenance)?;
        let services = read_ingress(&current)
            .spec
            .unwrap_or_default()
            .rules
            .into_iter()
            .flatten()
            .filter(|r| r.host.as_deref() == Some(hostname))
            .flat_map(|r| r.http.into_iter().flat_map(|h| h.paths))
            .filter_map(|p| p.backend.service.map(|s| s.name))
            .collect();
        let name = self.own_route_name(&services, ingress, hostname)?;
        let pages = traefik::middlewares(&meta)
            .contains(&traefik::error_pages_name(ingress))
            .then(|| traefik::error_pages_name(&name));
        if let Some(pages) = &pages {
            let spec = errors_spec(&self.page_server()?);
            self.created_middleware(pages, None, spec)?;
        }
        let namespace = self.input.snapshot.namespace.clone();
        let body = moved_ingress(&current, &namespace, &name, hostname, pages.as_deref());
        let issued = listed_secret(&current, hostname);
        self.remove_domain(route, hostname)?;
        if let Some(issued) = issued {
            self.delete_issued(&issued, ingress);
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
        let annotations = meta_of(&current).annotations;
        let tls = tls_of(&current);
        let own = own_secret_name(ingress, hostname);
        let mut operations = self.annotate(index, annotations.as_ref(), Some(issuer))?;
        let entry = listed(&tls, hostname);
        let replaced = entry.and_then(|t| t.secret_name.as_deref()) == Some(own.as_str());
        if entry.is_none() || replaced {
            let entries =
                with_own_entry(&tls, hostname, &issued_secret_name(ingress, hostname, &tls));
            operations.extend(self.set_tls(index, &current, &entries)?);
        }
        let changed = !operations.is_empty();
        self.patch(index, operations)?;
        if replaced && self.input.snapshot.secret(&own).is_some() {
            self.delete(&secrets(), &own, None)?;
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
        let annotations = meta_of(&current).annotations;
        let named = annotations
            .as_ref()
            .is_some_and(|a| a.contains_key(CLUSTER_ISSUER) || a.contains_key(ISSUER));
        let others: Vec<String> = rule_hosts(&current)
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
        let tls = tls_of(&current);
        let secret = own_secret_name(ingress, hostname);
        let previous = listed(&tls, hostname).and_then(|t| t.secret_name.clone());
        let mut operations = self.annotate(index, annotations.as_ref(), None)?;
        if previous.as_deref() != Some(secret.as_str()) {
            operations.extend(self.set_tls(
                index,
                &current,
                &with_own_entry(&tls, hostname, &secret),
            )?);
        }
        self.patch(index, operations)?;
        let owner = owner_of(&meta_of(&current));
        self.own_secret(&secret, owner.as_ref(), &checked)?;
        if let Some(previous) = previous.filter(|p| named && *p != secret) {
            self.delete_issued(&previous, ingress);
        }
        self.warnings.push(Warning::OwnCertificate {
            hostname: hostname.to_owned(),
            not_after: checked.not_after,
        });
        Ok(())
    }

    /// The operations that make the Ingress name `issuer` only, or no issuer for `None`.
    #[expect(
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    fn annotate(
        &mut self,
        index: usize,
        annotations: Option<&BTreeMap<String, String>>,
        issuer: Option<&str>,
    ) -> Result<Vec<Value>, PlanError> {
        let mut operations = Vec::new();
        let now = |key: &str| annotations.and_then(|a| a.get(key)).cloned();
        for key in [CLUSTER_ISSUER, ISSUER] {
            let wanted = (key == CLUSTER_ISSUER).then_some(issuer).flatten();
            let before = now(key);
            if before.as_deref() == wanted {
                continue;
            }
            self.claim(
                index,
                &[
                    Step::field("metadata"),
                    Step::field("annotations"),
                    Step::field(key),
                ],
                "annotations",
            )?;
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
        Ok(operations)
    }

    #[expect(
        clippy::disallowed_methods,
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    fn set_tls(
        &mut self,
        index: usize,
        current: &Value,
        entries: &[IngressTLS],
    ) -> Result<Vec<Value>, PlanError> {
        self.claim(index, &[Step::field("spec"), Step::field("tls")], "tls")?;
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

    /// Creates or updates the `kubernetes.io/tls` Secret `name`.
    fn own_secret(
        &mut self,
        name: &str,
        owner: Option<&OwnerReference>,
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
            let metadata = self.owned_metadata(name, owner);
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

    /// Deletes the `Certificate` cert-manager made for Secret `secret` of Ingress `ingress`, if
    /// it was read and the Ingress owns it.
    /// Deletes ingress-shim's Certificate for `secret`. The generic delete refuses it, as the
    /// Ingress owns it; the Ingress no longer names an issuer, so nothing makes it again.
    fn delete_issued(&mut self, secret: &str, ingress: &str) {
        let resource = certificates();
        let issued = self.input.reads.objects.iter().find(|f| {
            f.resource == resource
                && f.name == secret
                && meta_of(&f.object)
                    .owner_references
                    .iter()
                    .flatten()
                    .any(|o| o.kind == "Ingress" && o.name == ingress)
        });
        let Some(issued) = issued else {
            return;
        };
        let target = Target {
            api_version: resource.api_version(),
            kind: "Certificate".to_owned(),
            plural: resource.resource.clone(),
            name: secret.to_owned(),
        };
        self.objects.push(Working {
            target,
            original: Some(issued.object.clone()),
            current: issued.object.clone(),
            operations: Vec::new(),
            owners: Vec::new(),
            deleted: true,
            foreground: false,
        });
    }
}
