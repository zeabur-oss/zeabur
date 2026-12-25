//! The addresses people reach the cluster on from outside, as the cluster's admin sets them.
//!
//! - `records`: the DNS records a domain should have, as written, in order. When set, they replace
//!   the records made from the Ingresses' `status.loadBalancer`, and the DNS check counts a domain
//!   as pointing here when it resolves to an A or AAAA value, or to an address a host name value
//!   resolves to. Behind NAT, a CDN or an external load balancer, the Ingress status holds an
//!   address no one reaches.
//! - `apiServer`: kube-apiserver's address, the `server` of an API token's kubeconfig. Zeabur knows
//!   kube-apiserver only by its in-cluster address.
//!
//! Both are kept as JSON in the settings ConfigMap under [`PUBLIC_ADDRESSES_KEY`]; empty keeps
//! the behaviour without them.

use std::net::{Ipv4Addr, Ipv6Addr};

use axum::extract::State;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use zeabur_core::problem::{Kind, Problem, Status};
use zeabur_kube::Cluster;
use zeabur_model::{AccessReview, DnsRecord, ObjectReference};

use super::{CONFIG_MAP, PUBLIC_ADDRESSES_KEY, Settings, can_change, read_stored, write_key};
use crate::error::{ApiError, Problems};
use crate::extract::Json;
use crate::handlers::{AppState, Person};

/// The most records the setting may hold.
pub const RECORDS_MAX: usize = 20;

/// The longest record type, such as `CNAME` or `ANAME`.
pub const TYPE_MAX: usize = 10;

/// The longest record value: a domain name's 253 characters.
pub const VALUE_MAX: usize = 253;

/// The longest kube-apiserver address.
pub const API_SERVER_MAX: usize = 2048;

/// The addresses people reach the cluster on.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PublicAddresses {
    /// The DNS records a domain should have, in order; empty: made from the Ingresses' status.
    #[serde(default)]
    pub records: Vec<DnsRecord>,
    /// kube-apiserver's `https` URL; absent: not known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_server: Option<String>,
}

/// The addresses to change; the ones left out stay as they are.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PublicAddressesChange {
    /// The DNS records a domain should have, in order; empty: made from the Ingresses' status.
    pub records: Option<Vec<DnsRecord>>,
    /// kube-apiserver's `https` URL; empty: not known.
    pub api_server: Option<String>,
}

impl PublicAddresses {
    /// These addresses with the ones `change` names.
    fn with(self, change: PublicAddressesChange) -> Self {
        Self {
            records: change.records.unwrap_or(self.records),
            api_server: change.api_server.or(self.api_server),
        }
    }

    const fn is_empty(&self) -> bool {
        self.records.is_empty() && self.api_server.is_none()
    }
}

/// One record as a person wrote it: the type trimmed and in upper case, the value trimmed.
///
/// # Errors
///
/// What is wrong with it, to show the person.
pub fn parse_record(record: &DnsRecord) -> Result<DnsRecord, String> {
    let kind = record.kind.trim().to_ascii_uppercase();
    let value = record.value.trim();
    if kind.is_empty() || kind.len() > TYPE_MAX || !kind.bytes().all(|b| b.is_ascii_alphanumeric())
    {
        return Err(format!(
            "{:?} is not a record type such as A, AAAA or CNAME.",
            record.kind.trim()
        ));
    }
    if value.is_empty() || value.chars().count() > VALUE_MAX || value.chars().any(char::is_control)
    {
        return Err(format!(
            "Give the {kind} record a value of at most {VALUE_MAX} characters on one line."
        ));
    }
    let valid = match kind.as_str() {
        "A" => value.parse::<Ipv4Addr>().is_ok(),
        "AAAA" => value.parse::<Ipv6Addr>().is_ok(),
        "CNAME" => DnsRecord::new(&kind, value).host().is_some(),
        _ => true,
    };
    if !valid {
        let wanted = match kind.as_str() {
            "A" => "an IPv4 address such as 203.0.113.10",
            "AAAA" => "an IPv6 address such as 2001:db8::10",
            _ => "a host name such as lb.example.com",
        };
        return Err(format!("The {kind} record needs {wanted}, not {value:?}."));
    }
    Ok(DnsRecord::new(&kind, value))
}

/// kube-apiserver's address as a person wrote it: an `https` URL of a host, with no user, query
/// or fragment.
///
/// # Errors
///
/// What is wrong with it, to show the person.
pub fn parse_api_server(text: &str) -> Result<String, String> {
    let text = text.trim();
    let wrong =
        || format!("{text:?} is not an https address such as https://k8s.example.com:6443.");
    if text.len() > API_SERVER_MAX {
        return Err(format!(
            "Give an address of at most {API_SERVER_MAX} characters."
        ));
    }
    let url = url::Url::parse(text).map_err(|_not_a_url| wrong())?;
    if url.scheme() != "https"
        || url.host_str().is_none_or(str::is_empty)
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(wrong());
    }
    Ok(text.to_owned())
}

/// A change as a person sent it, checked: each record once, in order, and the address.
///
/// # Errors
///
/// The first value that is wrong, or more than [`RECORDS_MAX`] records.
pub fn parse(change: &PublicAddresses) -> Result<PublicAddresses, String> {
    let mut records: Vec<DnsRecord> = Vec::new();
    for record in &change.records {
        let record = parse_record(record)?;
        if !records.contains(&record) {
            records.push(record);
        }
    }
    if records.len() > RECORDS_MAX {
        return Err(format!("Give at most {RECORDS_MAX} records."));
    }
    let api_server = change
        .api_server
        .as_deref()
        .filter(|text| !text.trim().is_empty())
        .map(parse_api_server)
        .transpose()?;
    Ok(PublicAddresses {
        records,
        api_server,
    })
}

/// The addresses kept in the settings ConfigMap, as `text` holds them; empty when there are none
/// or they do not read.
pub(crate) fn from_stored(text: Option<&str>) -> PublicAddresses {
    text.and_then(|text| serde_json::from_str::<PublicAddresses>(text).ok())
        .and_then(|stored| parse(&stored).ok())
        .unwrap_or_default()
}

/// The addresses for this person, empty where Zeabur keeps no settings, and why the ConfigMap
/// could not be read.
pub(crate) async fn read(
    cluster: &dyn Cluster,
    settings: &Settings,
) -> (PublicAddresses, Option<Status>) {
    let stored = read_stored(cluster, settings).await;
    (from_stored(stored.get(PUBLIC_ADDRESSES_KEY)), stored.errors)
}

/// The addresses people reach the cluster on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PublicAddressesSetting {
    /// `settings/public-addresses`.
    pub id: String,
    /// The addresses.
    #[serde(flatten)]
    pub addresses: PublicAddresses,
    /// The ConfigMap a change is kept in; absent where Zeabur keeps no settings.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stored_in: Option<ObjectReference>,
    /// Whether the person may change them.
    pub can_change: AccessReview,
    /// The settings ConfigMap, when it could not be read.
    pub errors: Vec<Status>,
}

async fn view(cluster: &dyn Cluster, settings: &Settings) -> PublicAddressesSetting {
    let stored = read_stored(cluster, settings).await;
    let can_change = can_change(cluster, settings, stored.object.is_some()).await;
    PublicAddressesSetting {
        id: "settings/public-addresses".to_owned(),
        addresses: from_stored(stored.get(PUBLIC_ADDRESSES_KEY)),
        stored_in: settings.namespace.as_deref().map(|namespace| {
            ObjectReference::complete("v1", "ConfigMap", Some(namespace), CONFIG_MAP)
        }),
        can_change,
        errors: stored.errors.into_iter().collect(),
    }
}

/// The DNS records a domain should have and kube-apiserver's address, as the cluster's admin set
/// them, and whether you may change them. Readable by everyone signed in.
#[utoipa::path(get, path = "/api/v1/settings/public-addresses", tag = "settings",
    operation_id = "getPublicAddresses",
    responses((status = 200, body = PublicAddressesSetting),
              Problems<401>))]
pub(crate) async fn get_setting(
    State(state): State<AppState>,
    Person(cluster): Person,
) -> Json<PublicAddressesSetting> {
    Json(view(cluster.as_ref(), &state.settings).await)
}

/// Changes the DNS records a domain should have, kube-apiserver's address, or both; what is left
/// out stays. No records go back to those the Ingresses' status gives. Writes the settings
/// ConfigMap as you. Who may: whoever may update (and create) the ConfigMap `zeabur-settings` in
/// Zeabur's namespace.
#[utoipa::path(patch, path = "/api/v1/settings/public-addresses", tag = "settings",
    operation_id = "setPublicAddresses",
    request_body = PublicAddressesChange,
    responses((status = 200, body = PublicAddressesSetting),
              Problems<400>,
              Problems<403>,
              Problems<409>))]
pub(crate) async fn set(
    State(state): State<AppState>,
    Person(cluster): Person,
    Json(change): Json<PublicAddressesChange>,
) -> Result<Json<PublicAddressesSetting>, ApiError> {
    let Some(namespace) = state.settings.namespace.clone() else {
        return Err(ApiError::from(Problem::new(
            Kind::BadRequest,
            "Zeabur runs on this computer and keeps no settings.",
        )));
    };
    let stored = read_stored(cluster.as_ref(), &state.settings).await;
    let kept = from_stored(stored.get(PUBLIC_ADDRESSES_KEY));
    let addresses = parse(&kept.with(change))
        .map_err(|detail| ApiError::from(Problem::new(Kind::BadRequest, detail)))?;
    let text = if addresses.is_empty() {
        None
    } else {
        Some(
            serde_json::to_string(&addresses)
                .map_err(|error| ApiError::from(Problem::new(Kind::Internal, error.to_string())))?,
        )
    };
    write_key(
        cluster.as_ref(),
        &namespace,
        &stored,
        PUBLIC_ADDRESSES_KEY,
        text.as_deref(),
    )
    .await?;
    Ok(Json(view(cluster.as_ref(), &state.settings).await))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(kind: &str, value: &str) -> DnsRecord {
        DnsRecord::new(kind, value)
    }

    #[test]
    fn records_keep_their_order_and_values_with_the_type_in_upper_case() {
        let change = PublicAddresses {
            records: vec![
                record(" a ", " 203.0.113.11 "),
                record("A", "203.0.113.10"),
                record("cname", "LB.example.com."),
                record("alias", "edge.example.net"),
                record("A", "203.0.113.11"),
            ],
            api_server: None,
        };
        assert_eq!(
            parse(&change).unwrap().records,
            [
                record("A", "203.0.113.11"),
                record("A", "203.0.113.10"),
                record("CNAME", "LB.example.com."),
                record("ALIAS", "edge.example.net"),
            ]
        );
    }

    #[test]
    fn a_known_type_needs_a_value_of_its_kind() {
        assert!(parse_record(&record("A", "2001:db8::10")).is_err());
        assert!(parse_record(&record("AAAA", "203.0.113.10")).is_err());
        assert!(parse_record(&record("AAAA", "2001:db8::10")).is_ok());
        assert!(parse_record(&record("CNAME", "203.0.113.10")).is_err());
        assert!(parse_record(&record("CNAME", "localhost")).is_err());
        assert!(parse_record(&record("ANAME", "anything at all")).is_ok());
        assert!(parse_record(&record("", "203.0.113.10")).is_err());
        assert!(parse_record(&record("A B", "203.0.113.10")).is_err());
        assert!(parse_record(&record("TXT", "")).is_err());
        assert!(parse_record(&record("TXT", "two\nlines")).is_err());
    }

    #[test]
    fn too_many_records_are_refused() {
        let change = PublicAddresses {
            records: (0..=RECORDS_MAX)
                .map(|n| record("A", &format!("203.0.113.{n}")))
                .collect(),
            api_server: None,
        };
        assert!(parse(&change).is_err());
    }

    #[test]
    fn the_api_server_is_an_https_url_of_a_host() {
        assert_eq!(
            parse_api_server(" https://k8s.example.com:6443 ").as_deref(),
            Ok("https://k8s.example.com:6443")
        );
        assert!(parse_api_server("https://rancher.example.com/k8s/clusters/c-1").is_ok());
        assert!(parse_api_server("https://[2001:db8::1]:6443").is_ok());
        assert!(parse_api_server("http://k8s.example.com:6443").is_err());
        assert!(parse_api_server("k8s.example.com:6443").is_err());
        assert!(parse_api_server("https://admin:secret@k8s.example.com").is_err());
        assert!(parse_api_server("https://k8s.example.com/?a=1").is_err());
    }

    #[test]
    fn a_blank_address_clears_it_and_stored_text_that_does_not_read_is_empty() {
        let change = PublicAddresses {
            records: Vec::new(),
            api_server: Some("  ".to_owned()),
        };
        assert!(parse(&change).unwrap().is_empty());
        assert_eq!(from_stored(Some("not json")), PublicAddresses::default());
        assert_eq!(
            from_stored(Some(r#"{"records":[{"type":"a","value":"203.0.113.10"}]}"#)).records,
            [record("A", "203.0.113.10")]
        );
    }
}
