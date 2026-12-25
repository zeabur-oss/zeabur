//! The domains new URLs are suggested under, and whether DNS sends each to the cluster.
//!
//! A suffix such as `apps.example.com` gives a new service the URL `<service>-<project>.<suffix>`.
//! One wildcard record, `*.apps.example.com`, sends every such URL to the cluster's ingress, and
//! each URL gets its own certificate from the cluster issuer (HTTP-01). A suffix can also be the
//! zone itself (`example.com`). `<address>.sslip.io` resolves to `<address>` with no record.
//!
//! The suffixes the server was started with (`ZEABUR_DOMAIN_SUFFIXES`, the chart's
//! `domains.suffixes`) are the default. A list chosen on the cluster page replaces it, kept in the
//! settings ConfigMap under [`DOMAIN_SUFFIXES_KEY`].
//!
//! The check looks up a name no one uses, `zeabur-check-<random>.<suffix>`, from where Zeabur
//! runs: only a wildcard record answers it. It points here when one of the addresses is the
//! cluster's: an A or AAAA value of the records the admin set ([`super::public_addresses`]), or,
//! without them, an address the cluster's Ingresses are served on (`status.loadBalancer`). A host
//! name among them is looked up too, and its addresses count; CNAME targets are not compared.

use std::collections::BTreeSet;
use std::net::{Ipv4Addr, Ipv6Addr};

use axum::extract::State;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use zeabur_core::problem::{Kind, Problem, Status};
use zeabur_kube::k8s_openapi::api::networking::v1::Ingress;
use zeabur_kube::{Cluster, ClusterExt as _};
use zeabur_model::{AccessReview, DnsRecord, DnsState, ObjectReference};

use super::{
    CONFIG_MAP, DOMAIN_SUFFIXES_KEY, PUBLIC_ADDRESSES_KEY, SettingSource, Settings, can_change,
    read_stored, write_key,
};
use crate::error::{ApiError, Problems, list_of};
use crate::extract::Json;
use crate::handlers::{AppState, Person};
use crate::resolve::Resolved;

/// The most suffixes a cluster may have.
pub const SUFFIXES_MAX: usize = 20;

/// A suffix as a person or the chart's values wrote it: trimmed, lower case, without `*.` or the
/// final dot, a domain name with at least two labels.
///
/// # Errors
///
/// What is wrong with `text`, to show the person.
pub fn parse_suffix(text: &str) -> Result<String, String> {
    let suffix = text
        .trim()
        .trim_start_matches("*.")
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if !zeabur_core::dns::is_dns_subdomain(&suffix) || !suffix.contains('.') {
        return Err(format!(
            "{:?} is not a domain name such as apps.example.com.",
            text.trim()
        ));
    }
    Ok(suffix)
}

/// The name of a `ClusterIssuer` as a person or the chart's values wrote it; `None` when empty.
///
/// # Errors
///
/// What is wrong with `text`, to show the person.
pub fn parse_cluster_issuer(text: &str) -> Result<Option<String>, String> {
    let issuer = text.trim();
    if issuer.is_empty() {
        return Ok(None);
    }
    if !zeabur_core::dns::is_dns_subdomain(issuer) {
        return Err(format!("{text:?} is not a ClusterIssuer's name"));
    }
    Ok(Some(issuer.to_owned()))
}

/// Suffixes separated by commas or lines, each once, in their order.
///
/// # Errors
///
/// The first suffix that is not a domain name, or more than [`SUFFIXES_MAX`].
pub fn parse_suffixes(text: &str) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    for part in text.split([',', '\n']).filter(|p| !p.trim().is_empty()) {
        let suffix = parse_suffix(part)?;
        if !out.contains(&suffix) {
            out.push(suffix);
        }
    }
    if out.len() > SUFFIXES_MAX {
        return Err(format!("Give at most {SUFFIXES_MAX} suffixes."));
    }
    Ok(out)
}

/// The address an sslip.io or nip.io suffix resolves to: `203-0-113-7.sslip.io`,
/// `203.0.113.7.sslip.io` or `2001-db8--1.sslip.io`.
#[must_use]
pub fn sslip_address(suffix: &str) -> Option<String> {
    let rest = suffix
        .strip_suffix(".sslip.io")
        .or_else(|| suffix.strip_suffix(".nip.io"))?;
    if let Ok(v4) = rest.parse::<Ipv4Addr>() {
        return Some(v4.to_string());
    }
    if rest.contains('.') {
        return None;
    }
    if let Ok(v4) = rest.replace('-', ".").parse::<Ipv4Addr>() {
        return Some(v4.to_string());
    }
    rest.replace('-', ":")
        .parse::<Ipv6Addr>()
        .ok()
        .map(|v6| v6.to_string())
}

/// The sslip.io suffix that carries `address`, with dashes so a name under it stays one label
/// deep: `203-0-113-7.sslip.io`, `2001-db8--1.sslip.io`. `None` when `address` is not an IP
/// address.
#[must_use]
pub fn sslip_suffix(address: &str) -> Option<String> {
    let ip: std::net::IpAddr = address.parse().ok()?;
    let dashed = ip.to_string().replace(['.', ':'], "-");
    Some(format!("{dashed}.sslip.io"))
}

/// `suffix` with an address written as dots (`203.0.113.7.sslip.io`) written with dashes.
///
/// A name that ends in a digit before a dotted address reads as part of it
/// (`web-5.203.0.113.7.sslip.io` is `5.203.0.113`), so the dashes keep the address apart.
#[must_use]
pub fn dashed_suffix(suffix: &str) -> String {
    let Some((rest, service)) = suffix
        .strip_suffix(".sslip.io")
        .map(|rest| (rest, "sslip"))
        .or_else(|| suffix.strip_suffix(".nip.io").map(|rest| (rest, "nip")))
    else {
        return suffix.to_owned();
    };
    if rest.parse::<Ipv4Addr>().is_ok() {
        format!("{}.{service}.io", rest.replace('.', "-"))
    } else {
        suffix.to_owned()
    }
}

/// The suffixes in use for this person, and where they come from.
pub(crate) async fn effective(
    cluster: &dyn Cluster,
    settings: &Settings,
) -> (Vec<String>, SettingSource, super::store::Stored) {
    let stored = read_stored(cluster, settings).await;
    let chosen = stored
        .get(DOMAIN_SUFFIXES_KEY)
        .and_then(|text| parse_suffixes(text).ok());
    match chosen {
        Some(list) => (list, SettingSource::Setting, stored),
        None => (
            settings.domains.suffixes.clone(),
            SettingSource::Default,
            stored,
        ),
    }
}

/// How DNS answers for one suffix.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SuffixCheck {
    /// The suffix, such as `apps.example.com`.
    pub name: String,
    /// The name looked up: one no one uses, so only a wildcard record answers it.
    pub probe: String,
    /// Whether it resolves to an address of the cluster's ingress.
    pub dns: DnsState,
    /// The addresses it resolved to.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub resolved: Vec<String>,
    /// For an sslip.io or nip.io suffix, the address it carries.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sslip: Option<String>,
    /// For an sslip.io or nip.io suffix whose address is no longer the ingress's, the sslip.io
    /// suffix that carries the first address of the records.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub moved_to: Option<String>,
}

/// The domains new URLs are suggested under.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DomainsSetting {
    /// `settings/domains`.
    pub id: String,
    /// The suffixes in use, the default first, each with its check.
    pub suffixes: Vec<SuffixCheck>,
    /// Whether they were chosen on the cluster page or come from the install.
    pub source: SettingSource,
    /// The suffixes Zeabur was installed with (`ZEABUR_DOMAIN_SUFFIXES`).
    pub default: Vec<String>,
    /// The records a suffix's wildcard should have: the ones the cluster's admin set, else made
    /// from the addresses the cluster's Ingresses are served on. Empty when none could be read.
    pub records: Vec<DnsRecord>,
    /// The `ClusterIssuer` a new URL's certificate comes from; absent: new URLs are HTTP only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cluster_issuer: Option<String>,
    /// The ConfigMap a change is kept in; absent where Zeabur keeps no settings.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stored_in: Option<ObjectReference>,
    /// Whether the person may change them.
    pub can_change: AccessReview,
    /// What could not be read.
    pub errors: Vec<Status>,
}

/// A change of the suffixes.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DomainsChange {
    /// The suffixes, the default first; `null` goes back to the ones Zeabur was installed with.
    pub suffixes: Option<Vec<String>>,
}

/// The addresses in `status.loadBalancer.ingress` of `ingresses`.
fn load_balancers(ingresses: &[Ingress]) -> Vec<String> {
    let mut out: Vec<String> = ingresses
        .iter()
        .filter_map(|i| i.status.as_ref()?.load_balancer.as_ref()?.ingress.as_ref())
        .flatten()
        .filter_map(|entry| entry.ip.clone().or_else(|| entry.hostname.clone()))
        .collect();
    out.sort();
    out.dedup();
    out
}

/// The cluster's ingress addresses as the person may read them: every namespace's Ingresses,
/// else Zeabur's own.
async fn target(
    cluster: &dyn Cluster,
    settings: &Settings,
    unreadable: &mut Vec<Status>,
) -> Vec<String> {
    let objects = match cluster.list::<Ingress>(None).await {
        Ok(objects) => objects,
        Err(error) => {
            if let Ok(refused) = error.into_unreadable(list_of::<Ingress>(None)) {
                unreadable.push(refused.into());
            }
            match &settings.namespace {
                Some(namespace) => cluster
                    .list::<Ingress>(Some(namespace))
                    .await
                    .unwrap_or_default(),
                None => Vec::new(),
            }
        }
    };
    load_balancers(&objects)
}

fn check(
    name: &str,
    probe: String,
    answer: Option<&Resolved>,
    records: &[DnsRecord],
    target: &BTreeSet<String>,
) -> SuffixCheck {
    // A wildcard probe gives us an ordinary answer for this concrete name
    // (RFC 4592 §3.3). Apply the same CNAME and IP rules as a service domain.
    let (dns, resolved) = Resolved::check(answer, records, target);
    let sslip = sslip_address(name);
    let moved_to = sslip
        .as_ref()
        .filter(|address| !target.contains(*address))
        .and_then(|_| records.iter().find_map(DnsRecord::address))
        .and_then(|first| sslip_suffix(&first));
    SuffixCheck {
        name: name.to_owned(),
        probe,
        dns,
        resolved,
        sslip,
        moved_to,
    }
}

async fn view(state: &AppState, cluster: &dyn Cluster) -> DomainsSetting {
    let settings = &state.settings;
    let (suffixes, source, stored) = effective(cluster, settings).await;
    let mut unreadable: Vec<Status> = stored.errors.clone().into_iter().collect();
    let can_change = can_change(cluster, settings, stored.object.is_some()).await;
    let public = super::public_addresses::from_stored(stored.get(PUBLIC_ADDRESSES_KEY)).records;
    let records = if public.is_empty() {
        DnsRecord::for_addresses(&target(cluster, settings, &mut unreadable).await)
    } else {
        public
    };
    let label = zeabur_core::crypto::random::<4>().map_or_else(
        |_| "0".to_owned(),
        |bytes| u32::from_be_bytes(bytes).to_string(),
    );
    let probes: Vec<String> = suffixes
        .iter()
        .map(|s| format!("zeabur-check-{label}.{s}"))
        .collect();
    let hosts: BTreeSet<String> = records.iter().filter_map(DnsRecord::host).collect();
    let answers = crate::resolve::all(
        state.resolver.as_ref(),
        probes.iter().cloned().chain(hosts).collect(),
        &records,
    )
    .await;
    let target = zeabur_gaps::public_addresses(&records, &answers);
    DomainsSetting {
        id: "settings/domains".to_owned(),
        suffixes: suffixes
            .iter()
            .zip(probes)
            .map(|(name, probe)| {
                let answer = answers.get(&probe);
                check(name, probe, answer, &records, &target)
            })
            .collect(),
        source,
        default: settings.domains.suffixes.clone(),
        records,
        cluster_issuer: settings.domains.cluster_issuer.clone(),
        stored_in: settings.namespace.as_deref().map(|namespace| {
            ObjectReference::complete("v1", "ConfigMap", Some(namespace), CONFIG_MAP)
        }),
        can_change,
        errors: unreadable,
    }
}

/// The domains new URLs are suggested under, whether a wildcard record sends each to the
/// cluster, the addresses it should point to, and whether you may change them. Readable by
/// everyone signed in; each request looks the suffixes up again.
#[utoipa::path(get, path = "/api/v1/settings/domains", tag = "settings",
    operation_id = "getDomains",
    responses((status = 200, body = DomainsSetting),
              Problems<401>))]
pub(crate) async fn get_setting(
    State(state): State<AppState>,
    Person(cluster): Person,
) -> Json<DomainsSetting> {
    Json(view(&state, cluster.as_ref()).await)
}

/// Changes the domains new URLs are suggested under, or goes back to the ones Zeabur was
/// installed with (`null`), by writing the settings ConfigMap as you. Existing URLs keep their
/// names. Who may: whoever may update (and create) the ConfigMap `zeabur-settings` in Zeabur's
/// namespace.
#[utoipa::path(put, path = "/api/v1/settings/domains", tag = "settings",
    operation_id = "setDomains",
    request_body = DomainsChange,
    responses((status = 200, body = DomainsSetting),
              Problems<400>,
              Problems<403>,
              Problems<409>))]
pub(crate) async fn set(
    State(state): State<AppState>,
    Person(cluster): Person,
    Json(change): Json<DomainsChange>,
) -> Result<Json<DomainsSetting>, ApiError> {
    let Some(namespace) = state.settings.namespace.clone() else {
        return Err(ApiError::from(Problem::new(
            Kind::BadRequest,
            "Zeabur runs on this computer and keeps no settings: start it with \
             --domain-suffixes instead.",
        )));
    };
    let text = change
        .suffixes
        .map(|list| parse_suffixes(&list.join("\n")).map(|list| list.join("\n")))
        .transpose()
        .map_err(|detail| ApiError::from(Problem::new(Kind::BadRequest, detail)))?;
    let stored = read_stored(cluster.as_ref(), &state.settings).await;
    write_key(
        cluster.as_ref(),
        &namespace,
        &stored,
        DOMAIN_SUFFIXES_KEY,
        text.as_deref(),
    )
    .await?;
    Ok(Json(view(&state, cluster.as_ref()).await))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use serde_json::json;

    use super::*;

    #[test]
    fn suffixes_are_domain_names_once_each() {
        assert_eq!(
            parse_suffixes("*.Apps.example.com., example.com\napps.example.com").unwrap(),
            ["apps.example.com", "example.com"]
        );
        assert_eq!(parse_suffixes(" , ").unwrap(), Vec::<String>::new());
        assert!(parse_suffix("localhost").is_err());
        assert!(parse_suffix("apps_example.com").is_err());
    }

    #[test]
    fn sslip_suffixes_carry_their_address() {
        assert_eq!(
            sslip_address("203-0-113-7.sslip.io").as_deref(),
            Some("203.0.113.7")
        );
        assert_eq!(
            sslip_address("203.0.113.7.nip.io").as_deref(),
            Some("203.0.113.7")
        );
        assert_eq!(
            sslip_address("2001-db8--1.sslip.io").as_deref(),
            Some("2001:db8::1")
        );
        assert_eq!(sslip_address("apps.sslip.io"), None);
        assert_eq!(sslip_address("apps.example.com"), None);
    }

    #[test]
    fn a_suffix_writes_its_address_in_one_label() {
        assert_eq!(
            sslip_suffix("203.0.113.7").as_deref(),
            Some("203-0-113-7.sslip.io")
        );
        assert_eq!(
            sslip_suffix("2001:db8::1").as_deref(),
            Some("2001-db8--1.sslip.io")
        );
        assert_eq!(sslip_suffix("lb.example.com"), None);
        assert_eq!(
            dashed_suffix("172.238.20.4.sslip.io"),
            "172-238-20-4.sslip.io"
        );
        assert_eq!(dashed_suffix("10.0.0.1.nip.io"), "10-0-0-1.nip.io");
        assert_eq!(
            dashed_suffix("203-0-113-7.sslip.io"),
            "203-0-113-7.sslip.io"
        );
        assert_eq!(dashed_suffix("apps.example.com"), "apps.example.com");
    }

    fn addresses(list: &[&str]) -> BTreeSet<String> {
        list.iter().map(|a| (*a).to_owned()).collect()
    }

    #[test]
    fn a_sslip_suffix_names_where_to_move_when_its_address_is_no_longer_the_ingress() {
        let records = DnsRecord::for_addresses(&["198.51.100.1".to_owned()]);
        let target = addresses(&["198.51.100.1"]);
        let moved = check(
            "203-0-113-7.sslip.io",
            String::new(),
            None,
            &records,
            &target,
        );
        assert_eq!(moved.moved_to.as_deref(), Some("198-51-100-1.sslip.io"));
        let here = check(
            "198-51-100-1.sslip.io",
            String::new(),
            None,
            &records,
            &target,
        );
        assert_eq!(here.moved_to, None);
        let plain = check("apps.example.com", String::new(), None, &records, &target);
        assert_eq!(plain.moved_to, None);
        assert_eq!(
            check(
                "203-0-113-7.sslip.io",
                String::new(),
                None,
                &[],
                &BTreeSet::new()
            )
            .moved_to,
            None
        );
    }

    #[test]
    fn a_suffix_points_here_when_an_address_is_the_ingress() {
        let ingress =
            |value: serde_json::Value| -> Ingress { serde_json::from_value(value).unwrap() };
        let lb = load_balancers(&[
            ingress(json!({"status": {"loadBalancer": {"ingress": [{"ip": "203.0.113.7"}]}}})),
            ingress(
                json!({"status": {"loadBalancer": {"ingress": [{"ip": "203.0.113.7"}, {"hostname": "lb.example.net"}]}}}),
            ),
            ingress(json!({"status": {}})),
        ]);
        assert_eq!(lb, ["203.0.113.7", "lb.example.net"]);
        let records = DnsRecord::for_addresses(&lb);
        let target = zeabur_gaps::public_addresses(&records, &BTreeMap::new());
        let here = Resolved::Addresses(vec!["203.0.113.7".to_owned()]);
        let away = Resolved::Addresses(vec!["198.51.100.1".to_owned()]);
        let none = Resolved::NotFound("no such host".to_owned());
        let probe = || "zeabur-check-1.apps.example.com".to_owned();
        let dns = |answer: &Resolved, target: &BTreeSet<String>| {
            check("apps.example.com", probe(), Some(answer), &records, target).dns
        };
        assert_eq!(dns(&here, &target), DnsState::PointsHere);
        assert_eq!(dns(&away, &target), DnsState::Elsewhere);
        assert_eq!(dns(&none, &target), DnsState::Missing);
        assert_eq!(dns(&here, &BTreeSet::new()), DnsState::Unknown);
    }

    #[test]
    fn a_host_name_target_counts_by_the_addresses_it_resolves_to() {
        let records = DnsRecord::for_addresses(&["lb.example.net".to_owned()]);
        let resolved = BTreeMap::from([(
            "lb.example.net".to_owned(),
            Resolved::Addresses(vec!["192.0.2.5".to_owned()]),
        )]);
        let target = zeabur_gaps::public_addresses(&records, &resolved);
        for answer in [
            Resolved::Addresses(vec!["192.0.2.5".to_owned()]),
            Resolved::Aliased {
                aliases: vec!["lb.example.net.".to_owned()],
                addresses: vec!["192.0.2.99".to_owned()],
            },
        ] {
            assert_eq!(
                check(
                    "apps.example.com",
                    String::new(),
                    Some(&answer),
                    &records,
                    &target
                )
                .dns,
                DnsState::PointsHere
            );
        }
    }
}
