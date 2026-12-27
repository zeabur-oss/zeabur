//! Traefik `Middleware` objects on an Ingress [traefik-ingress]: the annotation that lists them,
//! and the names Zeabur gives the redirects, the basic auth and the IP limits it makes.
//!
//! [traefik-ingress]: https://doc.traefik.io/traefik/reference/routing-configuration/kubernetes/ingress/

use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;

use crate::kernel::digest::{hex, sha256};

/// The Ingress annotation that lists the middlewares of its routers, in order.
pub const MIDDLEWARES_ANNOTATION: &str = "traefik.ingress.kubernetes.io/router.middlewares";

/// The longest object name.
const NAME_MAX: usize = 253;

/// How the annotation names `name` of `namespace`: `<namespace>-<name>@kubernetescrd`.
#[must_use]
pub fn reference(namespace: &str, name: &str) -> String {
    format!("{namespace}-{name}@kubernetescrd")
}

/// The names of the middlewares in `meta`'s namespace that the annotation lists, in order.
#[must_use]
pub fn middlewares(meta: &ObjectMeta) -> Vec<String> {
    let namespace = meta.namespace.as_deref().unwrap_or_default();
    meta.annotations
        .as_ref()
        .and_then(|a| a.get(MIDDLEWARES_ANNOTATION))
        .into_iter()
        .flat_map(|list| list.split(','))
        .filter_map(|entry| {
            entry
                .trim()
                .strip_suffix("@kubernetescrd")?
                .strip_prefix(namespace)?
                .strip_prefix('-')
                .map(str::to_owned)
        })
        .collect()
}

/// The middleware that redirects `hostname` of Ingress `ingress`. It ends with a hash of both, as
/// hostnames can read the same once their dots are dashes or the name is cut.
#[must_use]
pub fn redirect_name(ingress: &str, hostname: &str) -> String {
    const HASH: usize = 8;
    let digest = hex(&sha256(format!("{ingress}/{hostname}").as_bytes()));
    let hash: String = digest.chars().take(HASH).collect();
    let mut name = format!("{ingress}-redirect-{}", hostname.replace('.', "-"));
    name.truncate(NAME_MAX - HASH - 1);
    format!("{}-{hash}", name.trim_end_matches(['-', '.']))
}

/// The name without a hash, which redirects made by Zeabur v0.3 have.
fn redirect_name_v0_3(ingress: &str, hostname: &str) -> String {
    let mut name = format!("{ingress}-redirect-{}", hostname.replace('.', "-"));
    name.truncate(NAME_MAX);
    name.trim_end_matches('-').to_owned()
}

/// The names the middleware that redirects `hostname` of Ingress `ingress` can have, the one a new
/// redirect gets first. Another hostname can have the second.
#[must_use]
pub fn redirect_names(ingress: &str, hostname: &str) -> [String; 2] {
    [
        redirect_name(ingress, hostname),
        redirect_name_v0_3(ingress, hostname),
    ]
}

/// The middleware among `listed` that redirects `hostname` of Ingress `ingress`, by its name.
#[must_use]
pub fn listed_redirect(listed: &[String], ingress: &str, hostname: &str) -> Option<String> {
    redirect_names(ingress, hostname)
        .into_iter()
        .find(|name| listed.contains(name))
}

/// The middleware, and the Secret of its users, that ask for a password on Ingress `ingress`.
#[must_use]
pub fn basic_auth_name(ingress: &str) -> String {
    const SUFFIX: &str = "-basic-auth";
    let mut name = ingress.to_owned();
    name.truncate(NAME_MAX - SUFFIX.len());
    format!("{name}{SUFFIX}")
}

/// The `ipAllowList` middleware that limits the client addresses of Ingress `ingress`.
#[must_use]
pub fn ip_allow_name(ingress: &str) -> String {
    const SUFFIX: &str = "-ip-allow";
    let mut name = ingress.to_owned();
    name.truncate(NAME_MAX - SUFFIX.len());
    format!("{name}{SUFFIX}")
}

/// The `errors` middleware that shows the project's error pages on Ingress `ingress`.
#[must_use]
pub fn error_pages_name(ingress: &str) -> String {
    const SUFFIX: &str = "-error-pages";
    let mut name = ingress.to_owned();
    name.truncate(NAME_MAX - SUFFIX.len());
    format!("{name}{SUFFIX}")
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    #[test]
    fn each_hostname_has_a_redirect_of_its_own() {
        let long = |end: &str| format!("{}.{end}", "a".repeat(NAME_MAX));
        for (one, other) in [
            ("a.b.test".to_owned(), "a-b.test".to_owned()),
            (long("one.test"), long("two.test")),
        ] {
            let (one, other) = (redirect_name("web", &one), redirect_name("web", &other));
            assert_ne!(one, other);
            assert!(one.len() <= NAME_MAX && other.len() <= NAME_MAX);
        }
    }

    #[test]
    fn a_redirect_is_found_by_its_name_with_and_without_a_hash() {
        let host = "www.shop.test";
        for name in [
            "web-redirect-www-shop-test".to_owned(),
            redirect_name("web", host),
        ] {
            let listed = [name.clone()];
            assert_eq!(listed_redirect(&listed, "web", host), Some(name));
        }
        assert_eq!(listed_redirect(&[], "web", host), None);
    }

    #[test]
    fn only_this_namespaces_crd_middlewares_are_read() {
        let meta = ObjectMeta {
            namespace: Some("shop".to_owned()),
            annotations: Some(BTreeMap::from([(
                MIDDLEWARES_ANNOTATION.to_owned(),
                "shop-web-basic-auth@kubernetescrd, other-x@kubernetescrd,auth@file".to_owned(),
            )])),
            ..ObjectMeta::default()
        };
        assert_eq!(middlewares(&meta), vec!["web-basic-auth"]);
    }
}
