//! `zeaburctl connect`: forwards a port on this computer to a database or a service of a
//! project. For a database it prints a connection URI on `127.0.0.1`, for a service the address.
//!
//! The database or service is read as in the web interface, with the API in this process
//! ([`InProcess`]). The forward goes through kube-apiserver with the kubeconfig's own rights
//! ([`forward`]). A database's password comes from its Secret when the kubeconfig may read it.

use std::process::ExitCode;

use zeabur_api::projects::databases::ProjectDatabases;
use zeabur_api::views::{ProjectDocument, RevealedSecret, UnreadableView};
use zeabur_core::problem::Problem;
use zeabur_kube::UserClient;
use zeabur_model::PortProtocol;
use zeabur_modules::databases::{Connection, Database, Engine};

use crate::forward::{self, ServiceAddress};
use crate::in_process::InProcess;
use crate::output;

/// Options of `zeaburctl connect`.
#[derive(Debug, clap::Args)]
pub(crate) struct ConnectArgs {
    /// The database or service: `<name>`, or `<project>/<name>`. Add `:<port>` to pick one of a
    /// service's ports.
    target: String,
    /// The project the database or service is in (default: the namespace of the kubeconfig
    /// context).
    #[arg(long)]
    project: Option<String>,
    /// The port to listen on, on 127.0.0.1. Default: a free port.
    #[arg(long, default_value_t = 0)]
    port: u16,
    /// The kubeconfig context to use (default: the current one).
    #[arg(long)]
    context: Option<String>,
}

/// The text value of `key`; `None` for a missing key or binary data.
fn text(secret: &RevealedSecret, key: &str) -> Option<String> {
    secret
        .values
        .get(key)
        .filter(|v| v.encoding == "utf-8")
        .map(|v| v.value.clone())
}

pub(crate) async fn run(args: &ConnectArgs) -> ExitCode {
    match connect(args).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            output::error(&message);
            ExitCode::FAILURE
        }
    }
}

async fn connect(args: &ConnectArgs) -> Result<(), String> {
    let given = args
        .project
        .clone()
        .or_else(|| zeabur_kube::kubeconfig_namespace(args.context.as_deref()));
    let Target {
        project,
        name,
        port,
    } = parse(&args.target, args.project.as_deref(), given)?;
    let (project, name) = (project.as_str(), name.as_str());
    let client = UserClient::from_kubeconfig(args.context.as_deref())
        .await
        .map_err(|e| e.to_string())?;
    let api = InProcess::with_client(client.clone(), zeabur_api::Settings::default());
    let (database, service) = target(&api, project, name, port).await?;
    let local = forward::start(client.kube().clone(), &service, args.port).await?;
    let Some(database) = database else {
        output::info(&format!(
            "Forwarding 127.0.0.1:{local} to {name}:{} in {project}. Press Ctrl-C to stop.",
            service.port
        ));
        output::report(&format!("127.0.0.1:{local}\n"));
        return wait().await;
    };
    let connection = &database.connection;
    let secret = &connection.secret;
    // A Dragonfly without `passwordFromSecret` names no Secret: it takes no password.
    let sign_in = if secret.is_empty() {
        SignIn::Open
    } else {
        let revealed: Option<RevealedSecret> = api
            .post(
                &format!("/api/v1/projects/{project}/secrets/{secret}/reveal"),
                &(),
            )
            .await
            .ok();
        let value = |key: &str| revealed.as_ref().and_then(|r| text(r, key));
        let password = value(&connection.password_key);
        if password.is_none() {
            output::info(&format!(
                "You cannot read the Secret {secret}, so the URI has PASSWORD in place of the password."
            ));
        }
        SignIn::Password {
            username: connection
                .username
                .clone()
                .or_else(|| connection.username_key.as_deref().and_then(value)),
            password,
        }
    };
    if let Some(note) = one_member_note(&database) {
        output::info(&note);
    }
    output::info(&format!(
        "Forwarding 127.0.0.1:{local} to {name} in {project}. Press Ctrl-C to stop."
    ));
    output::report(&format!(
        "{}\n",
        uri(database.engine, connection, &sign_in, local)
    ));
    wait().await
}

/// The database `name` of `project` and its Service port, or else the service `name` and the
/// port to forward to.
async fn target(
    api: &InProcess,
    project: &str,
    name: &str,
    port: Option<u16>,
) -> Result<(Option<Database>, ServiceAddress), String> {
    let databases: ProjectDatabases = api
        .get(&format!("/api/v1/projects/{project}/databases"))
        .await
        .map_err(said)?;
    let database = find(databases.items, project, name)?;
    let ports = if let Some(database) = &database {
        let connection = &database.connection;
        vec![
            ServiceAddress::parse(&format!("{}:{}", connection.host, connection.port)).ok_or_else(
                || {
                    format!(
                        "{name} has no Service in the cluster to forward to ({}).",
                        connection.host
                    )
                },
            )?,
        ]
    } else {
        let document: ProjectDocument = api
            .get(&format!("/api/v1/projects/{project}"))
            .await
            .map_err(said)?;
        service_ports(document, &databases.unreadable, project, name)?
    };
    Ok((database, pick(&ports, project, name, port)?))
}

async fn wait() -> Result<(), String> {
    tokio::signal::ctrl_c()
        .await
        .map_err(|e| format!("cannot wait for Ctrl-C: {e}"))
}

/// What to connect to.
#[derive(Debug, PartialEq, Eq)]
struct Target {
    project: String,
    name: String,
    port: Option<u16>,
}

/// `[<project>/]<name>[:<port>]`. Without `<project>/` the project is `default`: `--project`
/// (`flag`), else the kubeconfig context's namespace.
fn parse(target: &str, flag: Option<&str>, default: Option<String>) -> Result<Target, String> {
    let invalid = || format!("Name it as <name>, <project>/<name> or <name>:<port>, not {target}.");
    let (project, rest) = match target.split_once('/') {
        Some((project, rest)) => (Some(project), rest),
        None => (None, target),
    };
    let (name, port) = match rest.split_once(':') {
        Some((name, port)) => (name, Some(port.parse().ok().ok_or_else(invalid)?)),
        None => (rest, None),
    };
    if name.is_empty() || project == Some("") {
        return Err(invalid());
    }
    let project = match (project, flag) {
        (Some(named), Some(flag)) if named != flag => {
            return Err(format!(
                "{target} is in {named}, but --project is {flag}. Name the project once."
            ));
        }
        (Some(named), _) => named.to_owned(),
        (None, _) => default.ok_or_else(|| {
            "Name the project with --project or as <project>/<name>: the kubeconfig context sets no namespace.".to_owned()
        })?,
    };
    Ok(Target {
        project,
        name: name.to_owned(),
        port,
    })
}

/// What the API's problem says.
fn said(problem: Box<Problem>) -> String {
    problem.detail
}

/// The database `name` of the API's list of databases, if there is one.
fn find(databases: Vec<Database>, project: &str, name: &str) -> Result<Option<Database>, String> {
    let mut found = databases.into_iter().filter(|d| d.name == name);
    match (found.next(), found.next()) {
        (Some(_), Some(_)) => Err(format!(
            "Project {project} has more than one database named {name}. Connect to it from the cluster instead."
        )),
        (Some(database), None) if database.unreadable_as_a_whole().is_some() => Err(format!(
            "{name} does not read as its definition, so its address is unknown: {}",
            database
                .unreadable_as_a_whole()
                .map_or_default(ToString::to_string)
        )),
        (one, _) => Ok(one),
    }
}

/// The ports of the Kubernetes Services of the service `name`, each with the Service it is of.
fn service_ports(
    document: ProjectDocument,
    databases_unreadable: &[UnreadableView],
    project: &str,
    name: &str,
) -> Result<Vec<ServiceAddress>, String> {
    let ProjectDocument {
        project:
            zeabur_model::Project {
                services,
                endpoints,
                ..
            },
        unreadable,
        ..
    } = document;
    let services: Vec<_> = services
        .into_iter()
        .filter(|s| s.workload.name == name)
        .collect();
    if services.len() > 1 {
        return Err(format!(
            "Project {project} has more than one service named {name}. Connect to it from the cluster instead."
        ));
    }
    if services.is_empty() {
        let mut refused: Vec<&str> = databases_unreadable
            .iter()
            .chain(&unreadable)
            .map(|u| u.resource.as_str())
            .collect();
        refused.sort_unstable();
        refused.dedup();
        return Err(if refused.is_empty() {
            format!("Project {project} has no database or service named {name}.")
        } else {
            format!(
                "Project {project} has no database or service named {name} that you can read. You cannot list {} there.",
                refused.join(", ")
            )
        });
    }
    let mut ports: Vec<ServiceAddress> = endpoints
        .into_iter()
        .filter(|e| services.iter().any(|s| s.endpoint_names.contains(&e.name)))
        .flat_map(|e| {
            e.ports
                .into_iter()
                .filter(|p| p.protocol.protocol != PortProtocol::Udp)
                .filter_map(move |p| {
                    Some(ServiceAddress {
                        namespace: project.to_owned(),
                        name: e.name.clone(),
                        port: u16::try_from(p.port).ok()?,
                    })
                })
        })
        .collect();
    ports.sort_by(|a, b| (a.port, &a.name).cmp(&(b.port, &b.name)));
    Ok(ports)
}

/// The one destination of `ports` that `port` names, or the only one there is. A port number that
/// two Kubernetes Services offer may lead to different pod ports, so it is not picked for the
/// person.
fn pick(
    ports: &[ServiceAddress],
    project: &str,
    name: &str,
    port: Option<u16>,
) -> Result<ServiceAddress, String> {
    let mut numbers: Vec<String> = ports.iter().map(|p| p.port.to_string()).collect();
    numbers.dedup();
    let list = numbers.join(", ");
    let Some(first) = ports.first() else {
        return Err(format!(
            "{name} has no Kubernetes Service, so no port to forward to."
        ));
    };
    let wanted = match port {
        Some(port) => port,
        None if numbers.len() == 1 => first.port,
        None => {
            return Err(format!(
                "{name} has more than one port: {list}. Pick one with {project}/{name}:<port>."
            ));
        }
    };
    let mut found = ports.iter().filter(|p| p.port == wanted);
    match (found.next(), found.next()) {
        (Some(one), None) => Ok(one.clone()),
        (None, _) => Err(format!("{name} has no port {wanted}. Its ports: {list}.")),
        (Some(_), Some(_)) => {
            let services: Vec<&str> = ports
                .iter()
                .filter(|p| p.port == wanted)
                .map(|p| p.name.as_str())
                .collect();
            Err(format!(
                "Port {wanted} of {name} is offered by more than one Kubernetes Service ({}), which may lead to different ports of its pods. Connect to one of them from the cluster instead.",
                services.join(", ")
            ))
        }
    }
}

/// How the URI signs in.
#[derive(Debug)]
enum SignIn {
    /// The database takes no password.
    Open,
    /// A user and password; `None` where the Secret does not say.
    Password {
        username: Option<String>,
        password: Option<String>,
    },
}

/// The connection URI on `127.0.0.1:<port>`, with `USER` and `PASSWORD` for what is not known.
fn uri(engine: Engine, connection: &Connection, sign_in: &SignIn, port: u16) -> String {
    let userinfo = |with_user: bool| match sign_in {
        SignIn::Open => String::new(),
        SignIn::Password { username, password } => format!(
            "{}:{}@",
            match (with_user, username) {
                (false, _) => String::new(),
                (true, Some(username)) => encode(username),
                (true, None) => "USER".to_owned(),
            },
            encode(password.as_deref().unwrap_or("PASSWORD"))
        ),
    };
    let database = connection.database.as_deref().unwrap_or_default();
    match engine {
        Engine::Dragonfly => format!("redis://{}127.0.0.1:{port}", userinfo(false)),
        // The members' own addresses are not reachable through the forward, so the driver must
        // not look for the other members.
        Engine::Mongodb => format!(
            "mongodb://{}127.0.0.1:{port}/{database}?directConnection=true",
            userinfo(true)
        ),
        Engine::Mysql | Engine::Mariadb => {
            format!("mysql://{}127.0.0.1:{port}/{database}", userinfo(true))
        }
        Engine::Postgresql => {
            format!("postgresql://{}127.0.0.1:{port}/{database}", userinfo(true))
        }
    }
}

/// Says that a MongoDB replica set of more than one member is reached through one member, which
/// takes writes only while it is the primary. The forward cannot tell which member that is: the
/// operator marks no pod as the primary.
fn one_member_note(database: &Database) -> Option<String> {
    (database.engine == Engine::Mongodb && database.members > 1).then(|| {
        format!(
            "{} has {} instances and the URI reaches only one of them. If that instance is not the primary, the database refuses writes (NotWritablePrimary).",
            database.name, database.members
        )
    })
}

/// `text` with every byte other than the RFC 3986 unreserved characters percent-encoded.
fn encode(text: &str) -> String {
    text.bytes()
        .map(|byte| {
            if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
                char::from(byte).to_string()
            } else {
                let digit = |nibble: u8| {
                    char::from_digit(u32::from(nibble), 16)
                        .unwrap_or('0')
                        .to_ascii_uppercase()
                };
                format!("%{}{}", digit(byte >> 4), digit(byte & 0xF))
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use serde_json::json;
    use zeabur_api::access::SingleCluster;
    use zeabur_api::views::SecretValue;
    use zeabur_kube::k8s_openapi::api::apps::v1::Deployment;
    use zeabur_kube::k8s_openapi::api::core::v1::{Namespace, Service as KubeService};
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{Identity, NamespaceObjects};
    use zeabur_model::Origin;
    use zeabur_modules::databases::{Backups, State as DatabaseState};

    use super::*;

    /// A database as `getProjectDatabases` lists it.
    fn database(engine: Engine, name: &str, members: i64) -> Database {
        Database {
            origin: Origin::complete("postgresql.cnpg.io/v1", "Cluster", Some("shop"), name),
            engine,
            provider: "cloudnative-pg".to_owned(),
            api_version: "postgresql.cnpg.io/v1".to_owned(),
            api_group: "postgresql.cnpg.io".to_owned(),
            api_group_version: "v1".to_owned(),
            kind: "Cluster".to_owned(),
            resource: "clusters".to_owned(),
            name: name.to_owned(),
            state: DatabaseState::Ready,
            phase: None,
            message: None,
            members,
            ready: members,
            primary: None,
            version: None,
            image: None,
            storage: None,
            storage_class: None,
            claims: Vec::new(),
            resources: None,
            connection: connection(Some("app")),
            app: None,
            backups: Backups::default(),
            created_at: None,
            object: json!({}),
            pods: Vec::new(),
            restored: None,
            unmanaged: false,
            unread: Vec::new(),
        }
    }

    fn connection(database: Option<&str>) -> Connection {
        Connection {
            host: "orders-rw.shop.svc".to_owned(),
            port: 5432,
            database: database.map(str::to_owned),
            username: None,
            secret: "orders-app".to_owned(),
            username_key: None,
            password_key: "password".to_owned(),
            options: None,
        }
    }

    fn password(username: Option<&str>, password: Option<&str>) -> SignIn {
        SignIn::Password {
            username: username.map(str::to_owned),
            password: password.map(str::to_owned),
        }
    }

    #[test]
    fn the_uri_points_at_the_local_port_with_the_password_encoded() {
        let postgres = connection(Some("app"));
        assert_eq!(
            uri(
                Engine::Postgresql,
                &postgres,
                &password(Some("app"), Some("p@ss/w:rd")),
                5433
            ),
            "postgresql://app:p%40ss%2Fw%3Ard@127.0.0.1:5433/app"
        );
        assert_eq!(
            uri(Engine::Postgresql, &postgres, &password(None, None), 5433),
            "postgresql://USER:PASSWORD@127.0.0.1:5433/app"
        );
        assert_eq!(
            uri(
                Engine::Dragonfly,
                &connection(None),
                &password(None, Some("secret")),
                6380
            ),
            "redis://:secret@127.0.0.1:6380"
        );
        assert_eq!(
            uri(
                Engine::Mongodb,
                &connection(Some("admin")),
                &password(Some("root"), Some("pw")),
                27018
            ),
            "mongodb://root:pw@127.0.0.1:27018/admin?directConnection=true"
        );
    }

    #[test]
    fn a_database_without_a_password_gets_a_uri_without_one() {
        assert_eq!(
            uri(Engine::Dragonfly, &connection(None), &SignIn::Open, 6380),
            "redis://127.0.0.1:6380"
        );
    }

    #[test]
    fn a_mongodb_replica_set_of_several_members_says_writes_may_be_refused() {
        let mongo = |members| database(Engine::Mongodb, "orders", members);
        let note = one_member_note(&mongo(3)).unwrap();
        assert!(note.contains("primary"), "{note}");
        assert_eq!(one_member_note(&mongo(1)), None);
    }

    #[test]
    fn a_database_is_found_by_its_name_alone_once() {
        let listed = || {
            vec![
                database(Engine::Postgresql, "orders", 1),
                database(Engine::Postgresql, "shared", 1),
                database(Engine::Mysql, "shared", 1),
            ]
        };
        assert_eq!(
            find(listed(), "shop", "orders").unwrap().unwrap().engine,
            Engine::Postgresql
        );
        assert!(find(listed(), "shop", "web").unwrap().is_none());
        assert!(find(listed(), "shop", "shared").is_err());
    }

    /// The databases and the Secret read back as the server wrote them.
    #[test]
    fn the_servers_answers_read_back_unchanged() {
        let databases = ProjectDatabases {
            operators: Vec::new(),
            items: vec![database(Engine::Mongodb, "orders", 3)],
            unreadable: Vec::new(),
        };
        let body = serde_json::to_vec(&databases).unwrap();
        assert_eq!(
            crate::answer::read::<ProjectDatabases>(http::StatusCode::OK, &body, "test"),
            Ok(databases)
        );
        let revealed = RevealedSecret {
            origin: Origin::complete("v1", "Secret", Some("shop"), "orders-app"),
            values: [(
                "password".to_owned(),
                SecretValue {
                    value: "pw".to_owned(),
                    encoding: "utf-8".to_owned(),
                },
            )]
            .into(),
        };
        let body = serde_json::to_vec(&revealed).unwrap();
        assert_eq!(
            crate::answer::read::<RevealedSecret>(http::StatusCode::OK, &body, "test"),
            Ok(revealed)
        );
    }

    /// Project `shop` with the Deployment `web`, reached through the Services `web` (80, 9090)
    /// and `web-admin` (8081, 80), and the Deployment `worker` with no Service.
    fn shop() -> MemoryCluster {
        let deployment = |name: &str| -> Deployment {
            serde_json::from_value(json!({
                "metadata": {"name": name, "namespace": "shop"},
                "spec": {"selector": {"matchLabels": {"app": name}},
                         "template": {"metadata": {"labels": {"app": name}},
                                      "spec": {"containers": [{"name": name, "image": "nginx"}]}}},
            }))
            .unwrap()
        };
        let service = |name: &str, ports: &[u16]| -> KubeService {
            serde_json::from_value(json!({
                "metadata": {"name": name, "namespace": "shop"},
                "spec": {"selector": {"app": "web"},
                         "ports": ports.iter().map(|p| json!({"name": format!("p{p}"), "port": p}))
                             .collect::<Vec<_>>()},
            }))
            .unwrap()
        };
        let namespace: Namespace = serde_json::from_value(
            json!({"metadata": {"name": "shop", "labels": {"zeabur.com/project": "true"}}}),
        )
        .unwrap();
        MemoryCluster::new(State {
            identity: Identity {
                username: "alice".to_owned(),
                groups: Vec::new(),
            },
            namespaces: vec![namespace],
            objects: [(
                "shop".to_owned(),
                NamespaceObjects {
                    namespace: "shop".to_owned(),
                    deployments: vec![deployment("web"), deployment("worker")],
                    services: vec![
                        service("web", &[80, 9090]),
                        service("web-admin", &[8081, 80]),
                    ],
                    ..NamespaceObjects::default()
                },
            )]
            .into(),
            ..State::default()
        })
    }

    fn api(cluster: &MemoryCluster) -> InProcess {
        InProcess::new(zeabur_api::router_with(
            Arc::new(SingleCluster(Arc::new(cluster.clone()))),
            zeabur_api::Options::default(),
        ))
    }

    #[tokio::test]
    async fn a_name_that_is_no_database_is_a_service_reached_through_its_ports() {
        let shop = api(&shop());
        let to = |port| target(&shop, "shop", "web", port);
        assert_eq!(
            to(None).await.unwrap_err(),
            "web has more than one port: 80, 8081, 9090. Pick one with shop/web:<port>."
        );
        let (database, admin) = to(Some(8081)).await.unwrap();
        assert!(database.is_none());
        assert_eq!(admin, address("web-admin", 8081));
        assert_eq!(
            to(Some(80)).await.unwrap_err(),
            "Port 80 of web is offered by more than one Kubernetes Service (web, web-admin), which may lead to different ports of its pods. Connect to one of them from the cluster instead."
        );
        assert_eq!(to(Some(9090)).await.unwrap().1, address("web", 9090));
        assert!(
            target(&shop, "shop", "worker", None)
                .await
                .unwrap_err()
                .contains("no Kubernetes Service")
        );
    }

    #[tokio::test]
    async fn a_name_that_is_neither_a_database_nor_a_service_is_refused() {
        let cluster = shop();
        assert_eq!(
            target(&api(&cluster), "shop", "missing", None)
                .await
                .unwrap_err(),
            "Project shop has no database or service named missing."
        );
        cluster.update(|s| {
            s.forbidden_in_namespaces
                .insert("deployments.apps".to_owned());
        });
        let refused = target(&api(&cluster), "shop", "web", None)
            .await
            .unwrap_err();
        assert!(
            refused.starts_with("Project shop has no database or service named web that you can read. You cannot list ")
                && refused.contains("deployments.apps"),
            "{refused}"
        );
    }

    #[tokio::test]
    async fn a_name_two_workloads_share_is_refused() {
        let cluster = shop();
        cluster.update(|s| {
            let set = serde_json::from_value(json!({
                "metadata": {"name": "web", "namespace": "shop"},
                "spec": {"serviceName": "web", "selector": {"matchLabels": {"app": "web"}},
                         "template": {"metadata": {"labels": {"app": "web"}},
                                      "spec": {"containers": [{"name": "web", "image": "nginx"}]}}},
            }))
            .unwrap();
            if let Some(objects) = s.objects.get_mut("shop") {
                objects.stateful_sets.push(set);
            }
        });
        assert_eq!(
            target(&api(&cluster), "shop", "web", Some(9090))
                .await
                .unwrap_err(),
            "Project shop has more than one service named web. Connect to it from the cluster instead."
        );
    }

    #[tokio::test]
    async fn a_udp_port_is_not_offered() {
        let cluster = shop();
        cluster.update(|s| {
            let dns = serde_json::from_value(json!({
                "metadata": {"name": "web-dns", "namespace": "shop"},
                "spec": {"selector": {"app": "web"},
                         "ports": [{"name": "dns", "port": 53, "protocol": "UDP"}]},
            }))
            .unwrap();
            if let Some(objects) = s.objects.get_mut("shop") {
                objects.services.push(dns);
            }
        });
        assert_eq!(
            target(&api(&cluster), "shop", "web", Some(53))
                .await
                .unwrap_err(),
            "web has no port 53. Its ports: 80, 8081, 9090."
        );
    }

    fn address(name: &str, port: u16) -> ServiceAddress {
        ServiceAddress {
            namespace: "shop".to_owned(),
            name: name.to_owned(),
            port,
        }
    }

    #[test]
    fn one_port_is_taken_and_several_need_one_named() {
        let both = || vec![address("web", 80), address("web", 9090)];
        assert_eq!(
            pick(&[address("web", 80)], "shop", "web", None).unwrap(),
            address("web", 80)
        );
        assert_eq!(
            pick(&both(), "shop", "web", None).unwrap_err(),
            "web has more than one port: 80, 9090. Pick one with shop/web:<port>."
        );
        assert_eq!(
            pick(&both(), "shop", "web", Some(9090)).unwrap(),
            address("web", 9090)
        );
        assert_eq!(
            pick(&both(), "shop", "web", Some(443)).unwrap_err(),
            "web has no port 443. Its ports: 80, 9090."
        );
        assert!(pick(&[], "shop", "cron", None).is_err());
    }

    #[test]
    fn a_port_number_two_kubernetes_services_offer_is_not_picked_for_the_person() {
        let twice = [address("web", 80), address("web-admin", 80)];
        for port in [None, Some(80)] {
            let refused = pick(&twice, "shop", "web", port).unwrap_err();
            assert!(refused.contains("(web, web-admin)"), "{refused}");
        }
    }

    fn wanted(project: &str, name: &str, port: Option<u16>) -> Target {
        Target {
            project: project.to_owned(),
            name: name.to_owned(),
            port,
        }
    }

    #[test]
    fn the_target_is_a_name_and_maybe_a_project_and_a_port() {
        let context = || Some("context".to_owned());
        assert_eq!(
            parse("shop/web", None, context()).unwrap(),
            wanted("shop", "web", None)
        );
        assert_eq!(
            parse("shop/web:8080", None, None).unwrap(),
            wanted("shop", "web", Some(8080))
        );
        assert_eq!(
            parse("web:8080", None, context()).unwrap(),
            wanted("context", "web", Some(8080))
        );
        for wrong in ["shop/", "/web", "shop/web:http", "web:", ""] {
            assert!(parse(wrong, None, context()).is_err(), "{wrong}");
        }
    }

    #[test]
    fn without_a_project_in_the_target_it_is_the_flag_then_the_contexts_namespace() {
        // The caller passes the flag as the default when there is one.
        assert_eq!(
            parse("web", Some("shop"), Some("shop".to_owned())).unwrap(),
            wanted("shop", "web", None)
        );
        assert_eq!(
            parse("web", None, Some("context".to_owned())).unwrap(),
            wanted("context", "web", None)
        );
        let refused = parse("web", None, None).unwrap_err();
        assert!(refused.contains("--project"), "{refused}");
    }

    #[test]
    fn a_project_in_the_target_that_differs_from_the_flag_is_refused() {
        assert_eq!(
            parse("shop/web", Some("shop"), Some("shop".to_owned())).unwrap(),
            wanted("shop", "web", None)
        );
        let refused = parse("shop/web", Some("blog"), Some("blog".to_owned())).unwrap_err();
        assert!(refused.contains("--project"), "{refused}");
    }

    #[test]
    fn only_text_values_of_the_secret_go_into_the_uri() {
        let value = |value: &str, encoding: &str| SecretValue {
            value: value.to_owned(),
            encoding: encoding.to_owned(),
        };
        let revealed = RevealedSecret {
            origin: Origin::complete("v1", "Secret", Some("shop"), "orders-app"),
            values: [
                ("username".to_owned(), value("app", "utf-8")),
                ("password".to_owned(), value("AAEC", "base64")),
            ]
            .into(),
        };
        assert_eq!(text(&revealed, "username").as_deref(), Some("app"));
        assert_eq!(text(&revealed, "password"), None);
        assert_eq!(text(&revealed, "missing"), None);
    }
}
