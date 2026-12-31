//! The services that use a database or an object store, and the variables they use it with.
//!
//! A service uses it when a container reads one of its Secrets (a variable, `envFrom` or a volume),
//! or when a variable's value holds its address. A value in a Secret or ConfigMap that holds the
//! address is not found.

use std::collections::BTreeSet;

use zeabur_model::{Container, EnvVar, Mount, Reader, ReaderPart, Service, SourceKind};

use crate::connections::{names_host, reference};

/// Where a database or an object store answers.
#[derive(Debug, Clone, Copy)]
pub struct Address<'a> {
    /// The project of its Kubernetes Service.
    pub namespace: &'a str,
    /// The Kubernetes Service's name.
    pub host: &'a str,
    /// The port.
    pub port: u16,
}

impl<'a> Address<'a> {
    /// The address of the host `<service>.<namespace>.svc`.
    #[must_use]
    pub fn of(host: &'a str, port: u16) -> Option<Self> {
        let mut labels = host.split('.');
        Some(Self {
            host: labels.next()?,
            namespace: labels.next()?,
            port,
        })
    }

    /// Whether the value of a variable holds the address: the Service with its port, after `//` or
    /// `@`, or by a name with its namespace. A name alone can be any word, so it counts only as the
    /// whole value of a variable called `*HOST*`.
    fn is_in(self, variable: &EnvVar) -> bool {
        let value = match (&variable.source.kind, &variable.value) {
            (SourceKind::Secret, _) | (_, None) => return false,
            (_, Some(value)) => value.as_str(),
        };
        value.match_indices(self.host).any(|(at, _)| {
            let (before, rest) = value.split_at(at);
            let of_name = |c: char| c.is_ascii_alphanumeric() || c == '.' || c == '-';
            let end = rest.find(|c| !of_name(c)).unwrap_or(rest.len());
            let (name, after) = rest.split_at(end);
            if before.ends_with(of_name) || !names_host(name, self.namespace, self.host) {
                return false;
            }
            let port: Option<String> = after
                .strip_prefix(':')
                .map(|port| port.chars().take_while(char::is_ascii_digit).collect());
            port.filter(|port| !port.is_empty()).map_or_else(
                || {
                    name.contains('.')
                        || before.ends_with("//")
                        || before.ends_with('@')
                        || (name == value && variable.name.contains("HOST"))
                },
                |port| port == self.port.to_string(),
            )
        })
    }
}

/// What a service needs to use a database or an object store.
#[derive(Debug, Clone, Default)]
pub struct Source<'a> {
    /// The Secrets that hold its passwords or keys.
    pub secrets: Vec<&'a str>,
    /// Where it answers; none when only the Secrets matter.
    pub address: Option<Address<'a>>,
}

/// The services of `services` that use `source`, in their order.
///
/// A database restored from another shares its Secret with it. A password that a value with one of
/// the addresses `others` needs belongs to that one.
#[must_use]
pub fn readers(services: &[Service], source: &Source<'_>, others: &[Address<'_>]) -> Vec<Reader> {
    services
        .iter()
        .filter_map(|service| {
            let parts: Vec<ReaderPart> = service
                .containers
                .iter()
                .map(|container| ReaderPart {
                    container: container.name.clone(),
                    variables: variables(&container.env, source, others),
                })
                .filter(|part| !part.variables.is_empty())
                .collect();
            let loads = service.containers.iter().any(|c| loads(c, source));
            (loads || !parts.is_empty()).then(|| Reader {
                workload: reference(service),
                parts,
            })
        })
        .collect()
}

/// Whether the container loads a whole Secret of `source`.
fn loads(container: &Container, source: &Source<'_>) -> bool {
    let imported = container
        .imported_env
        .iter()
        .filter(|i| i.source.kind == SourceKind::Secret)
        .filter_map(|i| i.source.name.as_deref());
    let mounted = container
        .mounts
        .iter()
        .flat_map(Mount::reads)
        .filter(|object| object.kind == "Secret")
        .map(|object| object.name.as_str());
    imported
        .chain(mounted)
        .any(|secret| source.secrets.contains(&secret))
}

/// The variables of `env` that belong to the connection to `source`: those that read its Secrets or
/// hold its address, those whose values read them, and the region and bucket beside an S3 key.
fn variables(env: &[EnvVar], source: &Source<'_>, others: &[Address<'_>]) -> Vec<String> {
    let here = |e: &EnvVar| source.address.is_some_and(|address| address.is_in(e));
    let theirs: BTreeSet<&str> = env
        .iter()
        .filter(|e| !here(e) && others.iter().any(|other| other.is_in(e)))
        .flat_map(|e| references(e).into_iter().chain([e.name.as_str()]))
        .collect();
    let secret = |e: &EnvVar| {
        let name = e.source.name.as_deref();
        e.source.kind == SourceKind::Secret
            && name.is_some_and(|name| source.secrets.contains(&name))
            && !theirs.contains(e.name.as_str())
    };
    let direct: BTreeSet<&str> = env
        .iter()
        .filter(|e| secret(e) || here(e))
        .map(|e| e.name.as_str())
        .collect();
    let beside: BTreeSet<String> = direct
        .iter()
        .filter_map(|name| {
            ["S3_ENDPOINT", "S3_ACCESS_KEY_ID", "S3_SECRET_ACCESS_KEY"]
                .iter()
                .find_map(|end| name.strip_suffix(end))
        })
        .flat_map(|stem| [format!("{stem}S3_REGION"), format!("{stem}S3_BUCKET")])
        .collect();
    env.iter()
        .filter(|e| {
            direct.contains(e.name.as_str())
                || beside.contains(&e.name)
                || references(e).iter().any(|name| direct.contains(name))
        })
        .map(|e| e.name.clone())
        .collect()
}

/// The variables that a plain value reads as `$(NAME)`. `$$` is a `$` as text [k8s-env].
///
/// [k8s-env]: https://kubernetes.io/docs/tasks/inject-data-application/define-interdependent-environment-variables/
fn references(variable: &EnvVar) -> Vec<&str> {
    let mut out = Vec::new();
    if variable.source.kind != SourceKind::Literal {
        return out;
    }
    let mut rest = variable.value.as_deref().unwrap_or_default();
    while let Some((_, after)) = rest.split_once('$') {
        rest = after;
        if let Some(text) = after.strip_prefix('$') {
            rest = text;
        } else if let Some((name, after)) = after
            .strip_prefix('(')
            .and_then(|name| name.split_once(')'))
        {
            out.push(name);
            rest = after;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    const DATABASE: Address<'_> = Address {
        namespace: "shop",
        host: "pg-rw",
        port: 5432,
    };

    fn literal(name: &str, value: &str) -> Value {
        json!({"name": name, "value": value, "source": {"kind": "Literal"}})
    }

    fn secret(name: &str, of: &str) -> Value {
        json!({"name": name, "masked": true, "source": {"kind": "Secret", "name": of, "key": "k"}})
    }

    fn env(variables: Vec<Value>) -> Vec<EnvVar> {
        variables
            .into_iter()
            .map(|mut v| {
                v["origin"] = json!({"apiVersion": "apps/v1", "kind": "Deployment", "name": "web"});
                serde_json::from_value(v).unwrap()
            })
            .collect()
    }

    fn postgresql() -> Source<'static> {
        Source {
            secrets: vec!["pg-app"],
            address: Some(DATABASE),
        }
    }

    #[test]
    fn a_connection_is_every_variable_with_its_secret_or_address_and_no_other() {
        let env = env(vec![
            secret("DATABASE_URL", "pg-app"),
            literal("PGHOST_PORT", "pg-rw.shop.svc:5432"),
            literal(
                "JDBC",
                "jdbc:postgresql://pg-rw.shop.svc.cluster.local:5432/app",
            ),
            literal("SHORT", "postgres://app@pg-rw:5432/app"),
            literal("NO_PORT", "postgres://app@pg-rw/app"),
            literal("PGHOST", "pg-rw"),
            literal("COPY", "$(DATABASE_URL)?sslmode=disable"),
            literal("TEXT", "$$(DATABASE_URL)"),
            literal("WORD", "pg-rw"),
            literal("OTHER_PORT", "pg-rw.shop.svc:54321"),
            literal("OTHER_PROJECT", "pg-rw.lab.svc:5432"),
            literal("OTHER_NAME", "old-pg-rw.shop.svc:5432"),
            secret("TOKEN", "github"),
        ]);
        assert_eq!(
            variables(&env, &postgresql(), &[]),
            [
                "DATABASE_URL",
                "PGHOST_PORT",
                "JDBC",
                "SHORT",
                "NO_PORT",
                "PGHOST",
                "COPY"
            ]
        );
    }

    #[test]
    fn the_region_and_bucket_beside_an_s3_key_go_with_it() {
        let env = env(vec![
            literal("S3_ENDPOINT", "http://files-s3.shop.svc:8333"),
            secret("S3_ACCESS_KEY_ID", "files-app"),
            literal("S3_REGION", "us-east-1"),
            literal("S3_BUCKET", "uploads"),
            literal("BACKUP_S3_BUCKET", "elsewhere"),
        ]);
        let store = Source {
            secrets: vec!["files-app"],
            address: Address::of("files-s3.shop.svc", 8333),
        };
        assert_eq!(
            variables(&env, &store, &[]),
            ["S3_ENDPOINT", "S3_ACCESS_KEY_ID", "S3_REGION", "S3_BUCKET"]
        );
    }

    #[test]
    fn a_shared_password_belongs_to_the_database_whose_address_needs_it() {
        let copy = Address {
            host: "copy-rw",
            ..DATABASE
        };
        let env = env(vec![
            secret("PGPASSWORD", "pg-app"),
            literal(
                "DATABASE_URL",
                "postgresql://app:$(PGPASSWORD)@copy-rw.shop.svc:5432/app",
            ),
        ]);
        let of_original = variables(&env, &postgresql(), &[copy]);
        assert_eq!(of_original, Vec::<String>::new());
        let restored = Source {
            address: Some(copy),
            ..postgresql()
        };
        assert_eq!(
            variables(&env, &restored, &[DATABASE]),
            ["PGPASSWORD", "DATABASE_URL"]
        );
    }
}
