//! Redirects and basic auth on a domain.
//!
//! - **On an Ingress** they are Traefik `Middleware` objects, listed in the Ingress annotation
//!   `traefik.ingress.kubernetes.io/router.middlewares` [traefik-mw]. Traefik must serve the kind,
//!   and the Ingress class, when it has one, must be Traefik's. A redirect is a `redirectRegex`
//!   that matches only its hostname, so the other hostnames of the Ingress keep their requests.
//!   Basic auth applies to every hostname of the Ingress. Its users are htpasswd lines with bcrypt
//!   hashes in a Secret; the password itself is not stored. The Ingress owns the middlewares and
//!   the Secret, so they go when it goes.
//! - **On an `HTTPRoute`** a redirect is a rule with a `RequestRedirect` filter [gw-redirect],
//!   first in `spec.rules`. A filter applies to every hostname of the route, so a hostname that
//!   shares its route first moves to a new route of its own, with the same parents and rules, named
//!   as "Add domain" names one. Gateway API refuses the filter next to `backendRefs` in one rule,
//!   so the redirect rule has none. It copies the `matches` of every other rule: of rules that
//!   match a request equally, the first in list order wins [gw-precedence]. The other rules stay,
//!   and stopping the redirect removes the redirect rule. Gateway API has no basic auth filter, so
//!   basic auth on an `HTTPRoute` is refused.
//!
//! [traefik-mw]: https://doc.traefik.io/traefik/reference/routing-configuration/kubernetes/ingress/
//! [gw-redirect]: https://gateway-api.sigs.k8s.io/reference/spec/#httprequestredirectfilter
//! [gw-precedence]: https://gateway-api.sigs.k8s.io/reference/spec/#httprouterule

use std::collections::BTreeMap;

use k8s_openapi::ByteString;
use k8s_openapi::api::core::v1::Secret;
use k8s_openapi::api::networking::v1::IngressTLS;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::{ObjectMeta, OwnerReference};
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use zeabur_model::Message;
use zeabur_model::adapters::traefik::{self, MIDDLEWARES_ANNOTATION};
use zeabur_model::http_route::{
    FilterType, HttpRoute, HttpRouteRulesFilters, HttpRouteRulesFiltersRequestRedirect,
    HttpRouteRulesMatches, HttpRouteRulesMatchesPath, PathMatchType,
};

use crate::change::{
    BasicAuthUser, Change, DataEdit, DataKind, ObjectName, RouteKind, RouteRef, Target, Warning,
};
use crate::checks::ResourceRef;
use crate::edit::LAST_APPLIED;
use crate::json::{add, list_at, meta_of, pointer, read_at, remove, replace, test};
use crate::objects::{Middleware, MiddlewareSpec, NewHttpRoute};
use crate::owned::made_for;
use crate::plan::{
    ErrorKind, PlanError, Planner, Working, error, http_route_target, ingress_target, to_json,
};
use crate::route::read_http_route;
use crate::rules::validate_hostname;

const TRAEFIK_GROUP: &str = "traefik.io";
const MIDDLEWARE_VERSION: &str = "v1alpha1";
/// Traefik checks the hash on each request, so a higher cost slows every page.
const BCRYPT_COST: u32 = 10;
/// The most rules, matches in one rule and matches in all rules of an `HTTPRoute` (Gateway API
/// v1.6 CRD validation).
const RULES_MAX: usize = 16;
const RULE_MATCHES_MAX: usize = 64;
const MATCHES_MAX: usize = 128;

/// The parts of a redirect's regex around its hostname.
const REDIRECT_FROM: &str = "^https?://";
const REDIRECT_PATH: &str = "(:[0-9]+)?/(.*)";

/// What a redirect of `hostname` matches: every path of the hostname, on any port.
fn redirect_regex(hostname: &str) -> String {
    let host = hostname.replace('.', "\\.");
    format!("{REDIRECT_FROM}{host}{REDIRECT_PATH}")
}

pub(crate) fn middleware_resource() -> ResourceRef {
    ResourceRef {
        group: TRAEFIK_GROUP.to_owned(),
        version: MIDDLEWARE_VERSION.to_owned(),
        resource: "middlewares".to_owned(),
    }
}

pub(crate) fn middleware_target(name: &str) -> Target {
    Target {
        api_version: format!("{TRAEFIK_GROUP}/{MIDDLEWARE_VERSION}"),
        kind: "Middleware".to_owned(),
        plural: "middlewares".to_owned(),
        name: name.to_owned(),
    }
}

/// The Traefik `Middleware`s a change reads first: the plan updates or deletes them.
#[must_use]
pub fn middleware_reads(change: &Change) -> Vec<(ResourceRef, String)> {
    if let Change::Redirect(redirect) = change
        && redirect.route.kind == RouteKind::Ingress
    {
        return traefik::redirect_names(&redirect.route.name, &redirect.hostname)
            .map(|name| (middleware_resource(), name))
            .into();
    }
    if let Change::BasicAuth(auth) = change
        && auth.route.kind == RouteKind::Ingress
    {
        return vec![(
            middleware_resource(),
            traefik::basic_auth_name(&auth.route.name),
        )];
    }
    crate::ip_limits::middleware_read(change)
        .or_else(|| crate::error_pages::middleware_read(change))
        .into_iter()
        .collect()
}

/// The `NetworkPolicy` a change reads first, if any: the plan updates or deletes it.
#[must_use]
pub fn policy_read(change: &Change) -> Option<(ResourceRef, String)> {
    crate::ip_limits::policy_read(change)
}

#[expect(
    clippy::multiple_inherent_impl,
    reason = "the planner's change kinds are split across modules by area"
)]
impl Planner<'_> {
    fn auth_users(
        &mut self,
        name: &str,
        owner: Option<&OwnerReference>,
        exists: bool,
        users: String,
    ) -> Result<(), PlanError> {
        if exists {
            return self.data(
                DataKind::Secret,
                name,
                &[DataEdit::Set {
                    key: "users".to_owned(),
                    value: users,
                }],
                None,
            );
        }
        self.created(
            Target::of::<Secret>(name),
            &Secret {
                metadata: self.owned_metadata(name, owner),
                type_: Some("Opaque".to_owned()),
                data: Some(BTreeMap::from([(
                    "users".to_owned(),
                    ByteString(users.into_bytes()),
                )])),
                ..Secret::default()
            },
        )
    }

    pub(crate) fn redirect(
        &mut self,
        route: &RouteRef,
        hostname: &str,
        to: Option<&str>,
        permanent: bool,
    ) -> Result<(), PlanError> {
        let to = to.map(str::to_ascii_lowercase);
        if hostname.starts_with("*.") || to.as_deref().is_some_and(|t| t.starts_with("*.")) {
            return Err(error(
                ErrorKind::BadRequest,
                "wildcard_redirect",
                "A redirect needs one hostname on each side, not a wildcard.",
            ));
        }
        if let Some(to) = &to {
            validate_hostname(to).map_err(|r| {
                error(
                    ErrorKind::BadRequest,
                    &r.0,
                    format!("{to:?} is not a hostname."),
                )
            })?;
            if to == hostname {
                return Err(error(
                    ErrorKind::BadRequest,
                    "redirect_loop",
                    format!("{hostname} cannot redirect to itself."),
                ));
            }
        }
        let object = self.checked_route(route, hostname)?;
        match route.kind {
            RouteKind::Ingress => {
                self.refuse_without_traefik(&object, &route.name)?;
                self.redirect_ingress(&route.name, &object, hostname, to.as_deref(), permanent)?;
            }
            RouteKind::HttpRoute => {
                let (name, object) = self.own_http_route(&route.name, object, hostname)?;
                self.redirect_http_route(&name, &object, to.as_deref(), permanent)?;
            }
        }
        if to.is_some() && permanent {
            self.warnings.push(Warning::PermanentRedirect {
                hostname: hostname.to_owned(),
            });
        }
        Ok(())
    }

    pub(crate) fn basic_auth(
        &mut self,
        route: &RouteRef,
        user: Option<&BasicAuthUser>,
    ) -> Result<(), PlanError> {
        route.kind.needs_ingress(
            "basic auth",
            "Gateway API has no basic auth filter. Add basic auth to a domain on an Ingress.",
        )?;
        if let Some(user) = user {
            check_user(user)?;
        }
        let object = self.checked_route(route, "")?;
        self.refuse_without_traefik(&object, &route.name)?;
        let meta = meta_of(&object)?;
        let ingress = route.name.as_str();
        let name = traefik::basic_auth_name(ingress);
        let listed = traefik::middlewares(&meta).contains(&name);
        let middleware = self.fetched_middleware(&name);
        let secret = self.input.snapshot.secret(&name);
        if let Some(object) = &middleware {
            check_auth_owner(&meta_of(object)?, &meta, "Middleware", &name)?;
        }
        let Some(user) = user else {
            if !listed && middleware.is_none() && secret.is_none() {
                return Err(error(
                    ErrorKind::NotFound,
                    "no_basic_auth",
                    format!("Ingress {ingress} asks for no password."),
                ));
            }
            // The Ingress stops listing the middleware before it goes.
            let index = self.working(ingress_target(ingress), object);
            if listed {
                self.unlist(index, &name)?;
            }
            if middleware.is_some() {
                self.delete(&middleware_resource(), &name, None)?;
            }
            if secret.is_some() {
                let secrets = ResourceRef {
                    group: String::new(),
                    version: "v1".to_owned(),
                    resource: "secrets".to_owned(),
                };
                let target = self.deletable_object(&secrets, &name)?;
                check_auth_owner(&meta_of(&target)?, &meta, "Secret", &name)?;
                self.delete(&secrets, &name, None)?;
            }
            return Ok(());
        };
        if let Some(secret) = secret {
            check_auth_owner(&secret.metadata, &meta, "Secret", &name)?;
        }
        let owner = owner_of(&meta);
        let line = htpasswd(user, &salt(self.input.now, ingress, &user.username))?;
        self.auth_users(&name, owner.as_ref(), secret.is_some(), format!("{line}\n"))?;
        if middleware.is_none() {
            self.created_middleware(
                &name,
                owner.as_ref(),
                MiddlewareSpec::BasicAuth {
                    secret: name.clone(),
                    remove_header: true,
                },
            )?;
        }
        let index = self.working(ingress_target(ingress), object.clone());
        if !listed {
            self.list(index, &name, false)?;
        }
        let tls: Vec<String> = list_at::<IngressTLS>(&object, "/spec/tls")?
            .into_iter()
            .flat_map(|t| t.hosts.unwrap_or_default())
            .collect();
        let plain: Vec<String> = RouteKind::Ingress
            .hosts(&object)?
            .into_iter()
            .filter(|h| !tls.contains(h))
            .collect();
        if !plain.is_empty() {
            self.warnings.push(Warning::PasswordOverHttp {
                route: ingress.to_owned(),
                hostnames: plain,
            });
        }
        Ok(())
    }
    /// Route `route` as read, after it is found not managed by a tool and to route `hostname`
    /// (when not empty). Its workloads join the plan's impact.
    #[expect(
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    pub(crate) fn checked_route(
        &mut self,
        route: &RouteRef,
        hostname: &str,
    ) -> Result<Value, PlanError> {
        let (object, meta, services) = self.route(route)?;
        Self::refuse_managed(&meta, route.kind.kind_name(), &route.name)?;
        if !hostname.is_empty() && !route.kind.hosts(&object)?.iter().any(|h| h == hostname) {
            return Err(error(
                ErrorKind::NotFound,
                "unknown_host",
                format!("{} does not route {hostname}.", route.name),
            ));
        }
        let behind = self.behind(&services);
        self.impact.extend(behind);
        Ok(object)
    }

    #[expect(
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    pub(crate) fn refuse_without_traefik(
        &self,
        ingress: &Value,
        name: &str,
    ) -> Result<(), PlanError> {
        let served = self
            .input
            .cluster
            .kinds
            .iter()
            .any(|k| k.group == TRAEFIK_GROUP && k.kind == "Middleware");
        let class = match read_at::<String>(ingress, "/spec/ingressClassName")? {
            Some(class) => Some(class),
            None => meta_of(ingress)?
                .annotations
                .and_then(|a| a.get("kubernetes.io/ingress.class").cloned()),
        };
        if served && class.is_none_or(|c| c.contains("traefik")) {
            return Ok(());
        }
        Err(error(
            ErrorKind::Invalid,
            "needs_traefik",
            format!(
                "Redirects, passwords, IP limits and error pages on Ingress {name} need Traefik, and {}.",
                if served {
                    "its class is not Traefik's"
                } else {
                    "this cluster does not serve Traefik middlewares"
                }
            ),
        ))
    }

    /// The middleware that redirects `hostname` of the Ingress `ingress`, or the name of a new one:
    /// one that Zeabur made for another hostname is not it.
    fn redirect_middleware(
        &self,
        meta: &ObjectMeta,
        ingress: &str,
        hostname: &str,
    ) -> Result<String, PlanError> {
        let listed = traefik::middlewares(meta);
        for name in traefik::redirect_names(ingress, hostname) {
            let regex: Option<String> = self
                .fetched_middleware(&name)
                .map(|found| read_at(&found, "/spec/redirectRegex/regex"))
                .transpose()?
                .flatten();
            let others = regex.as_ref().is_some_and(|regex| {
                regex.starts_with(REDIRECT_FROM)
                    && regex.ends_with(REDIRECT_PATH)
                    && *regex != redirect_regex(hostname)
            });
            if !others && (regex.is_some() || listed.contains(&name)) {
                return Ok(name);
            }
        }
        Ok(traefik::redirect_name(ingress, hostname))
    }

    #[expect(
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    fn redirect_ingress(
        &mut self,
        ingress: &str,
        object: &Value,
        hostname: &str,
        to: Option<&str>,
        permanent: bool,
    ) -> Result<(), PlanError> {
        let meta = meta_of(object)?;
        let name = self.redirect_middleware(&meta, ingress, hostname)?;
        let listed = traefik::middlewares(&meta).contains(&name);
        let middleware = self.fetched_middleware(&name);
        let Some(to) = to else {
            if !listed && middleware.is_none() {
                return Err(error(
                    ErrorKind::NotFound,
                    "not_redirected",
                    format!("{hostname} does not redirect."),
                ));
            }
            let index = self.working(ingress_target(ingress), object.clone());
            if listed {
                self.unlist(index, &name)?;
            }
            if middleware.is_some() {
                self.delete(&middleware_resource(), &name, None)?;
            }
            return Ok(());
        };
        let spec = MiddlewareSpec::RedirectRegex {
            regex: redirect_regex(hostname),
            replacement: format!("https://{to}/${{2}}"),
            permanent,
        };
        if let Some(found) = middleware {
            let index = self.working(middleware_target(&name), found);
            self.patch(index, vec![add("/spec", to_json(&spec)?)])?;
        } else {
            self.created_middleware(&name, owner_of(&meta).as_ref(), spec)?;
        }
        let index = self.working(ingress_target(ingress), object.clone());
        if !listed {
            // Before basic auth, so a redirect asks for no password.
            self.list(index, &name, true)?;
        }
        Ok(())
    }

    #[expect(
        clippy::disallowed_methods,
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    fn redirect_http_route(
        &mut self,
        name: &str,
        object: &Value,
        to: Option<&str>,
        permanent: bool,
    ) -> Result<(), PlanError> {
        let route = read_http_route(object)?;
        // Edge: the rules as read, which a `test` operation pins and a copy carries over.
        let rules = list_at::<Value>(object, "/spec/rules")?;
        let found = redirect_rule(&route);
        let index = self.working(http_route_target(name), object.clone());
        let Some(to) = to else {
            let Some(at) = found else {
                return Err(error(
                    ErrorKind::NotFound,
                    "not_redirected",
                    format!("HTTPRoute {name} does not redirect."),
                ));
            };
            let path = format!("/spec/rules/{at}");
            let rule = rules.get(at).cloned().unwrap_or_default();
            return self.patch(index, vec![test(&path, rule), remove(&path)]);
        };
        let filters = to_json(&[HttpRouteRulesFilters {
            r#type: FilterType::RequestRedirect,
            request_redirect: Some(HttpRouteRulesFiltersRequestRedirect {
                scheme: Some("https".to_owned()),
                hostname: Some(to.to_owned()),
                status_code: Some(if permanent { 301 } else { 302 }),
            }),
        }])?;
        if let Some(at) = found {
            let path = format!("/spec/rules/{at}/filters");
            let before = rules
                .get(at)
                .and_then(|r| r.get("filters"))
                .cloned()
                .unwrap_or_default();
            return self.patch(index, vec![test(&path, before), replace(&path, filters)]);
        }
        // A rule without matches matches every path, as a `PathPrefix` of `/`.
        let every = to_json(&HttpRouteRulesMatches {
            path: Some(HttpRouteRulesMatchesPath {
                r#type: Some(PathMatchType::PathPrefix),
                value: Some("/".to_owned()),
            }),
            ..HttpRouteRulesMatches::default()
        })?;
        let own_matches = |rule: &Value| -> Vec<Value> {
            rule.get("matches")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default()
        };
        let mut matches: Vec<Value> = Vec::new();
        for rule in &rules {
            let own = own_matches(rule);
            let entries = if own.is_empty() {
                std::slice::from_ref(&every)
            } else {
                own.as_slice()
            };
            for entry in entries {
                if !matches.contains(entry) {
                    matches.push(entry.clone());
                }
            }
        }
        let total: usize = rules
            .iter()
            .map(|r| own_matches(r).len().max(1))
            .sum::<usize>()
            + matches.len();
        if rules.len() >= RULES_MAX || matches.len() > RULE_MATCHES_MAX || total > MATCHES_MAX {
            return Err(error(
                ErrorKind::Invalid,
                "too_many_rules",
                format!(
                    "HTTPRoute {name} has too many rules or matches for a redirect rule that copies them; add the redirect with kubectl."
                ),
            ));
        }
        // The matches are copied as read, so a field Zeabur does not know stays.
        let rule = json!({"matches": matches, "filters": filters});
        let operation = if route.spec.rules.is_some() {
            add("/spec/rules/0", rule)
        } else {
            add("/spec/rules", json!([rule]))
        };
        self.patch(index, vec![operation])
    }

    /// `HTTPRoute` `name` as read, when `hostname` is its only hostname. Otherwise the hostname
    /// moves to a new route of its own, as "Add domain" names one, with the same parents and
    /// rules: a filter applies to every hostname of a route.
    #[expect(
        clippy::disallowed_methods,
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    pub(crate) fn own_http_route(
        &mut self,
        name: &str,
        object: Value,
        hostname: &str,
    ) -> Result<(String, Value), PlanError> {
        if read_http_route(&object)?
            .spec
            .hostnames
            .unwrap_or_default()
            .len()
            <= 1
        {
            return Ok((name.to_owned(), object));
        }
        let services = RouteKind::HttpRoute.services(&object)?;
        let own = self.own_route_name(&services, name, hostname);
        let meta = meta_of(&object)?;
        let mut annotations = meta.annotations.unwrap_or_default();
        annotations.remove(LAST_APPLIED);
        let metadata = ObjectMeta {
            name: Some(own.clone()),
            namespace: Some(self.input.snapshot.namespace.clone()),
            labels: meta.labels,
            annotations: (!annotations.is_empty()).then_some(annotations),
            ..ObjectMeta::default()
        };
        // The spec is copied as read, not through `httproutes::HttpRoute`: a field outside
        // the standard channel moves with the hostname.
        let mut spec = object.get("spec").cloned().unwrap_or_default();
        if let Some(map) = spec.as_object_mut() {
            map.insert("hostnames".to_owned(), json!([hostname]));
        }
        let body = to_json(&NewHttpRoute::new(metadata, spec))?;
        let route = RouteRef {
            kind: RouteKind::HttpRoute,
            name: name.to_owned(),
        };
        self.remove_domain(&route, hostname)?;
        self.created(http_route_target(&own), &body)?;
        self.warnings.push(Warning::DomainMoved {
            hostname: hostname.to_owned(),
            from: ObjectName::of("HTTPRoute", name),
            to: ObjectName::of("HTTPRoute", &own),
        });
        Ok((own, body))
    }

    #[expect(
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    pub(crate) fn fetched_middleware(&self, name: &str) -> Option<Value> {
        let resource = middleware_resource();
        self.input
            .reads
            .objects
            .iter()
            .find(|f| f.resource == resource && f.name == name)
            .map(|f| f.object.clone())
    }

    pub(crate) fn owned_metadata(&self, name: &str, owner: Option<&OwnerReference>) -> ObjectMeta {
        ObjectMeta {
            name: Some(name.to_owned()),
            namespace: Some(self.input.snapshot.namespace.clone()),
            owner_references: owner.map(|owner| vec![owner.clone()]),
            ..ObjectMeta::default()
        }
    }

    pub(crate) fn created_middleware(
        &mut self,
        name: &str,
        owner: Option<&OwnerReference>,
        spec: MiddlewareSpec,
    ) -> Result<(), PlanError> {
        let body = Middleware {
            api_version: format!("{TRAEFIK_GROUP}/{MIDDLEWARE_VERSION}"),
            kind: "Middleware",
            metadata: self.owned_metadata(name, owner),
            spec,
        };
        self.created(middleware_target(name), &body)
    }

    pub(crate) fn created<T: Serialize>(
        &mut self,
        target: Target,
        body: &T,
    ) -> Result<(), PlanError> {
        self.objects.push(Working {
            target,
            original: None,
            current: to_json(body)?,
            operations: Vec::new(),
            deleted: false,
        });
        Ok(())
    }

    /// Adds middleware `name` to the annotation of Ingress `index`: first, or last.
    pub(crate) fn list(&mut self, index: usize, name: &str, first: bool) -> Result<(), PlanError> {
        let entry = traefik::reference(&self.input.snapshot.namespace, name);
        self.edit_list(index, |entries| {
            if first {
                entries.insert(0, entry);
            } else {
                entries.push(entry);
            }
        })
    }

    pub(crate) fn unlist(&mut self, index: usize, name: &str) -> Result<(), PlanError> {
        let entry = traefik::reference(&self.input.snapshot.namespace, name);
        self.edit_list(index, |entries| entries.retain(|e| *e != entry))
    }

    fn edit_list(
        &mut self,
        index: usize,
        edit: impl FnOnce(&mut Vec<String>),
    ) -> Result<(), PlanError> {
        let current = self.current(index);
        let listed = meta_of(current)?
            .annotations
            .and_then(|a| a.get(MIDDLEWARES_ANNOTATION).cloned());
        let mut entries: Vec<String> = listed
            .iter()
            .flat_map(|list| list.split(','))
            .map(str::trim)
            .filter(|e| !e.is_empty())
            .map(str::to_owned)
            .collect();
        edit(&mut entries);
        self.set_annotation(index, MIDDLEWARES_ANNOTATION, &entries.join(","))
    }

    /// Sets annotation `key` of object `index` to `after`, or removes it when `after` is empty.
    #[expect(
        clippy::disallowed_methods,
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    pub(crate) fn set_annotation(
        &mut self,
        index: usize,
        key: &str,
        after: &str,
    ) -> Result<(), PlanError> {
        let current = self.current(index);
        let path = pointer(&["metadata", "annotations", key]);
        let before = current.pointer(&path).and_then(Value::as_str);
        let operations = match before {
            Some(before) if after.is_empty() => vec![test(&path, json!(before)), remove(&path)],
            Some(before) => vec![test(&path, json!(before)), replace(&path, json!(after))],
            None => {
                let mut ops = Vec::new();
                let annotations = "/metadata/annotations";
                if let Some(map) = current.pointer(annotations) {
                    ops.push(test(annotations, map.clone()));
                    ops.push(add(&path, json!(after)));
                } else {
                    // JSON Patch cannot test for an absent map.
                    if current.pointer("/metadata/generation").is_some()
                        && let Some(version) = current.pointer("/metadata/resourceVersion")
                    {
                        ops.push(test("/metadata/resourceVersion", version.clone()));
                    }
                    ops.push(add(annotations, json!({ key: after })));
                }
                ops
            }
        };
        self.patch(index, operations)
    }
}

fn check_user(user: &BasicAuthUser) -> Result<(), PlanError> {
    let refused = |code: &str, detail: &str| {
        let mut refused = error(ErrorKind::BadRequest, code, detail);
        refused.field = Some(
            if code == "invalid_username" {
                "username"
            } else {
                "password"
            }
            .to_owned(),
        );
        Err(refused)
    };
    if user.username.is_empty()
        || user.username.contains(':')
        || user.username.chars().any(char::is_whitespace)
    {
        return refused(
            "invalid_username",
            "A user name needs at least one character, and no colon or space.",
        );
    }
    if !(8..=72).contains(&user.password.len()) {
        return refused(
            "invalid_password",
            "A password needs 8 to 72 bytes; bcrypt reads no more than 72.",
        );
    }
    Ok(())
}

/// The salt is fixed by the plan's time, so the plan and its apply write the same hash.
fn salt(now: &str, ingress: &str, username: &str) -> [u8; 16] {
    let digest = Sha256::digest(format!("{now}\n{ingress}\n{username}"));
    let mut salt = [0; 16];
    salt.copy_from_slice(digest.get(..16).unwrap_or(&[0; 16]));
    salt
}

fn htpasswd(user: &BasicAuthUser, salt: &[u8; 16]) -> Result<String, PlanError> {
    let hash = bcrypt::non_truncating_hash_with_salt(&user.password, BCRYPT_COST, *salt)
        .map_err(|e| error(ErrorKind::BadRequest, "invalid_password", e.to_string()))?;
    Ok(format!(
        "{}:{}",
        user.username,
        hash.format_for_version(bcrypt::Version::TwoY)
    ))
}

/// The index of the redirect rule of `HTTPRoute` `route`: a rule with a `RequestRedirect`
/// filter and no `backendRefs`.
pub(crate) fn redirect_rule(route: &HttpRoute) -> Option<usize> {
    route.spec.rules.iter().flatten().position(|rule| {
        rule.backend_refs.as_deref().unwrap_or_default().is_empty()
            && rule
                .filters
                .iter()
                .flatten()
                .any(|f| f.r#type == FilterType::RequestRedirect)
    })
}

fn check_auth_owner(
    object: &ObjectMeta,
    ingress: &ObjectMeta,
    kind: &str,
    name: &str,
) -> Result<(), PlanError> {
    if made_for(object, ingress.uid.as_deref(), None) {
        return Ok(());
    }
    Err(crate::plan::refusal(
        ErrorKind::Conflict,
        "auth_name_taken",
        format!("{kind} {name} already exists and doesn't belong to this Ingress."),
        Message::new("problem.summary.basicAuth.nameTaken")
            .with("kind", kind)
            .with("name", name),
        Message::new("problem.basicAuth.fix.nameTaken"),
    ))
}

/// An owner reference to the Ingress, so the garbage collector deletes what it owns with it.
pub(crate) fn owner_of(meta: &ObjectMeta) -> Option<OwnerReference> {
    Some(OwnerReference {
        api_version: "networking.k8s.io/v1".to_owned(),
        kind: "Ingress".to_owned(),
        name: meta.name.clone()?,
        uid: meta.uid.clone()?,
        ..OwnerReference::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hash_is_one_traefik_reads_and_the_same_on_apply() {
        let user = BasicAuthUser {
            username: "ops".to_owned(),
            password: "correct horse".to_owned(),
        };
        let line = htpasswd(&user, &salt("2026-10-23T10:00:00Z", "web", "ops")).unwrap();
        let again = htpasswd(&user, &salt("2026-10-23T10:00:00Z", "web", "ops")).unwrap();
        assert_eq!(line, again);
        let hash = line.strip_prefix("ops:").unwrap();
        assert!(hash.starts_with("$2y$10$"));
        assert!(bcrypt::verify("correct horse", hash).unwrap());
    }
}
