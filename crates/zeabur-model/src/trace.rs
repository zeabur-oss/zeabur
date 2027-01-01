//! The way traffic travels to a service, hop by hop, and where it stops.

use k8s_openapi::jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::diagnosis::{Diagnosis, DiagnosisReason, Message};
use crate::health::Health;
use crate::readiness::{Condition, Readiness};
use crate::source::{Evidence, ObjectReference};

/// What kind of address a trace follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub enum AddressKind {
    /// A public domain, routed by an Ingress or an `HTTPRoute`.
    Domain,
    /// The private address other services of the cluster use: a Service's DNS name.
    Private,
}

/// How an address stands, said once: the first of these that holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub enum AddressState {
    /// Only a ready replica is missing, and the service's diagnoses say why.
    WaitsForService,
    /// The service is scaled to zero.
    Stopped,
    /// No replica is ready, so nothing would answer.
    NoReplica,
    /// The domain has no DNS record.
    NoRecord,
    /// The domain's certificate could not be issued.
    CertificateFailed,
    /// The domain points to another address: a CDN or proxy in front, or a record to change.
    Elsewhere,
    /// The domain's certificate is being issued, and no hop failed.
    Issuing,
    /// Every hop passes.
    Reachable,
    /// A hop failed.
    Unreachable,
    /// The cluster can't tell. A browser may, for a domain.
    Unknown,
}

impl AddressState {
    /// The state of an address whose hops together are `status`, for `domain`'s setup.
    #[must_use]
    pub fn of(status: HopStatus, domain: Option<&DomainCheck>) -> Self {
        match (domain.map(|d| d.setup), status) {
            (Some(DomainSetup::Invalid), _) => {
                if domain.is_some_and(|d| d.dns == DnsState::Missing) {
                    Self::NoRecord
                } else {
                    Self::CertificateFailed
                }
            }
            (Some(DomainSetup::Elsewhere), _) => Self::Elsewhere,
            (_, HopStatus::Failed) => Self::Unreachable,
            (Some(DomainSetup::Pending), _) => Self::Issuing,
            (_, HopStatus::Ok) => Self::Reachable,
            (_, HopStatus::Unknown) => Self::Unknown,
        }
    }

    /// How it shows. An address that waits for its service is not wrong itself.
    #[must_use]
    pub const fn health(self) -> Health {
        match self {
            Self::NoRecord | Self::CertificateFailed | Self::Unreachable => Health::Fail,
            Self::Elsewhere => Health::Warn,
            Self::Issuing => Health::Progress,
            Self::Reachable => Health::Ok,
            Self::WaitsForService | Self::Stopped | Self::NoReplica | Self::Unknown => Health::Idle,
        }
    }
}

/// One hop on the way to a service, in the order traffic takes them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub enum HopStep {
    /// The domain resolves to an address, looked up from where Zeabur runs.
    Dns,
    /// That address is the ingress controller's (the route's `status.loadBalancer`).
    Address,
    /// The ingress controller of the route's class has a ready replica.
    Controller,
    /// The certificate for the domain is issued (cert-manager's `Certificate`), or its Secret is
    /// there.
    Certificate,
    /// The route is taken up: an Ingress has an address in its status, an `HTTPRoute` is accepted
    /// by its Gateway.
    Route,
    /// The Service the route sends to exists, has the port the route names, and selects pods.
    Service,
    /// The Service's `targetPort` is a port of the containers.
    TargetPort,
    /// At least one of the pods is ready, so the Service sends to it.
    Ready,
}

/// How a hop fared.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub enum HopStatus {
    /// It passes.
    Ok,
    /// Traffic stops here.
    Failed,
    /// What Zeabur can read does not tell.
    Unknown,
}

/// One hop and what was seen there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct Hop {
    /// Which hop.
    pub step: HopStep,
    /// How it fared.
    pub status: HopStatus,
    /// The value it should have, as Kubernetes or DNS writes it, when one is known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected: Option<String>,
    /// The value seen, the same way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saw: Option<String>,
    /// What was seen, in one sentence.
    pub message: Message,
    /// The objects and fields it rests on.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub evidence: Vec<Evidence>,
    /// Why it failed. The API gives it in [`RouteTrace::problem`].
    #[serde(skip)]
    pub reason: Option<DiagnosisReason>,
}

/// The way to one address of a service.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct RouteTrace {
    /// A domain or the private address.
    pub kind: AddressKind,
    /// The domain (`*` for a rule without a host) or the Service's DNS name, with its port.
    pub address: String,
    /// The object that makes the address: the Ingress, `HTTPRoute` or Service.
    pub via: ObjectReference,
    /// The hops, in the order traffic takes them.
    pub hops: Vec<Hop>,
    /// `failed` when a hop failed, `unknown` when none failed and one is unknown, else `ok`.
    pub status: HopStatus,
    /// How it stands.
    pub state: AddressState,
    /// How `state` shows.
    pub health: Health,
    /// What keeps it from working. Absent while it waits for the service.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<Diagnosis>,
    /// For a domain with a host: where its DNS should point, where it points, and its
    /// certificate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub domain: Option<DomainCheck>,
}

/// Whether a domain's DNS sends it to the cluster, as looked up from where Zeabur runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub enum DnsState {
    /// It resolves to an address the route is served on.
    PointsHere,
    /// It resolves to other addresses: a CDN or proxy in front, or a record to change.
    Elsewhere,
    /// The lookup found no record.
    Missing,
    /// Not looked up, no answer in time, or no address of the route to compare with.
    Unknown,
}

/// A domain's certificate, as cert-manager reports it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct CertificateCheck {
    /// How it stands, with its ACME challenge: `Ok` issued, `Progress` issuing, `Fail` failed
    /// (cert-manager retries on its own), `Idle` when no `Certificate` manages it or it could not
    /// be read.
    pub health: Health,
    /// The `Certificate`, when one manages it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The `Certificate`'s kstatus readiness, when one manages it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub readiness: Option<Readiness>,
    /// The `Certificate`'s `status.conditions`, as cert-manager writes them.
    #[serde(default)]
    pub conditions: Vec<Condition>,
    /// cert-manager's reason (`Failed`, `DoesNotExist`) or the ACME challenge's state.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// cert-manager's own words, in English.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// When it expires (`status.notAfter`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub not_after: Option<Timestamp>,
    /// It failed because Let's Encrypt refused for its rate limit, in cert-manager's words.
    #[serde(default, skip_serializing_if = "crate::is_false")]
    pub rate_limited: bool,
}

impl CertificateCheck {
    /// Whether cert-manager's `message` says that Let's Encrypt refused for its rate limit.
    #[must_use]
    pub fn says_rate_limited(message: &str) -> bool {
        let message = message.to_ascii_lowercase();
        message.contains("ratelimited")
            || ["certificates", "new certificates", "orders", "new orders"]
                .iter()
                .any(|what| message.contains(&format!("too many {what}")))
    }
}

/// How far setting up a domain is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub enum DomainSetup {
    /// DNS points here, and the certificate, if any, is issued or not cert-manager's.
    Valid,
    /// A record is missing, or issuing the certificate failed.
    Invalid,
    /// cert-manager issues the certificate.
    Pending,
    /// DNS points at other addresses: a CDN in front, or a record to change.
    Elsewhere,
    /// DNS could not be checked.
    Unknown,
}

impl DomainSetup {
    /// The setup of a domain whose DNS is `dns` and whose certificate is `certificate`.
    #[must_use]
    pub const fn of(dns: DnsState, certificate: Option<Health>) -> Self {
        match (dns, certificate) {
            (DnsState::Missing, _) | (_, Some(Health::Fail)) => Self::Invalid,
            (_, Some(Health::Progress)) => Self::Pending,
            (DnsState::PointsHere, _) => Self::Valid,
            (DnsState::Elsewhere, _) => Self::Elsewhere,
            (DnsState::Unknown, _) => Self::Unknown,
        }
    }
}

/// What setting up a domain needs and how far it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct DomainCheck {
    /// The records the domain's DNS should have: the ones the cluster's admin set, else made from
    /// the route's `status.loadBalancer`, or another route's of the same class while it has none.
    /// Empty when none is known.
    pub records: Vec<DnsRecord>,
    /// Whether it points there.
    pub dns: DnsState,
    /// The addresses it resolved to.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub resolved: Vec<String>,
    /// Its certificate, when the route lists the host for HTTPS.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub certificate: Option<CertificateCheck>,
    /// How far its setup is, from `dns` and `certificate`.
    pub setup: DomainSetup,
    /// An sslip.io or nip.io name, which resolves to the address it carries and needs no record.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shared: bool,
    /// A name whose last label ends in a digit right before the dotted address, which reads as
    /// part of the address.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub read_as_address: bool,
}

/// A DNS record a domain should have, for the name the page shows it with.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DnsRecord {
    /// The record type, such as `A`, `AAAA` or `CNAME`.
    #[serde(rename = "type")]
    pub kind: String,
    /// The value, as written.
    pub value: String,
}

impl DnsRecord {
    /// A record of `kind` with `value`.
    #[must_use]
    pub fn new(kind: &str, value: &str) -> Self {
        Self {
            kind: kind.to_owned(),
            value: value.to_owned(),
        }
    }

    /// The records that send a name to `addresses`: an A or AAAA record per IP address, else one
    /// CNAME to the first host name, since a name with a CNAME can have no other record.
    #[must_use]
    pub fn for_addresses(addresses: &[String]) -> Vec<Self> {
        let ips: Vec<Self> = addresses
            .iter()
            .filter_map(|a| {
                let kind = match a.parse::<std::net::IpAddr>().ok()? {
                    std::net::IpAddr::V4(_) => "A",
                    std::net::IpAddr::V6(_) => "AAAA",
                };
                Some(Self::new(kind, a))
            })
            .collect();
        if !ips.is_empty() {
            return ips;
        }
        addresses
            .first()
            .map(|host| Self::new("CNAME", host))
            .into_iter()
            .collect()
    }

    /// The value as an IP address, written the way a resolver writes it.
    #[must_use]
    pub fn address(&self) -> Option<String> {
        self.value
            .trim()
            .parse::<std::net::IpAddr>()
            .ok()
            .map(|ip| ip.to_string())
    }

    /// The value as a host name to look up, when it is one.
    #[must_use]
    pub fn host(&self) -> Option<String> {
        let host = self.value.trim().trim_end_matches('.').to_ascii_lowercase();
        (self.address().is_none() && host.contains('.') && crate::kernel::dns::is_hostname(&host))
            .then_some(host)
    }
}

/// Whether `host` is an sslip.io or nip.io name.
#[must_use]
pub fn is_sslip(host: &str) -> bool {
    host.ends_with(".sslip.io") || host.ends_with(".nip.io")
}

/// Whether `host` is an sslip.io or nip.io name with a digit right before its dotted address
/// (`web-5.203.0.113.7.sslip.io`), which reads as part of the address.
#[must_use]
pub fn reads_as_address(host: &str) -> bool {
    let Some(rest) = host
        .strip_suffix(".sslip.io")
        .or_else(|| host.strip_suffix(".nip.io"))
    else {
        return false;
    };
    let labels: Vec<&str> = rest.split('.').collect();
    let Some((before, address)) = labels.len().checked_sub(4).map(|at| labels.split_at(at)) else {
        return false;
    };
    address
        .iter()
        .all(|n| (1..=3).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit()))
        && before
            .last()
            .is_some_and(|l| l.ends_with(|c: char| c.is_ascii_digit()))
}

impl RouteTrace {
    /// The first hop that failed.
    #[must_use]
    pub fn first_failure(&self) -> Option<&Hop> {
        self.hops.iter().find(|h| h.status == HopStatus::Failed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_sslip_name_is_told_from_one_that_reads_as_part_of_its_address() {
        assert!(is_sslip("web.203-0-113-7.sslip.io"));
        assert!(is_sslip("a.nip.io"));
        assert!(!is_sslip("sslip.io.example.com"));
        assert!(reads_as_address("web-5.203.0.113.7.sslip.io"));
        assert!(reads_as_address("5.203.0.113.7.nip.io"));
        assert!(!reads_as_address("web.203.0.113.7.sslip.io"));
        assert!(!reads_as_address("203.0.113.7.sslip.io"));
        assert!(!reads_as_address("web-5.203-0-113-7.sslip.io"));
        assert!(!reads_as_address("web-5.203.0.113.7.example.com"));
    }

    #[test]
    fn a_domain_setup_names_a_missing_record_or_failed_certificate_first() {
        assert_eq!(
            DomainSetup::of(DnsState::Missing, Some(Health::Progress)),
            DomainSetup::Invalid
        );
        assert_eq!(
            DomainSetup::of(DnsState::PointsHere, Some(Health::Fail)),
            DomainSetup::Invalid
        );
        assert_eq!(
            DomainSetup::of(DnsState::Elsewhere, Some(Health::Progress)),
            DomainSetup::Pending
        );
        assert_eq!(
            DomainSetup::of(DnsState::PointsHere, Some(Health::Idle)),
            DomainSetup::Valid
        );
        assert_eq!(
            DomainSetup::of(DnsState::Elsewhere, None),
            DomainSetup::Elsewhere
        );
        assert_eq!(
            DomainSetup::of(DnsState::Unknown, None),
            DomainSetup::Unknown
        );
    }

    #[test]
    fn an_address_says_the_setup_of_its_domain_before_what_its_hops_found() {
        let check = |dns, certificate| DomainCheck {
            records: Vec::new(),
            dns,
            resolved: Vec::new(),
            certificate: None,
            setup: DomainSetup::of(dns, certificate),
            shared: false,
            read_as_address: false,
        };
        let issuing = check(DnsState::PointsHere, Some(Health::Progress));
        for (status, domain, state) in [
            (
                HopStatus::Failed,
                Some(&check(DnsState::Missing, None)),
                AddressState::NoRecord,
            ),
            (
                HopStatus::Failed,
                Some(&check(DnsState::PointsHere, Some(Health::Fail))),
                AddressState::CertificateFailed,
            ),
            (
                HopStatus::Ok,
                Some(&check(DnsState::Elsewhere, None)),
                AddressState::Elsewhere,
            ),
            (HopStatus::Unknown, Some(&issuing), AddressState::Issuing),
            // A hop that failed needs someone; a certificate being issued does not.
            (HopStatus::Failed, Some(&issuing), AddressState::Unreachable),
            (
                HopStatus::Unknown,
                Some(&check(DnsState::Unknown, None)),
                AddressState::Unknown,
            ),
            (HopStatus::Ok, None, AddressState::Reachable),
        ] {
            assert_eq!(AddressState::of(status, domain), state);
        }
    }

    #[test]
    fn a_rate_limit_is_read_from_cert_managers_words() {
        assert!(CertificateCheck::says_rate_limited(
            "429 urn:ietf:params:acme:error:rateLimited: too many certificates already issued"
        ));
        assert!(CertificateCheck::says_rate_limited(
            "Too many new orders recently"
        ));
        assert!(!CertificateCheck::says_rate_limited(
            "DNS problem: NXDOMAIN"
        ));
    }
}
