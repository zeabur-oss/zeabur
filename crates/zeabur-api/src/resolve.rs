//! Looking up a domain from where Zeabur runs, for a route's trace.

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::net::{IpAddr, SocketAddr};
use std::pin::Pin;
use std::time::Duration;

use futures_util::StreamExt as _;
use simple_dns::rdata::RData;
use simple_dns::{CLASS, Name, Packet, PacketFlag, Question, RCODE, ResourceRecord, TYPE};
use tokio::net::UdpSocket;
use tokio::time::Instant;
pub use zeabur_gaps::Resolved;
use zeabur_gaps::Unresolved;
use zeabur_model::DnsRecord;

/// How long one lookup may take.
const TIMEOUT: Duration = Duration::from_secs(3);

/// How many names one request looks up at the same time.
const LOOKUPS: usize = 32;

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
                Ok(Err(error)) => match nameserver().await {
                    Some(server) if has_no_address(server, name).await => {
                        Resolved::NotFound(error.to_string())
                    }
                    _ => Resolved::Unknown,
                },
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

// RFC 1034 §3.6.2: a CNAME makes its owner an alias of its target. Start at
// QNAME and follow only those links, even if the answer lists them out of order.
// A record for an unrelated owner cannot establish that this name uses our edge.
fn chain<'a>(mut name: Name<'a>, records: &[ResourceRecord<'a>]) -> Vec<String> {
    let mut aliases = Vec::new();
    // RFC 1034 §§3.6.2, 5.2.2 require loop handling. In this single packet
    // each useful step consumes a distinct record. The record count therefore
    // bounds the walk without a visited set or additional recursive queries.
    for _ in 0..records.len() {
        // Internet addresses are A (RFC 1035 §3.4.1) and AAAA (RFC 3596
        // §§2.1–2.3). Zeabur requires one at the end of this chain before
        // counting aliases. A dangling or incomplete chain gives no evidence.
        if records.iter().any(|r| {
            r.class == CLASS::IN
                && r.name == name
                && matches!(r.rdata, RData::A(_) | RData::AAAA(_))
        }) {
            return aliases;
        }
        // Resume at the canonical name, as in RFC 1034 §4.3.2 step 3a.
        // Keep intermediate targets too: the configured edge can itself
        // be an alias for a different backend on each lookup.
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

// One query to the pod's own recursive resolver, and what `read` finds in a
// response that answers it. Keep getaddrinfo authoritative for addresses,
// including hosts-file overrides.
async fn ask<T>(
    server: SocketAddr,
    name: &str,
    kind: TYPE,
    read: impl FnOnce(Name<'_>, &Packet<'_>) -> Option<T>,
) -> Option<T> {
    // RFC 1034 §3.1: the trailing dot denotes the root in presentation
    // form. The packet encoder writes the root label (RFC 1035 §4.1.2).
    let name = Name::new(name.trim_end_matches('.')).ok()?;
    // RFC 5452 §9.2 calls for an unpredictable transaction ID. RFC 1035
    // §§4.1.1–4.1.2 define RD and the question. Ask for an IN address with
    // recursion desired, since a CNAME query would stop at the alias itself
    // (RFC 1034 §3.6.2) and would not establish a working address chain.
    let mut request = Packet::new_query(u16::from_be_bytes(zeabur_core::crypto::random().ok()?));
    request.set_flags(PacketFlag::RECURSION_DESIRED);
    request.questions.push(Question::new(
        name.clone(),
        kind.into(),
        CLASS::IN.into(),
        false,
    ));
    // RFC 1035 §4.2.1 specifies UDP port 53. Let the OS pick the local
    // port and connect to the selected resolver so the socket filters
    // replies by peer. See RFC 5452 §§9.1–9.2 for endpoint matching and
    // source port unpredictability. The address family here is the
    // resolver transport, independent of the type of address requested.
    let socket = UdpSocket::bind(if server.is_ipv4() {
        "0.0.0.0:0"
    } else {
        "[::]:0"
    })
    .await
    .ok()?;
    socket.connect(server).await.ok()?;
    socket.send(&request.build_bytes_vec().ok()?).await.ok()?;
    // Local receive capacity only. This query advertises no EDNS size.
    let mut buf = [0; 4096];
    let len = socket.recv(&mut buf).await.ok()?;
    let response = Packet::parse(buf.get(..len)?).ok()?;
    // RFC 5452 §9.1: match ID, name, class and type to the outstanding
    // question. RFC 1035 §4.1.1 defines QR, RCODE and TC. Discard a
    // truncated response (RFC 2181 §9). This optional probe leaves retries
    // and address resolution to the system lookup instead of retrying TCP.
    if response.id() != request.id()
        || !response.has_flags(PacketFlag::RESPONSE)
        || response.has_flags(PacketFlag::TRUNCATION)
        || !matches!(response.questions.as_slice(), [q] if q.qname == name && q.qtype == kind.into() && q.qclass == CLASS::IN.into())
    {
        return None;
    }
    read(name, &response)
}

async fn aliases(server: SocketAddr, name: &str, kind: TYPE) -> Option<Vec<String>> {
    ask(server, name, kind, |name, response| {
        if response.rcode() != RCODE::NoError {
            return None;
        }
        // RFC 1035 §4.1 distinguishes answers from authority and additional
        // data. Only the answer section can supply evidence for this walk.
        let aliases = chain(name, &response.answers);
        (!aliases.is_empty()).then_some(aliases)
    })
    .await
}

// Whether the resolver says that the name has no address. getaddrinfo reports
// a refused or failed lookup as the same kind of error as a missing name, and
// only the response code tells them apart. RFC 2308 §2.1: a Name Error means
// the name does not exist. §2.2: No Error without a record of the type asked
// for means no data. Any other code is a failure and proves nothing.
async fn has_no_address(server: SocketAddr, name: &str) -> bool {
    let missing = |kind| {
        ask(server, name, kind, move |_, response| {
            let code = response.rcode();
            if code == RCODE::NameError {
                return Some(true);
            }
            (code == RCODE::NoError).then(|| {
                !response
                    .answers
                    .iter()
                    .any(|r| matches!(r.rdata, RData::A(_) | RData::AAAA(_)))
            })
        })
    };
    let both = async { tokio::join!(missing(TYPE::A), missing(TYPE::AAAA)) };
    matches!(
        tokio::time::timeout(TIMEOUT, both).await,
        Ok((Some(true), Some(true)))
    )
}

// Zeabur deployment convention, not a DNS protocol requirement. Use the
// first usable nameserver in the pod's resolver configuration. Never send
// private cluster names to a hard-coded public fallback.
async fn nameserver() -> Option<SocketAddr> {
    let server = tokio::fs::read_to_string("/etc/resolv.conf")
        .await
        .ok()?
        .lines()
        .find_map(|line| {
            let mut fields = line.split_whitespace();
            if fields.next()? != "nameserver" {
                return None;
            }
            fields.next()?.parse::<IpAddr>().ok()
        })?;
    Some(SocketAddr::new(server, 53))
}

// A hosts-file mapping takes precedence over public aliases in the pod.
// This is local resolver policy, outside DNS. Match both the canonical name
// and aliases, normalizing the root dot and ASCII case (RFC 1034 §3.1,
// RFC 4343 §3). If the file is unreadable, rely on the system lookup alone.
fn can_probe(hosts: Option<&str>, name: &str) -> bool {
    let Some(hosts) = hosts else { return false };
    let name = name.trim_end_matches('.');
    !hosts.lines().any(|line| {
        let mut fields = line
            .split_once('#')
            .map_or(line, |(data, _)| data)
            .split_ascii_whitespace();
        fields.next().is_some_and(|ip| ip.parse::<IpAddr>().is_ok())
            && fields.any(|host| host.trim_end_matches('.').eq_ignore_ascii_case(name))
    })
}

/// [`all`] the domains of `ways`, with the records they are compared with.
pub(crate) fn ways<'a>(
    resolver: &dyn Resolve,
    ways: impl IntoIterator<Item = &'a Unresolved>,
) -> impl Future<Output = BTreeMap<String, Resolved>> {
    let (mut domains, mut records) = (BTreeSet::new(), BTreeSet::new());
    for ways in ways {
        domains.extend(ways.domains().map(str::to_owned));
        records.extend(ways.records().cloned());
    }
    all(resolver, domains, records)
}

/// Looks up `domains` and the host names of `records`, each once and many at a time. One without
/// an answer after twice [`TIMEOUT`] is unknown, however many there are.
pub(crate) async fn all(
    resolver: &dyn Resolve,
    domains: BTreeSet<String>,
    records: BTreeSet<DnsRecord>,
) -> BTreeMap<String, Resolved> {
    let has_alias = records.iter().any(|r| r.kind.eq_ignore_ascii_case("CNAME"));
    let server = if resolver.system_dns() && has_alias {
        nameserver().await
    } else {
        None
    };
    let targets = records.iter().filter_map(DnsRecord::host).collect();
    look_up_all(resolver, &domains, targets, server).await
}

async fn look_up_all(
    resolver: &dyn Resolve,
    domains: &BTreeSet<String>,
    targets: BTreeSet<String>,
    server: Option<SocketAddr>,
) -> BTreeMap<String, Resolved> {
    // Read once per batch, so changes take effect on the next recheck.
    let hosts = if server.is_some() {
        tokio::fs::read_to_string("/etc/hosts").await.ok()
    } else {
        None
    };
    let hosts = hosts.as_deref();
    let mut names = targets;
    names.extend(domains.iter().cloned());
    let deadline = Instant::now() + 2 * TIMEOUT;
    futures_util::stream::iter(names)
        .map(|name| async move {
            // Configured targets supply comparison IPs. We only need the
            // alias path of the domain being checked, not the target's path.
            let server = server.filter(|_| domains.contains(&name) && can_probe(hosts, &name));
            let answer = look_up(resolver, &name, server);
            let answer = tokio::time::timeout_at(deadline, answer).await;
            (name, answer.unwrap_or(Resolved::Unknown))
        })
        .buffer_unordered(LOOKUPS)
        .collect()
        .await
}

/// Keep the system lookup as the source of addresses and errors. Only fetch
/// alias evidence from `server`, within the same deadline.
async fn look_up(resolver: &dyn Resolve, name: &str, server: Option<SocketAddr>) -> Resolved {
    let evidence = async {
        let server = server?;
        // RFC 3596 §2.3 defines AAAA queries independently of A.
        // Zeabur tries IPv4 first, then IPv6 for IPv6-only chains.
        // Both share one local time budget (RFC 1034 §5.3.3 bounds
        // resolver work but does not prescribe this order or timeout).
        tokio::time::timeout(TIMEOUT, async {
            if let Some(chain) = aliases(server, name, TYPE::A).await {
                return Some(chain);
            }
            aliases(server, name, TYPE::AAAA).await
        })
        .await
        .ok()?
    };
    // Zeabur policy: the probe can enrich a successful system answer
    // but cannot turn a missing name or a timeout into a success.
    match tokio::join!(resolver.resolve(name), evidence) {
        (Resolved::Addresses(addresses), Some(aliases)) => Resolved::Aliased { addresses, aliases },
        (answer, _) => answer,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_aliases_cannot_override_hosts_file_entries() {
        let hosts = Some("192.0.2.10 app.test alias.test # public.test\n::1 local.test.\n");
        assert!(!can_probe(hosts, "APP.test."));
        assert!(!can_probe(hosts, "alias.test"));
        assert!(!can_probe(hosts, "local.test"));
        assert!(can_probe(hosts, "public.test"));
        assert!(can_probe(hosts, "sub.app.test"));
        assert!(!can_probe(None, "app.test"));
    }

    /// Never answers.
    struct Silent;

    impl Resolve for Silent {
        fn resolve<'a>(
            &'a self,
            _name: &'a str,
        ) -> Pin<Box<dyn Future<Output = Resolved> + Send + 'a>> {
            Box::pin(std::future::pending())
        }
    }

    #[tokio::test(start_paused = true)]
    async fn many_names_without_an_answer_take_no_longer_than_one() {
        let started = Instant::now();
        let names = (0..10 * LOOKUPS).map(|n| format!("{n}.example.test"));
        let answers = all(&Silent, names.collect(), BTreeSet::new()).await;
        assert!(answers.values().all(|a| *a == Resolved::Unknown));
        assert!(answers.contains_key("0.example.test"));
        assert_eq!(started.elapsed(), 2 * TIMEOUT);
    }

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

    /// A nameserver that answers every question with `code` and no records.
    async fn nameserver_saying(code: RCODE) -> SocketAddr {
        let socket = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let address = socket.local_addr().unwrap();
        tokio::spawn(async move {
            let mut buf = [0; 512];
            while let Ok((len, from)) = socket.recv_from(&mut buf).await {
                let mut reply = Packet::parse(&buf[..len]).unwrap().into_reply();
                *reply.rcode_mut() = code;
                let bytes = reply.build_bytes_vec().unwrap();
                socket.send_to(&bytes, from).await.unwrap();
            }
        });
        address
    }

    /// RFC 1034 §3.6.2: the owner of a CNAME is an alias. It stays one when another domain points
    /// to it.
    #[tokio::test]
    async fn a_domain_that_another_domain_points_to_keeps_its_aliases() {
        use simple_dns::rdata::{A, CNAME};
        let socket = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let server = socket.local_addr().unwrap();
        tokio::spawn(async move {
            let mut buf = [0; 512];
            while let Ok((len, from)) = socket.recv_from(&mut buf).await {
                let mut reply = Packet::parse(&buf[..len]).unwrap().into_reply();
                let asked = reply.questions[0].qname.clone();
                let edge = Name::new("lb.example.test").unwrap();
                let alias = RData::CNAME(CNAME(edge.clone()));
                let address = RData::A(A { address: 1 });
                reply.answers = vec![
                    ResourceRecord::new(asked, CLASS::IN, 60, alias),
                    ResourceRecord::new(edge, CLASS::IN, 60, address),
                ];
                let bytes = reply.build_bytes_vec().unwrap();
                socket.send_to(&bytes, from).await.unwrap();
            }
        });
        let names = |names: &[&str]| names.iter().map(|&n| n.to_owned()).collect();
        let address = |name: &str| (name.to_owned(), vec!["192.0.2.1".to_owned()]);
        let (both, target) = ("both.example.test", "target.example.test");
        let fixed = Fixed(BTreeMap::from([address(both), address(target)]));
        let domains = names(&[both]);
        let answers = look_up_all(&fixed, &domains, names(&[both, target]), Some(server)).await;
        assert!(
            matches!(&answers[both], Resolved::Aliased { aliases, .. } if aliases == &["lb.example.test"])
        );
        assert!(matches!(&answers[target], Resolved::Addresses(_)));
    }

    #[tokio::test]
    async fn only_an_answer_without_addresses_means_there_is_no_record() {
        for (code, missing) in [
            (RCODE::NameError, true),
            (RCODE::NoError, true),
            (RCODE::ServerFailure, false),
            (RCODE::Refused, false),
        ] {
            let server = nameserver_saying(code).await;
            assert_eq!(
                has_no_address(server, "app.example.test").await,
                missing,
                "{code:?}"
            );
        }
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
