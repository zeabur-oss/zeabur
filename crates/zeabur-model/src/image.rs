//! An image reference as Docker and containerd read it [distribution-reference]. Every part of
//! Zeabur OSS that needs a part of an image name reads it here.
//!
//! The first segment is the registry when it has a dot, a port or an upper-case letter, or is
//! `localhost`, else the image is on Docker Hub, where a name of one segment is under `library/`.
//! `fixtures/image-names.json` has the cases, the same as in Zeabur Catalog.
//!
//! [distribution-reference]: https://github.com/distribution/reference/blob/v0.6.0/normalize.go

/// Docker Hub, as credentials name it.
pub const DOCKER_HUB: &str = "docker.io";
/// Where Docker Hub's registry API answers.
const DOCKER_HUB_API: &str = "registry-1.docker.io";
/// The longest repository a reference takes.
const REPOSITORY_MAX: usize = 255;

/// The name, tag and digest of `image` as it is written, checked or not.
#[must_use]
pub fn split(image: &str) -> (&str, Option<&str>, Option<&str>) {
    let (rest, digest) = match image.split_once('@') {
        Some((rest, digest)) => (rest, Some(digest)),
        None => (image, None),
    };
    // A colon with a `/` after it is a registry's port.
    match rest.rsplit_once(':') {
        Some((name, tag)) if !tag.contains('/') => (name, Some(tag), digest),
        _ => (rest, None, digest),
    }
}

/// The registry and repository that `name`, without tag or digest, stands for.
#[must_use]
pub fn split_domain(name: &str) -> (&str, String) {
    let (domain, path) = match name.split_once('/') {
        Some(("index.docker.io", path)) => (DOCKER_HUB, path),
        Some((first, path))
            if first == "localhost"
                || first.contains(['.', ':'])
                || first.bytes().any(|b| b.is_ascii_uppercase()) =>
        {
            (first, path)
        }
        _ => (DOCKER_HUB, name),
    };
    let repository = if domain == DOCKER_HUB && !path.contains('/') {
        format!("library/{path}")
    } else {
        path.to_owned()
    };
    (domain, repository)
}

/// A parsed image reference.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reference {
    /// The registry as the reference names it: `docker.io`, `ghcr.io`, `registry.local:5000`.
    pub registry: String,
    /// The repository: `library/nginx`.
    pub repository: String,
    /// The tag; `latest` when the reference has neither tag nor digest.
    pub tag: Option<String>,
    /// The digest, such as `sha256:…`.
    pub digest: Option<String>,
}

impl Reference {
    /// `image`, or `None` when a container runtime would not accept it.
    #[must_use]
    pub fn parse(image: &str) -> Option<Self> {
        let image = image.trim();
        // A bare image ID names no repository.
        if image.len() == 64 && is_lower_hex(image) {
            return None;
        }
        let (name, tag, digest) = split(image);
        let (registry, repository) = split_domain(name);
        if !valid_host(registry)
            || !valid_repository(&repository)
            || tag.is_some_and(|t| !valid_tag(t))
            || digest.is_some_and(|d| !valid_digest(d))
        {
            return None;
        }
        Some(Self {
            registry: registry.to_owned(),
            repository,
            tag: tag
                .or_else(|| digest.is_none().then_some("latest"))
                .map(str::to_owned),
            digest: digest.map(str::to_owned),
        })
    }

    /// What a pull asks the registry for: the digest, else the tag.
    #[must_use]
    pub fn manifest(&self) -> &str {
        self.digest
            .as_deref()
            .or(self.tag.as_deref())
            .unwrap_or("latest")
    }

    /// The length of the matching credential path, zero for the whole registry.
    #[must_use]
    pub fn credential_scope(&self, server: &str) -> Option<usize> {
        let (host, path) = server_parts(server);
        if host != registry_name(&self.registry) {
            return None;
        }
        if path.is_empty() {
            return Some(0);
        }
        let path = path.strip_suffix('/').unwrap_or(path);
        let rest = self.repository.strip_prefix(path)?;
        (rest.is_empty() || rest.starts_with('/')).then_some(path.len())
    }

    /// The host the registry API answers on.
    #[must_use]
    pub fn api_host(&self) -> &str {
        if registry_name(&self.registry) == DOCKER_HUB {
            DOCKER_HUB_API
        } else {
            &self.registry
        }
    }
}

fn server_parts(server: &str) -> (String, &str) {
    let server = server.trim();
    let server = match server.split_once("://") {
        Some((scheme, rest))
            if scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http") =>
        {
            rest
        }
        Some(_) | None => server,
    };
    let (host, path) = server.split_once('/').unwrap_or((server, ""));
    let host = host.to_ascii_lowercase();
    match host.as_str() {
        "index.docker.io" if path == "v1/" => (DOCKER_HUB.to_owned(), ""),
        "index.docker.io" | "registry-1.docker.io" | "registry.hub.docker.com" => {
            (DOCKER_HUB.to_owned(), path)
        }
        _ => (host, path),
    }
}

/// A registry named in a reference or a credential (`https://index.docker.io/v1/`,
/// `ghcr.io/acme`), as [`Reference::registry`] names it.
#[must_use]
pub fn registry_name(server: &str) -> String {
    server_parts(server).0
}

/// A host name, an IPv4 address or a bracketed IPv6 address, with an optional port.
fn valid_host(host: &str) -> bool {
    let (address, port) = match host.strip_prefix('[') {
        Some(rest) => {
            let Some((address, after)) = rest.split_once(']') else {
                return false;
            };
            if address.is_empty() || !address.bytes().all(|b| b.is_ascii_hexdigit() || b == b':') {
                return false;
            }
            match after.strip_prefix(':') {
                Some(port) => (None, Some(port)),
                None if after.is_empty() => (None, None),
                None => return false,
            }
        }
        None => match host.split_once(':') {
            Some((address, port)) => (Some(address), Some(port)),
            None => (Some(host), None),
        },
    };
    address.is_none_or(|address| {
        address.split('.').all(|label| {
            !label.is_empty()
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
    }) && port.is_none_or(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
}

fn valid_repository(repository: &str) -> bool {
    repository.len() <= REPOSITORY_MAX
        && repository.split('/').all(|mut part| {
            loop {
                let rest =
                    part.trim_start_matches(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit());
                if rest == part {
                    return false;
                }
                if rest.is_empty() {
                    return true;
                }
                part = match rest.as_bytes() {
                    [b'-', ..] => rest.trim_start_matches('-'),
                    [b'_', b'_', ..] => rest.get(2..).unwrap_or_default(),
                    [b'.' | b'_', ..] => rest.get(1..).unwrap_or_default(),
                    _ => return false,
                };
            }
        })
}

fn valid_tag(tag: &str) -> bool {
    (1..=128).contains(&tag.len())
        && tag
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_')
        && tag
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// The algorithms that `go-digest` registers [go-digest].
///
/// [go-digest]: https://github.com/opencontainers/go-digest/blob/v1.0.0/algorithm.go
fn valid_digest(digest: &str) -> bool {
    digest.split_once(':').is_some_and(|(algorithm, hex)| {
        let length = match algorithm {
            "sha256" => 64,
            "sha384" => 96,
            "sha512" => 128,
            _ => return false,
        };
        hex.len() == length && is_lower_hex(hex)
    })
}

fn is_lower_hex(text: &str) -> bool {
    text.bytes()
        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(serde::Deserialize)]
    struct Table {
        cases: Vec<Case>,
    }

    #[derive(serde::Deserialize)]
    struct Case {
        image: String,
        reads: Option<Reads>,
    }

    #[derive(Debug, PartialEq, Eq, serde::Deserialize)]
    struct Reads {
        registry: String,
        repository: String,
        tag: Option<String>,
        digest: Option<String>,
    }

    #[test]
    fn names_are_read_as_the_table_says() {
        let table: Table =
            serde_json::from_str(include_str!("../../../fixtures/image-names.json")).unwrap();
        for case in table.cases {
            let read = Reference::parse(&case.image).map(|r| Reads {
                registry: r.registry,
                repository: r.repository,
                tag: r.tag,
                digest: r.digest,
            });
            assert_eq!(read, case.reads, "{:?}", case.image);
        }
    }

    #[test]
    fn hub_credentials_distinguish_the_index_url_from_a_repository_path() {
        let image = Reference::parse("nginx").unwrap();
        assert_eq!(
            image.credential_scope("https://index.docker.io/v1/"),
            Some(0)
        );
        assert_eq!(image.credential_scope("docker.io/v1/"), None);
        let scoped = Reference::parse("docker.io/v1/app").unwrap();
        assert_eq!(scoped.credential_scope("docker.io/v1/"), Some(2));
    }

    #[test]
    fn docker_hub_has_one_name_and_its_own_api_host() {
        for server in [
            "https://index.docker.io/v1/",
            "docker.io",
            "registry-1.docker.io",
        ] {
            assert_eq!(registry_name(server), "docker.io");
        }
        assert_eq!(registry_name("https://ghcr.io/acme"), "ghcr.io");
        assert_eq!(
            Reference::parse("nginx").map(|r| r.api_host().to_owned()),
            Some("registry-1.docker.io".to_owned())
        );
        let written = Reference::parse("registry-1.docker.io/library/nginx").unwrap();
        assert_eq!(written.credential_scope("docker.io"), Some(0));
    }
}
