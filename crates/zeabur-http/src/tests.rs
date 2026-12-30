use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use http::Request;
use http_body_util::Full;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;

use super::*;

fn public() -> Reach {
    Reach::Public(Arc::default())
}

#[test]
fn a_message_names_an_address_by_its_scheme_host_and_path() {
    for (url, expected) in [
        (
            "https://me:word@cdn.test:8443/a@b/c?signature=abc#part",
            "https://cdn.test:8443/a@b/c",
        ),
        ("https://cdn.test?signature=abc", "https://cdn.test"),
        ("/a?signature=abc", "/a"),
    ] {
        assert_eq!(named(url), expected);
    }
}

#[test]
fn the_server_never_reaches_its_own_host_or_the_metadata_service() {
    for refused in [
        "127.0.0.1",
        "169.254.169.254",
        "0.0.0.0",
        "::1",
        "fe80::1",
        "::ffff:127.0.0.1",
        "64:ff9b::7f00:1",
        "64:ff9b::a9fe:a9fe",
        "224.0.0.1",
        "255.255.255.255",
    ] {
        let ip: IpAddr = refused.parse().unwrap();
        assert!(!allowed(ip), "{refused}");
    }
    // Registries inside the cluster are on private addresses.
    for kept in [
        "10.43.0.10",
        "192.168.1.5",
        "104.16.0.1",
        "2606:4700::1",
        "64:ff9b::a00:5",
        "64:ff9b::6810:1",
        // Not in the prefix, which is 96 bits long.
        "64:ff9b::1:a9fe:a9fe",
        "64:ff9c::a9fe:a9fe",
    ] {
        assert!(allowed(kept.parse().unwrap()), "{kept}");
    }
}

#[test]
fn an_extra_ca_must_be_a_pem_certificate_bundle() {
    let error = tls(Some(b"not a certificate")).unwrap_err();
    assert!(error.contains("not a PEM certificate bundle"), "{error}");
    assert!(tls(Some(b"")).is_err());
    assert!(tls(None).is_ok());
}

#[tokio::test]
async fn a_url_that_names_a_refused_address_is_not_sent() {
    let client = Https::new(public(), &tls(None).unwrap());
    let error = get(&client, "http://169.254.169.254/latest/meta-data/")
        .await
        .unwrap_err();
    assert_eq!(error, "Zeabur does not connect to 169.254.169.254");
}

#[tokio::test]
async fn a_pooled_connection_is_closed_once_the_idle_timeout_passes() {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut buffer = [0; 1024];
        let _request = socket.read(&mut buffer).await.unwrap();
        socket
            .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\nok")
            .await
            .unwrap();
        tokio::time::timeout(Duration::from_secs(5), socket.read(&mut buffer))
            .await
            .map(|read| read.unwrap())
    });
    let client = pooled(
        connector(Reach::Any, &tls(None).unwrap()),
        Duration::from_millis(100),
    );
    let request = Request::get(url).body(Full::<Bytes>::default()).unwrap();
    let response = client.request(request).await.unwrap();
    response.into_body().collect().await.unwrap();
    assert_eq!(server.await.unwrap(), Ok(0), "the server saw the close");
}

async fn exchange_over_tls(extra_ca: Option<&str>) -> Result<u16, String> {
    let address = zeabur_test_support::tls::serve().await;
    let client = Https::new(Reach::Any, &tls(extra_ca.map(str::as_bytes)).unwrap());
    let request = Request::get(format!("https://{address}/"))
        .body(Full::default())
        .unwrap();
    client
        .exchange(request, 1024)
        .await
        .map(|(status, _)| status)
}

#[tokio::test]
async fn a_certificate_is_trusted_only_under_the_trusted_ca_that_signed_it() {
    use zeabur_test_support::tls::{ca_a, ca_b};

    assert_eq!(exchange_over_tls(Some(ca_a())).await, Ok(200));
    assert!(exchange_over_tls(Some(ca_b())).await.is_err());
    assert!(exchange_over_tls(None).await.is_err());
}

/// The request lines a fake proxy saw, and the authority it was asked to tunnel to.
type Seen = Arc<Mutex<Vec<String>>>;

/// A proxy that answers `CONNECT` with `status`, and on 200 tunnels to `onward`.
async fn fake_proxy(status: u16, onward: Option<SocketAddr>) -> (SocketAddr, Seen) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let seen: Seen = Arc::default();
    let log = Arc::clone(&seen);
    tokio::spawn(async move {
        loop {
            let (mut client, _) = listener.accept().await.unwrap();
            let log = Arc::clone(&log);
            tokio::spawn(async move {
                let mut head = Vec::new();
                while !head.ends_with(b"\r\n\r\n") {
                    head.push(client.read_u8().await.unwrap());
                }
                log.lock().unwrap().push(String::from_utf8(head).unwrap());
                if status != 200 {
                    let line = format!("HTTP/1.1 {status} No\r\ncontent-length: 0\r\n\r\n");
                    client.write_all(line.as_bytes()).await.unwrap();
                    return;
                }
                client
                    .write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
                    .await
                    .unwrap();
                if let Some(onward) = onward {
                    let mut upstream = tokio::net::TcpStream::connect(onward).await.unwrap();
                    let _copied = tokio::io::copy_bidirectional(&mut client, &mut upstream).await;
                }
            });
        }
    });
    (address, seen)
}

fn through(proxy: SocketAddr, no_proxy: &str) -> Proxies {
    Proxies::all(&format!("http://{proxy}"), no_proxy)
}

fn resolving_to(ip: &'static str) -> Resolver {
    Arc::new(move |_host, port| {
        Box::pin(async move { Ok(vec![SocketAddr::new(ip.parse().unwrap(), port)]) })
    })
}

fn client(reach: Reach, proxies: Proxies, resolve: Resolver) -> Https {
    let connector = connector_with(reach, &tls(None).unwrap(), proxies).resolving(resolve);
    Https {
        client: pooled(connector, IDLE),
    }
}

async fn get(client: &Https, url: &str) -> Result<(u16, Vec<u8>), String> {
    let request = Request::get(url).body(Full::<Bytes>::default()).unwrap();
    client.exchange(request, 1024).await
}

#[tokio::test]
async fn an_https_destination_goes_through_the_proxy_to_its_checked_address() {
    let target = zeabur_test_support::tls::serve().await;
    let (proxy, seen) = fake_proxy(200, Some(target)).await;
    // registry.test resolves to a public-looking address the proxy never dials; the tunnel is
    // asked for that address, and the fake proxy forwards to the TLS server.
    let ca = zeabur_test_support::tls::ca_a();
    let tls = tls(Some(ca.as_bytes())).unwrap();
    let connector =
        connector_with(public(), &tls, through(proxy, "")).resolving(resolving_to("203.0.113.7"));
    let https = Https {
        client: pooled(connector, IDLE),
    };
    let (status, body) = get(&https, "https://registry.test/").await.unwrap();
    assert_eq!((status, body.as_slice()), (200, b"ok".as_slice()));
    let head = seen.lock().unwrap().remove(0);
    assert!(
        head.starts_with("CONNECT 203.0.113.7:443 HTTP/1.1"),
        "{head}"
    );
}

#[tokio::test]
async fn a_name_that_resolves_to_a_refused_address_is_not_tunnelled() {
    let (proxy, seen) = fake_proxy(200, None).await;
    let https = client(
        public(),
        through(proxy, ""),
        resolving_to("169.254.169.254"),
    );
    let error = get(&https, "http://registry.test/").await.unwrap_err();
    assert!(
        error.contains("does not connect to the addresses of registry.test"),
        "{error}"
    );
    assert!(seen.lock().unwrap().is_empty(), "the proxy was not asked");
}

#[tokio::test]
async fn no_proxy_and_local_addresses_are_reached_directly() {
    let (proxy, seen) = fake_proxy(200, None).await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buffer = [0; 1024];
            let _read = socket.read(&mut buffer).await.unwrap();
            socket
                .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\nok")
                .await
                .unwrap();
        }
    });
    let https = client(Reach::Any, through(proxy, ""), resolving_to("127.0.0.1"));
    let local = get(&https, &format!("http://{address}/")).await.unwrap();
    assert_eq!(local.0, 200);

    let excluded = client(
        Reach::Any,
        through(proxy, ".test"),
        resolving_to("127.0.0.1"),
    );
    let named = get(
        &excluded,
        &format!("http://registry.test:{}/", address.port()),
    )
    .await
    .unwrap();
    assert_eq!(named.0, 200);
    assert!(
        seen.lock().unwrap().is_empty(),
        "nothing went through the proxy"
    );
}

#[tokio::test]
async fn a_proxy_that_refuses_the_tunnel_fails_the_request() {
    let (proxy, _) = fake_proxy(403, None).await;
    let https = client(public(), through(proxy, ""), resolving_to("203.0.113.7"));
    let error = get(&https, "http://registry.test/").await.unwrap_err();
    assert!(error.contains("status 403"), "{error}");
}

#[tokio::test]
async fn proxy_credentials_are_sent_to_the_proxy_only() {
    let (proxy, seen) = fake_proxy(403, None).await;
    let proxies = Proxies::all(&format!("http://user:pass@{proxy}"), "");
    let https = client(public(), proxies, resolving_to("203.0.113.7"));
    let _refused = get(&https, "http://registry.test/").await;
    let head = seen.lock().unwrap().remove(0);
    assert!(
        head.contains("Proxy-Authorization: Basic dXNlcjpwYXNz"),
        "{head}"
    );
}

#[test]
fn local_destinations_are_never_proxied() {
    for local in [
        "localhost",
        "a.localhost",
        "127.0.0.1",
        "::1",
        "0.0.0.0",
        "169.254.1.1",
        "::ffff:127.0.0.1",
        "64:ff9b::7f00:1",
    ] {
        assert!(connect::is_local(local), "{local}");
    }
    for remote in [
        "registry.test",
        "10.43.0.10",
        "104.16.0.1",
        "64:ff9b::a00:5",
    ] {
        assert!(!connect::is_local(remote), "{remote}");
    }
}

#[test]
fn the_charts_bypass_list_keeps_cluster_destinations_direct() {
    let proxies = Proxies::all(
        "http://proxy.example.test:3128",
        "localhost,.svc,.cluster.local,10.42.0.0/16,10.43.0.0/16,.corp.example.test",
    );
    let connector = connector_with(public(), &tls(None).unwrap(), proxies);
    let routed = |url: &str| connector.route("", &url.parse().unwrap()).is_some();
    for direct in [
        "https://zot.zot.svc:5000/v2/",
        "https://api.kube.cluster.local/",
        "https://10.43.0.10:5000/v2/",
        "https://10.42.3.4/",
        "https://registry.corp.example.test/",
    ] {
        assert!(!routed(direct), "{direct}");
    }
    for proxied in [
        "https://ghcr.io/v2/",
        "https://api.github.com/",
        "https://203.0.113.7/",
    ] {
        assert!(routed(proxied), "{proxied}");
    }
}

#[tokio::test]
async fn forbidden_literal_targets_are_refused_before_the_proxy_is_asked() {
    let (proxy, seen) = fake_proxy(200, None).await;
    let https = client(public(), through(proxy, ""), resolving_to("203.0.113.7"));
    for url in [
        "https://169.254.169.254/latest/",
        "https://[::1]/",
        "https://[::ffff:169.254.169.254]/",
        "https://[64:ff9b::a9fe:a9fe]/",
        "https://[fe80::1]/",
    ] {
        let error = get(&https, url).await.unwrap_err();
        assert!(error.contains("does not connect to"), "{url}: {error}");
    }
    assert!(seen.lock().unwrap().is_empty(), "the proxy was not asked");
}

#[tokio::test]
async fn the_next_address_is_tried_when_the_first_one_does_not_connect() {
    let closed = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let closed_port = closed.local_addr().unwrap().port();
    drop(closed);
    let live = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let live_address = live.local_addr().unwrap();
    tokio::spawn(async move {
        let (mut socket, _) = live.accept().await.unwrap();
        let mut buffer = [0; 1024];
        let _read = socket.read(&mut buffer).await.unwrap();
        socket
            .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\nok")
            .await
            .unwrap();
    });
    let addresses = vec![
        SocketAddr::from(([127, 0, 0, 1], closed_port)),
        live_address,
    ];
    let resolve: Resolver = Arc::new(move |_host, _port| {
        let addresses = addresses.clone();
        Box::pin(async move { Ok(addresses) })
    });
    let https = client(Reach::Any, Proxies::none(), resolve);
    let (status, _) = get(&https, "http://registry.test/").await.unwrap();
    assert_eq!(status, 200);
}

#[tokio::test]
async fn the_next_checked_address_is_asked_of_the_proxy_when_the_first_is_refused() {
    let target = zeabur_test_support::tls::serve().await;
    let (proxy, seen) = fake_proxy_refusing_first(target).await;
    let tls = tls(Some(zeabur_test_support::tls::ca_a().as_bytes())).unwrap();
    let resolve: Resolver = Arc::new(|_host, port| {
        Box::pin(async move {
            Ok(vec![
                SocketAddr::new("203.0.113.7".parse().unwrap(), port),
                SocketAddr::new("203.0.113.8".parse().unwrap(), port),
            ])
        })
    });
    let connector = connector_with(public(), &tls, through(proxy, "")).resolving(resolve);
    let https = Https {
        client: pooled(connector, IDLE),
    };
    let (status, _) = get(&https, "https://registry.test/").await.unwrap();
    assert_eq!(status, 200);
    let heads = seen.lock().unwrap().clone();
    assert!(heads[0].starts_with("CONNECT 203.0.113.7:443"), "{heads:?}");
    assert!(heads[1].starts_with("CONNECT 203.0.113.8:443"), "{heads:?}");
}

/// A proxy that refuses the first `CONNECT` it gets and tunnels the rest to `onward`.
async fn fake_proxy_refusing_first(onward: SocketAddr) -> (SocketAddr, Seen) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let seen: Seen = Arc::default();
    let log = Arc::clone(&seen);
    tokio::spawn(async move {
        loop {
            let (mut client, _) = listener.accept().await.unwrap();
            let mut head = Vec::new();
            while !head.ends_with(b"\r\n\r\n") {
                head.push(client.read_u8().await.unwrap());
            }
            let first = {
                let mut log = log.lock().unwrap();
                log.push(String::from_utf8(head).unwrap());
                log.len() == 1
            };
            if first {
                client
                    .write_all(b"HTTP/1.1 502 Bad Gateway\r\ncontent-length: 0\r\n\r\n")
                    .await
                    .unwrap();
                continue;
            }
            client
                .write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
                .await
                .unwrap();
            tokio::spawn(async move {
                let mut upstream = tokio::net::TcpStream::connect(onward).await.unwrap();
                let _copied = tokio::io::copy_bidirectional(&mut client, &mut upstream).await;
            });
        }
    });
    (address, seen)
}

/// A TLS server whose `/file` answers `ok` and whose other paths redirect with `Location: <path
/// after /to>`, such as `/to/file` to `/file`.
async fn redirecting() -> SocketAddr {
    zeabur_test_support::tls::serve_answering(|target| match target.strip_prefix("/to") {
        Some(location) => {
            format!("HTTP/1.1 302 Found\r\nlocation: {location}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n")
        }
        None if target == "/file" => {
            "HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\nok".to_owned()
        }
        None => "HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
            .to_owned(),
    })
    .await
}

async fn download(url: &str) -> Result<Vec<u8>, String> {
    let tls = tls(Some(zeabur_test_support::tls::ca_a().as_bytes())).unwrap();
    Https::new(Reach::Any, &tls)
        .download(url, 1024, Duration::from_secs(5))
        .await
}

#[tokio::test]
async fn a_download_follows_redirects_to_https_urls() {
    let address = redirecting().await;
    assert_eq!(
        download(&format!("https://{address}/file")).await.unwrap(),
        b"ok"
    );
    assert_eq!(
        download(&format!("https://{address}/to/file"))
            .await
            .unwrap(),
        b"ok"
    );
    let absolute = format!("https://{address}/tohttps://{address}/file");
    assert_eq!(download(&absolute).await.unwrap(), b"ok");
    let host = format!("https://{address}/to//{address}/file");
    assert_eq!(download(&host).await.unwrap(), b"ok");
}

#[tokio::test]
async fn a_download_is_refused_off_https_or_after_too_many_redirects() {
    let address = redirecting().await;
    let plain = download(&format!("https://{address}/tohttp://{address}/file")).await;
    assert_eq!(
        plain.unwrap_err(),
        format!("http://{address}/file is not an HTTPS URL")
    );
    let relative = download(&format!("https://{address}/tofile")).await;
    assert!(relative.unwrap_err().contains("does not follow"));
    let missing = download(&format!("https://{address}/missing")).await;
    assert_eq!(
        missing.unwrap_err(),
        format!("https://{address}/missing answered 404")
    );
    let mut url = format!("https://{address}/file");
    for _ in 0..=REDIRECTS {
        url = format!(
            "https://{address}/to{}",
            url.trim_start_matches(&format!("https://{address}"))
        );
    }
    let endless = download(&url).await.unwrap_err();
    assert!(
        endless.ends_with(&format!("redirects more than {REDIRECTS} times")),
        "{endless}"
    );
}

/// A resolver whose names have these addresses; another name does not resolve.
fn names(known: &'static [(&'static str, &'static [&'static str])]) -> Resolver {
    Arc::new(move |host, port| {
        let found = known.iter().find(|(name, _)| *name == host);
        let answer = found.map_or_else(
            || Err(std::io::Error::other("no such name")),
            |(_, addresses)| {
                Ok(addresses
                    .iter()
                    .map(|ip| SocketAddr::new(ip.parse().unwrap(), port))
                    .collect())
            },
        );
        Box::pin(async move { answer })
    })
}

#[tokio::test]
async fn only_the_public_answer_of_an_undeclared_host_is_dialed() {
    let resolve = names(&[("store.test", &["10.0.0.5", "203.0.113.7", "fd00::5"])]);
    let targets = connector_with(public(), &tls(None).unwrap(), Proxies::none())
        .resolving(resolve)
        .targets("store.test", 9000)
        .await
        .unwrap();
    assert_eq!(targets, ["203.0.113.7:9000".parse::<SocketAddr>().unwrap()]);
}

/// The addresses the client that asks sites connects to for `host`, served on `served`.
async fn site_targets(host: &str, resolve: Resolver, served: &[&str]) -> Vec<String> {
    let served = served.iter().map(|&s| s.to_owned()).collect();
    connector_with(public(), &tls(None).unwrap(), Proxies::none())
        .resolving(resolve)
        .served_on(served)
        .targets(host, 443)
        .await
        .map_or_default(|found| found.iter().map(|a| a.ip().to_string()).collect())
}

const NOWHERE: [String; 0] = [];

const PRIVATE: [&str; 11] = [
    "10.0.0.5",
    "172.16.0.5",
    "192.168.1.5",
    "100.64.0.1",
    "100.127.255.254",
    "fd00::5",
    "fc00::5",
    "::ffff:10.0.0.5",
    "::ffff:100.64.0.1",
    "64:ff9b::a00:5",
    "64:ff9b::6440:1",
];

#[tokio::test]
async fn a_site_on_a_private_address_is_reached_only_where_it_is_served() {
    for address in PRIVATE {
        let found = || resolving_to(address);
        assert_eq!(
            site_targets("web.test", found(), &[]).await,
            NOWHERE,
            "{address}"
        );
        let elsewhere = ["10.0.0.6", "203.0.113.7", "fd00::6"];
        assert_eq!(
            site_targets("web.test", found(), &elsewhere).await,
            NOWHERE,
            "{address}"
        );
        assert_eq!(
            site_targets("web.test", found(), &[address]).await,
            [address]
        );
        // The URL can name the address itself.
        assert_eq!(site_targets(address, found(), &[]).await, NOWHERE);
        assert_eq!(site_targets(address, found(), &[address]).await, [address]);
    }
}

/// With DNS64 the site's name has the NAT64 form, and the status has the IPv4 address.
#[tokio::test]
async fn the_forms_of_an_ipv4_address_are_one_address_and_the_connection_keeps_its_own() {
    let forms = ["10.0.0.5", "::ffff:10.0.0.5", "64:ff9b::a00:5"];
    for address in forms {
        for served in forms {
            assert_eq!(
                site_targets("web.test", resolving_to(address), &[served]).await,
                [address],
                "{served}"
            );
        }
    }
}

#[tokio::test]
async fn a_public_address_is_reached_wherever_the_site_is_served() {
    for address in [
        "203.0.113.7",
        "100.63.255.255",
        "100.128.0.1",
        "172.32.0.1",
        "2606:4700::1",
        "64:ff9b::cb00:7107",
    ] {
        assert_eq!(
            site_targets("web.test", resolving_to(address), &[]).await,
            [address]
        );
    }
}

#[tokio::test]
async fn of_a_public_and_a_private_address_only_the_public_one_is_used() {
    let both = || names(&[("web.test", &["10.0.0.5", "203.0.113.7", "169.254.169.254"])]);
    assert_eq!(site_targets("web.test", both(), &[]).await, ["203.0.113.7"]);
    assert_eq!(
        site_targets("web.test", both(), &["10.0.0.5"]).await,
        ["10.0.0.5", "203.0.113.7"]
    );
}

#[tokio::test]
async fn a_name_a_site_is_served_on_counts_with_its_addresses() {
    let resolve = || {
        names(&[
            ("web.test", &["10.0.0.5"]),
            ("lb.test", &["10.0.0.4", "10.0.0.5"]),
            ("other.test", &["10.0.0.6"]),
        ])
    };
    assert_eq!(
        site_targets("web.test", resolve(), &["lb.test"]).await,
        ["10.0.0.5"]
    );
    for served in ["other.test", "gone.test"] {
        assert_eq!(
            site_targets("web.test", resolve(), &[served]).await,
            NOWHERE,
            "{served}"
        );
    }
}

#[tokio::test]
async fn an_address_the_server_never_reaches_is_refused_although_a_status_names_it() {
    for address in [
        "127.0.0.1",
        "169.254.169.254",
        "0.0.0.0",
        "::1",
        "fe80::1",
        "::ffff:127.0.0.1",
        "::ffff:169.254.169.254",
        "64:ff9b::7f00:1",
        "64:ff9b::a9fe:a9fe",
        "224.0.0.1",
        "255.255.255.255",
    ] {
        for served in [address, "web.test"] {
            assert_eq!(
                site_targets("web.test", resolving_to(address), &[served]).await,
                NOWHERE,
                "{address}"
            );
        }
    }
}

async fn ask(sites: &Sites, url: &str, served: &[&str]) -> Result<u16, Unanswered> {
    let served = served.iter().map(|&s| s.to_owned()).collect();
    sites
        .ask(url.parse().unwrap(), served)
        .await
        .map(|answered| answered.status)
}

#[tokio::test]
async fn behind_a_proxy_the_tunnel_is_asked_for_a_checked_address_only() {
    let target = zeabur_test_support::tls::serve().await;
    let (proxy, seen) = fake_proxy(200, Some(target)).await;
    let tls = tls(Some(zeabur_test_support::tls::ca_a().as_bytes())).unwrap();
    let sites = Sites::resolving(public(), &tls, through(proxy, ""), resolving_to("10.0.0.5"));
    let url = "https://registry.test/";
    assert_eq!(ask(&sites, url, &[]).await, Err(Unanswered::NotAllowed));
    assert!(seen.lock().unwrap().is_empty(), "the proxy was not asked");
    assert_eq!(ask(&sites, url, &["10.0.0.5"]).await, Ok(200));
    let head = seen.lock().unwrap().remove(0);
    assert!(head.starts_with("CONNECT 10.0.0.5:443 HTTP/1.1"), "{head}");
}

/// DNS rebinding: the name has a public address when it is checked and a private one after.
#[tokio::test]
async fn a_second_dns_answer_does_not_lead_to_a_private_address() {
    let target = zeabur_test_support::tls::serve().await;
    let (proxy, seen) = fake_proxy(200, Some(target)).await;
    let tls = tls(Some(zeabur_test_support::tls::ca_a().as_bytes())).unwrap();
    let asked = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let resolve: Resolver = Arc::new(move |_host, port| {
        let again = asked.swap(true, std::sync::atomic::Ordering::SeqCst);
        let ip: IpAddr = if again { "10.0.0.5" } else { "203.0.113.7" }
            .parse()
            .unwrap();
        Box::pin(async move { Ok(vec![SocketAddr::new(ip, port)]) })
    });
    let sites = Sites::resolving(public(), &tls, through(proxy, ""), resolve);
    let url = "https://registry.test/";
    assert_eq!(ask(&sites, url, &[]).await, Ok(200));
    // The name now has the private address only.
    assert_eq!(ask(&sites, url, &[]).await, Err(Unanswered::NotAllowed));
    let heads = seen.lock().unwrap().clone();
    assert!(
        heads.iter().all(|h| h.starts_with("CONNECT 203.0.113.7:")),
        "{heads:?}"
    );
}

#[tokio::test]
async fn on_a_persons_own_computer_a_site_is_reached_anywhere() {
    let target = zeabur_test_support::tls::serve().await;
    let tls = tls(Some(zeabur_test_support::tls::ca_a().as_bytes())).unwrap();
    let sites = Sites::resolving(Reach::Any, &tls, Proxies::none(), resolving_to("127.0.0.1"));
    let url = format!("https://registry.test:{}/", target.port());
    assert_eq!(ask(&sites, &url, &[]).await, Ok(200));
}

#[tokio::test]
async fn a_site_that_does_not_answer_has_a_reason() {
    let sites = |tls| Sites::resolving(Reach::Any, &tls, Proxies::none(), names(&[]));
    let target = zeabur_test_support::tls::serve().await;
    let untrusting = sites(tls(None).unwrap());
    assert_eq!(
        ask(&untrusting, &format!("https://{target}/"), &[]).await,
        Err(Unanswered::Certificate)
    );
    assert_eq!(
        ask(&untrusting, "https://gone.test/", &[]).await,
        Err(Unanswered::Unresolved)
    );
    let closed = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = closed.local_addr().unwrap();
    drop(closed);
    let url = format!("http://{address}/");
    assert_eq!(ask(&untrusting, &url, &[]).await, Err(Unanswered::Refused));
}

fn site_behind(proxy: SocketAddr) -> Sites {
    let address = resolving_to("203.0.113.7");
    Sites::resolving(public(), &tls(None).unwrap(), through(proxy, ""), address)
}

#[tokio::test]
async fn a_proxy_that_is_down_or_refuses_the_tunnel_is_not_the_site_failing() {
    let closed = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let down = closed.local_addr().unwrap();
    drop(closed);
    let (refusing, _) = fake_proxy(502, None).await;
    for proxy in [down, refusing] {
        assert_eq!(
            ask(&site_behind(proxy), "http://web.test/", &[]).await,
            Err(Unanswered::Proxy)
        );
    }
    // What comes through an open tunnel is of the site.
    let (open, _) = fake_proxy(200, None).await;
    assert_eq!(
        ask(&site_behind(open), "http://web.test/", &[]).await,
        Err(Unanswered::Other)
    );
}

#[tokio::test(start_paused = true)]
async fn a_proxy_that_does_not_open_the_tunnel_in_time_is_not_the_site_timing_out() {
    let silent = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let proxy = silent.local_addr().unwrap();
    assert_eq!(
        ask(&site_behind(proxy), "http://web.test/", &[]).await,
        Err(Unanswered::Proxy)
    );
}

#[tokio::test(start_paused = true)]
async fn a_site_that_takes_the_request_and_says_nothing_times_out() {
    let silent = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/", silent.local_addr().unwrap());
    let sites = Sites::resolving(Reach::Any, &tls(None).unwrap(), Proxies::none(), names(&[]));
    assert_eq!(ask(&sites, &url, &[]).await, Err(Unanswered::Timeout));
}

fn slow_dns(after: Duration) -> Resolver {
    Arc::new(move |_host, port| {
        Box::pin(async move {
            tokio::time::sleep(after).await;
            Ok(vec![SocketAddr::new("127.0.0.1".parse().unwrap(), port)])
        })
    })
}

#[tokio::test]
async fn the_time_of_an_answer_has_the_time_its_name_took_to_resolve() {
    let target = zeabur_test_support::tls::serve().await;
    let tls = tls(Some(zeabur_test_support::tls::ca_a().as_bytes())).unwrap();
    let lookup = Duration::from_millis(300);
    let sites = Sites::resolving(Reach::Any, &tls, Proxies::none(), slow_dns(lookup));
    let url = format!("https://registry.test:{}/", target.port());
    let answered = sites.ask(url.parse().unwrap(), Vec::new()).await.unwrap();
    assert!(answered.after >= lookup, "{:?}", answered.after);
}

#[tokio::test(start_paused = true)]
async fn a_name_that_does_not_resolve_in_time_is_not_the_site_timing_out() {
    let dns = slow_dns(Duration::from_mins(1));
    let sites = Sites::resolving(Reach::Any, &tls(None).unwrap(), Proxies::none(), dns);
    assert_eq!(
        ask(&sites, "http://web.test/", &[]).await,
        Err(Unanswered::Unresolved)
    );
}

#[tokio::test]
async fn a_redirect_of_a_site_is_its_answer() {
    let address = redirecting().await;
    let tls = tls(Some(zeabur_test_support::tls::ca_a().as_bytes())).unwrap();
    let sites = Sites::resolving(Reach::Any, &tls, Proxies::none(), names(&[]));
    let url = format!("https://{address}/to/file");
    assert_eq!(ask(&sites, &url, &[]).await, Ok(302));
}

async fn targets(
    host: &str,
    port: u16,
    resolve: Resolver,
    hosts: &[&str],
) -> std::io::Result<Vec<String>> {
    let hosts = hosts.iter().map(|h| h.parse().unwrap()).collect();
    connector_with(Reach::Public(hosts), &tls(None).unwrap(), Proxies::none())
        .resolving(resolve)
        .targets(host, port)
        .await
        .map(|found| found.iter().map(|a| a.ip().to_string()).collect())
}

#[tokio::test]
async fn an_undeclared_private_host_is_refused_by_number_and_by_name() {
    for address in PRIVATE {
        for host in [address, "registry.test"] {
            let found = targets(host, 443, resolving_to(address), &[]).await;
            assert!(
                matches!(Failed::from_error(&found.unwrap_err()), Failed::Private(_)),
                "{host} {address}"
            );
        }
    }
    let found = targets("registry.test", 443, resolving_to("203.0.113.7"), &[]).await;
    assert_eq!(found.unwrap(), ["203.0.113.7"]);
}

#[tokio::test]
async fn an_administrator_allows_one_host_and_port() {
    let asked = |host: &'static str, port| async move {
        let hosts = ["registry.internal:5000", "harbor.internal", "10.0.0.9:5000"];
        let resolve = resolving_to("10.0.0.5");
        targets(host, port, resolve, &hosts).await.is_ok()
    };
    for (host, port) in [
        ("registry.internal", 5000),
        ("Registry.Internal", 5000),
        ("harbor.internal", 443),
        ("10.0.0.9", 5000),
    ] {
        assert!(asked(host, port).await, "{host}:{port}");
    }
    for (host, port) in [
        ("registry.internal", 443),
        ("harbor.internal", 9200),
        // The same address under another name, or by number.
        ("other.internal", 5000),
        ("10.0.0.5", 5000),
    ] {
        assert!(!asked(host, port).await, "{host}:{port}");
    }
}

/// Link-local and loopback addresses stay refused for an allowed host.
#[tokio::test]
async fn an_allowed_host_never_leads_to_the_machine_itself() {
    for address in ["127.0.0.1", "169.254.169.254", "::1"] {
        let hosts = ["registry.internal"];
        let found = targets("registry.internal", 443, resolving_to(address), &hosts).await;
        assert!(found.is_err(), "{address}");
    }
}

/// The refusal comes before a connection.
#[tokio::test]
async fn a_refused_private_host_gives_one_answer_for_every_port() {
    let mut answers = Vec::new();
    for port in [443, 5000] {
        let client = client(public(), Proxies::none(), resolving_to("10.0.0.5"));
        let request = Request::get(format!("https://registry.test:{port}/v2/"))
            .body(Full::default())
            .unwrap();
        answers.push(client.request(request).await.unwrap_err());
    }
    assert!(
        answers
            .iter()
            .all(|answer| matches!(answer, Failed::Private(host) if host == "registry.test")),
        "{answers:?}"
    );
    assert_eq!(answers.first(), answers.last());
}

#[tokio::test]
async fn a_download_reports_the_undeclared_host() {
    let client = client(public(), Proxies::none(), resolving_to("10.0.0.5"));
    let error = client
        .download("https://mirror.test/manifest", 100, DEADLINE)
        .await
        .unwrap_err();
    assert!(
        error.contains("mirror.test") && error.contains("allowedPrivateHosts"),
        "{error}"
    );
}

#[test]
fn a_private_host_is_a_host_and_a_port() {
    let read = |text: &str| text.parse::<PrivateHost>();
    assert_eq!(read("Registry.Internal"), read("registry.internal:443"));
    assert_eq!(read("[fd00::5]"), read("[fd00::5]:443"));
    for bad in [
        "",
        "https://a.internal",
        "a.internal/team",
        "me@a.internal",
        "a:x",
        ":5000",
    ] {
        assert!(read(bad).is_err(), "{bad}");
    }
}
