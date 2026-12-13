//! Looking up a domain from where Zeabur runs, for a route's trace.

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::net::{IpAddr, SocketAddr};
use std::pin::Pin;
use std::time::Duration;

use simple_dns::rdata::RData;
use simple_dns::{CLASS, Name, Packet, PacketFlag, Question, RCODE, ResourceRecord, TYPE};
use tokio::net::UdpSocket;
pub use zeabur_gaps::Resolved;
use zeabur_model::DnsRecord;

/// How long one lookup may take.
const TIMEOUT: Duration = Duration::from_secs(3);

/// Looks names up.
pub trait Resolve: Send + Sync {
    /// The addresses of `name`.
    fn resolve<'a>(&'a self, name: &'a str) -> Pin<Box<dyn Future<Output = Resolved> + Send + 'a>>;

    /// Whether to supplement system lookups with CNAME evidence.
    fn system_dns(&self) -> bool {
        false
    }
}

/// The system's resolver, as the server's process sees it.
#[derive(Debug, Clone, Copy, Default)]
pub struct System;

impl Resolve for System {
    fn system_dns(&self) -> bool {
        true
    }

    fn resolve<'a>(&'a self, name: &'a str) -> Pin<Box<dyn Future<Output = Resolved> + Send + 'a>> {
        Box::pin(async move {
            match tokio::time::timeout(TIMEOUT, tokio::net::lookup_host((name, 443))).await {
                Ok(Ok(addresses)) => Resolved::Addresses(
                    addresses
                        .map(|a| a.ip().to_string())
                        .collect::<BTreeSet<_>>()
                        .into_iter()
                        .collect(),
                ),
                Ok(Err(error)) => Resolved::NotFound(error.to_string()),
                Err(_) => Resolved::Unknown,
            }
        })
    }
}

/// Fixed answers, for tests; a name it does not know is not found. A `*.` name answers for one
/// label under it, as a wildcard record does.
#[derive(Debug, Clone, Default)]
pub struct Fixed(pub BTreeMap<String, Vec<String>>);

impl Resolve for Fixed {
    fn resolve<'a>(&'a self, name: &'a str) -> Pin<Box<dyn Future<Output = Resolved> + Send + 'a>> {
        let wildcard = name.split_once('.').map(|(_, rest)| format!("*.{rest}"));
        let found = self
            .0
            .get(name)
            .or_else(|| wildcard.and_then(|w| self.0.get(&w)));
        let answer = found.map_or_else(
            || Resolved::NotFound(format!("no such host: {name}")),
            |addresses| Resolved::Addresses(addresses.clone()),
        );
        Box::pin(async move { answer })
    }
}

// Only follow records reachable from the question, and require an address
// at the end. Additional unrelated aliases must never validate a domain.
fn chain<'a>(mut name: Name<'a>, records: &[ResourceRecord<'a>]) -> Vec<String> {
    let mut aliases = Vec::new();
    for _ in 0..records.len() {
        if records.iter().any(|r| {
            r.class == CLASS::IN
                && r.name == name
                && matches!(r.rdata, RData::A(_) | RData::AAAA(_))
        }) {
            return aliases;
        }
        let Some(next) = records.iter().find_map(|r| {
            if let RData::CNAME(target) = &r.rdata
                && r.class == CLASS::IN
                && r.name == name
            {
                Some(&target.0)
            } else {
                None
            }
        }) else {
            break;
        };
        aliases.push(next.to_string());
        name = next.clone();
    }
    Vec::new()
}

// A best-effort extra query to the pod's own recursive resolver. Keep
// getaddrinfo authoritative for addresses, including hosts-file overrides.
async fn aliases(server: IpAddr, name: &str, kind: TYPE) -> Option<Vec<String>> {
    let name = Name::new(name.trim_end_matches('.')).ok()?;
    let mut request = Packet::new_query(u16::from_be_bytes(zeabur_core::crypto::random().ok()?));
    request.set_flags(PacketFlag::RECURSION_DESIRED);
    request.questions.push(Question::new(
        name.clone(),
        kind.into(),
        CLASS::IN.into(),
        false,
    ));
    let socket = UdpSocket::bind(if server.is_ipv4() {
        "0.0.0.0:0"
    } else {
        "[::]:0"
    })
    .await
    .ok()?;
    socket.connect(SocketAddr::new(server, 53)).await.ok()?;
    socket.send(&request.build_bytes_vec().ok()?).await.ok()?;
    let mut buf = [0; 4096];
    let len = socket.recv(&mut buf).await.ok()?;
    let response = Packet::parse(buf.get(..len)?).ok()?;
    if response.id() != request.id()
        || !response.has_flags(PacketFlag::RESPONSE)
        || response.rcode() != RCODE::NoError
        || response.has_flags(PacketFlag::TRUNCATION)
        || !matches!(response.questions.as_slice(), [q] if q.qname == name && q.qtype == kind.into() && q.qclass == CLASS::IN.into())
    {
        return None;
    }
    let aliases = chain(name, &response.answers);
    (!aliases.is_empty()).then_some(aliases)
}

async fn nameserver() -> Option<IpAddr> {
    tokio::fs::read_to_string("/etc/resolv.conf")
        .await
        .ok()?
        .lines()
        .find_map(|line| {
            let mut fields = line.split_whitespace();
            if fields.next()? != "nameserver" {
                return None;
            }
            fields.next()?.parse().ok()
        })
}

/// Keep the system lookup as the source of addresses and errors. Only fetch
/// alias evidence for clusters with a configured CNAME, within the same deadline.
pub(crate) async fn all(
    resolver: &dyn Resolve,
    names: Vec<String>,
    records: &[DnsRecord],
) -> BTreeMap<String, Resolved> {
    let server =
        if resolver.system_dns() && records.iter().any(|r| r.kind.eq_ignore_ascii_case("CNAME")) {
            nameserver().await
        } else {
            None
        };
    let answers = futures_util::future::join_all(names.iter().map(|name| async {
        let evidence = async {
            let server = server?;
            if records
                .iter()
                .filter_map(DnsRecord::host)
                .any(|host| host == *name)
            {
                return None;
            }
            tokio::time::timeout(TIMEOUT, async {
                if let Some(chain) = aliases(server, name, TYPE::A).await {
                    return Some(chain);
                }
                aliases(server, name, TYPE::AAAA).await
            })
            .await
            .ok()?
        };
        match tokio::join!(resolver.resolve(name), evidence) {
            (Resolved::Addresses(addresses), Some(aliases)) => {
                Resolved::Aliased { addresses, aliases }
            }
            (answer, _) => answer,
        }
    }))
    .await;
    names.into_iter().zip(answers).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_system_resolver_finds_localhost_and_fixed_answers_only_what_they_know() {
        let local = System.resolve("localhost").await;
        assert!(
            matches!(&local, Resolved::Addresses(a) if a.iter().any(|a| a == "127.0.0.1" || a == "::1")),
            "{local:?}"
        );
        let fixed = Fixed(BTreeMap::from([(
            "a.example.test".to_owned(),
            vec!["192.0.2.1".to_owned()],
        )]));
        assert_eq!(
            fixed.resolve("a.example.test").await,
            Resolved::Addresses(vec!["192.0.2.1".to_owned()])
        );
        assert!(matches!(
            fixed.resolve("b.example.test").await,
            Resolved::NotFound(_)
        ));
    }

    #[test]
    fn only_connected_aliases_ending_in_an_address_count() {
        use simple_dns::rdata::{A, CNAME};
        let name = |s: &'static str| Name::new(s).unwrap();
        let alias =
            |a, b| ResourceRecord::new(name(a), CLASS::IN, 60, RData::CNAME(CNAME(name(b))));
        let mut records = vec![
            alias("unrelated.test.", "node.test."),
            alias("edge.test.", "node.test."),
            alias("app.test.", "edge.test."),
        ];
        assert_eq!(chain(name("app.test."), &records), Vec::<String>::new());
        records.push(ResourceRecord::new(
            name("node.test."),
            CLASS::IN,
            60,
            RData::A(A { address: 1 }),
        ));
        assert_eq!(
            chain(name("app.test."), &records),
            ["edge.test", "node.test"]
        );
        records[3] = alias("node.test.", "app.test.");
        assert_eq!(chain(name("app.test."), &records), Vec::<String>::new());
    }
}
