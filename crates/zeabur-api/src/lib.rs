#![doc = include_str!("../README.md")]
//! # Paths
//!
//! Paths follow the resource hierarchy [aip-121], with lower-case kinds (any case is accepted)
//! and two segments for kind and name, which keep names with dots unambiguous. The routes are
//! listed in `openapi.yaml`, which is generated from the handlers.
//!
//! There are no `/connections`, `/relations`, `/pods` or `/containers` collections: they only
//! mean something inside the project graph, which the document holds whole.
//!
//! Every write to a project goes through `plan` and `apply` (see the `projects::writes` module):
//! the preconditions of the reviewed writes (`test` operations, uid and `resourceVersion`) are
//! those of an apply, so writes need no `If-Match`, `412` or `428`. A
//! rollback is a plan too (the `rollback` change), as are storage, probes, compute and YAML
//! edits, adopting a namespace, letting it go and a project's details, so there is one write
//! path. Zeabur's own settings are not a project's: a `PUT` writes their ConfigMap directly, as
//! the person (see the `settings` module).
//!
//! # Compatibility
//!
//! Every client runs the API of its own build: the server embeds the web interface, and Zeabur
//! Desktop and `zeaburctl` serve the API in their own process. A change to the API therefore
//! never meets a client of another version. Once the API is promised to other clients, it
//! changes only by addition [aip-180] [k8s-api-changes].
//!
//! # References
//!
//! - [aip-121] Google, "AIP-121: Resource-oriented design." <https://google.aip.dev/121>
//! - [aip-180] Google, "AIP-180: Backwards compatibility." <https://google.aip.dev/180>
//! - [k8s-api-changes] Kubernetes SIG Architecture, "Changing the API," kubernetes/community. <https://github.com/kubernetes/community/blob/master/contributors/devel/sig-architecture/api_changes.md>
//!
//! [aip-121]: https://google.aip.dev/121
//! [aip-180]: https://google.aip.dev/180
//! [k8s-api-changes]: https://github.com/kubernetes/community/blob/master/contributors/devel/sig-architecture/api_changes.md

#![cfg_attr(
    test,
    allow(
        clippy::disallowed_types,
        clippy::disallowed_methods,
        reason = "tests build JSON fixtures; the non-test build checks production code"
    )
)]

pub mod access;
pub mod account;
pub mod alerts;
mod cache;
pub mod cluster;
mod conflicts;
mod error;
pub mod extract;
pub mod gaps;
pub mod git;
mod github;
mod handlers;
mod head;
pub mod history;
pub mod identity;
pub mod images;
pub mod local;
pub mod measure;
pub mod members;
pub mod notifications;
pub mod own_terminal;
pub mod page;
pub mod pods;
pub mod problems;
pub mod projects;
mod query;
pub mod releases;
pub mod resolve;
pub mod resources;
mod role_yaml;
pub mod rules;
pub mod security;
pub mod services;
pub mod settings;
pub mod timeline;
mod timing;
pub mod tools;
pub mod used;
pub mod views;
pub mod vulnerabilities;
pub mod writes;

use std::sync::Arc;

use axum::Router;
pub use error::ApiError;
pub use handlers::AppState;
pub use settings::Settings;
use utoipa::OpenApi;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
pub use zeabur_apply::sealing;
pub use zeabur_catalog::api::DEFAULT_URL as CATALOG_URL;

use crate::access::ClusterAccess;

/// The description of the API that is not attached to a route.
#[derive(OpenApi)]
#[openapi(
    info(
        title = "Zeabur API",
        // The API's own version, not Zeabur's: it changes only with an incompatible change.
        version = "1",
        description = "Kubernetes made simple and secure by default. Every request acts as the \
person making it; errors are RFC 9457 problems that keep kube-apiserver's own answer.

**Shapes.** A get returns the resource itself, with `unreadable` naming the kinds the person may \
not list. A list returns `{items}` with every item; events take a `limit` (100 by default, 500 \
at most) and say in `totalSize` how many matched. Every value names the Kubernetes object it came \
from (`origin`), every top-level node has an `id` in the shape of its path, and times are RFC \
3339.

**Caching.** Every answer carries `Cache-Control: no-store`.

**Consistency.** A project is read with one consistent LIST per kind, issued concurrently. Kinds \
are not read at one shared resourceVersion, which Kubernetes does not offer across kinds, so a \
response can briefly show, for example, a pod that a just-deleted workload owned; the next read \
corrects it. Zeabur promises freshness (nothing older than the request), not a single-revision \
snapshot.

**Errors.** The problem `kind` and `reason` are open enumerations: expect new values, treat an \
unknown `kind` by its HTTP status and ignore an unknown `reason`. `429` and `503` carry \
kube-apiserver's `Retry-After` when it gave one.

**Compatibility.** The embedded web interface ships with the API; other clients are not yet \
promised a stable `/api/v1`.",
        license(name = "Apache-2.0", identifier = "Apache-2.0")
    ),
    tags(
        (name = "identity", description = "Who you are and what you may do"),
        (name = "members", description = "Everyone Zeabur Identity signs in: passkeys, setup links, removals"),
        (name = "cluster", description = "The cluster and what it has installed"),
        (name = "projects", description = "Projects (namespaces), their events, and changes: plan, then apply"),
        (name = "services", description = "A project's services (workloads): releases and usage history"),
        (name = "pods", description = "A pod's containers: logs, a terminal over a WebSocket, and their files"),
        (name = "resources", description = "A project's resources and objects of any kind, as YAML"),
        (name = "settings", description = "Zeabur's own settings"),
    ),
    components(schemas(
        cluster::admin_asks::ClusterRole,
        pods::exec::ClientFrame,
        pods::exec::ServerFrame,
        pods::files::upload::UploadFrame,
        rules::DatabaseName,
        rules::DrainPodSelector,
        rules::PodTemplates,
        rules::ProjectName,
        rules::SslipName
    ))
)]
struct ApiDoc;

// The server registers each handler from the path and methods of its `#[utoipa::path]` and nothing
// else. utoipa-axum's `routes!` also builds every operation and schema, so with it the server built
// the whole document at start and kept all the schema code in the binary (#76). Only `openapi()`
// builds the document now, for the test that writes `openapi.yaml`.
//
// `described!` names the struct `#[utoipa::path]` generates for a handler, `__path_<handler>`, the
// way utoipa-axum's own `routes!` does; utoipa does not document that name. If a utoipa upgrade
// changes it, `routes()` stops compiling: see how the new `utoipa_axum::routes!` reaches the
// `utoipa::Path` impl and do the same in `described!`. Until then, `openapi_router()
// .split_for_parts().0` is a working `routes()`, at the cost of the size and memory above.
macro_rules! handlers {
    ($then:ident) => {
        $then! {
            identity::whoami,
            identity::get,
            cluster::get,
            cluster::zeabur::get,
            cluster::upgrade::get,
            cluster::capabilities,
            cluster::capabilities_head,
            cluster::catalog::get,
            cluster::component_health::list,
            cluster::component_users::list,
            cluster::crowdsec::get,
            cluster::crowdsec::allow,
            cluster::components::plan,
            cluster::components::apply,
            cluster::ai_builder::get,
            cluster::ai_builder::project,
            cluster::ai_builder::plan,
            cluster::ai_builder::apply,
            cluster::backups::get,
            cluster::backups::head,
            cluster::backup_projects::get,
            cluster::backups::plan,
            cluster::backups::apply,
            cluster::backup_download::download,
            cluster::backup_projects::deleted,
            cluster::backup_projects::of_backup,
            cluster::issuers::get,
            cluster::s3_destinations::get,
            cluster::s3_destinations::plan,
            cluster::s3_destinations::apply,
            cluster::github_app::get,
            cluster::github_app::head,
            cluster::github_app::manifest,
            cluster::github_app::form,
            cluster::github_app::conversion,
            cluster::github_app::plan,
            cluster::github_app::apply,
            notifications::cluster_get,
            notifications::cluster_head,
            notifications::cluster_plan,
            notifications::cluster_apply,
            cluster::config_reload::get,
            cluster::templates::list,
            cluster::templates::get,
            cluster::templates::readme,
            own_terminal::open,
            cluster::tools::status,
            cluster::tools::plan,
            cluster::tools::apply,
            cluster::tools::delete,
            cluster::tools::terminal,
            cluster::admin_asks::role,
            cluster::admin_asks::terminal_access,
            cluster::maintenance::plan,
            cluster::maintenance::apply,
            cluster::maintenance::drain::read,
            cluster::node_manifest::get,
            cluster::node_labels::plan,
            cluster::node_labels::apply,
            cluster::reservation::get,
            cluster::reservation::plan,
            cluster::reservation::apply,
            cluster::node_services::list,
            cluster::build_permissions::plan,
            cluster::build_permissions::apply,
            cluster::store_fences::plan,
            cluster::store_fences::apply,
            cluster::nodes,
            cluster::nodes_head,
            cluster::usage::get,
            cluster::disk_list::list,
            cluster::project_usage::get,
            cluster::health,
            cluster::upgrades,
            cluster::events,
            cluster::events_head,
            alerts::cluster,
            security::cluster,
            gaps::cluster,
            problems::cluster,
            projects::list,
            projects::names,
            projects::get,
            projects::placement::get,
            projects::namespace::get,
            projects::gateways::list,
            gaps::project,
            problems::project,
            resources::objects::list,
            resources::objects::get,
            resources::creatable::list,
            resources::schemas::get,
            resources::config::config_maps,
            resources::config::reveal_secret,
            resources::config::secret_keys,
            projects::events::events,
            pods::logs::logs,
            pods::logs::follow_logs,
            pods::exec::exec,
            pods::debug::get,
            pods::files::get,
            pods::files::list,
            pods::files::delete,
            pods::files::download,
            pods::files::upload::upload,
            pods::files::preview,
            pods::files::make_folder,
            pods::files::search,
            pods::files::archive,
            pods::files::transfer_move,
            pods::files::transfer_copy,
            tools::status,
            tools::delete,
            tools::terminal,
            services::releases::releases,
            services::trace::trace,
            services::response::get,
            timeline::service,
            services::rollout::rollout,
            services::runs::runs,
            services::evidence::evidence,
            services::failure::failure,
            timeline::project,
            projects::writes::plan,
            projects::writes::apply,
            projects::templates::deployed,
            projects::templates::preview,
            projects::writes::certificates::get,
            projects::backups::get,
            notifications::project_get,
            notifications::project_plan,
            notifications::project_apply,
            alerts::project,
            vulnerabilities::service,
            projects::databases::get,
            projects::object_storage::get,
            projects::bucket_files::list,
            projects::bucket_files::count,
            projects::bucket_files::delete,
            projects::bucket_files::download,
            projects::bucket_files::preview,
            projects::bucket_files::upload,
            projects::bucket_files::start_upload,
            projects::bucket_files::upload_part,
            projects::bucket_files::complete_upload,
            projects::bucket_files::abort_upload,
            projects::bucket_files::make_folder,
            projects::bucket_files::move_object,
            projects::bucket_files::copy_object,
            projects::database_export::export,
            projects::volume_backups::draft,
            projects::volume_backups::stop,
            projects::volume_backups::now,
            projects::database_changes::backups,
            projects::database_changes::stop,
            projects::database_changes::now,
            projects::database_changes::remove,
            projects::database_changes::shape,
            projects::database_changes::update,
            projects::database_changes::automatic_updates,
            projects::database_changes::per_thread_caches,
            projects::database_readers::get,
            projects::database_restores::restore,
            projects::database_restores::again,
            projects::object_storage_changes::create_bucket,
            projects::object_storage_changes::delete_bucket,
            projects::object_storage_changes::storage,
            projects::object_storage_changes::update,
            projects::volume_restores::get,
            projects::volume_restores::list,
            projects::volume_restores::draft,
            projects::volume_restores::users,
            projects::builds::get,
            projects::builds::run_phases,
            projects::build_options::options,
            projects::source_upload::start,
            projects::source_upload::chunk,
            projects::source_upload::complete,
            projects::deploy_keys::host_keys,
            git::repository,
            git::inspect,
            cluster::github_app::project,
            images::inspect,
            projects::compose::convert_compose,
            projects::image_service::yaml,
            projects::deploy_keys::public,
            projects::network_policy::presets,
            projects::project_isolation::isolate,
            projects::project_isolation::allow,
            projects::project_isolation::disallow,
            projects::private_address::get,
            projects::namespace_access::get,
            projects::usage::get,
            projects::usage::volumes,
            projects::recommendations::get,
            projects::scaling::get,
            projects::attacks::get,
            projects::servers::get,
            projects::uptime::get,
            projects::uptime::history::get,
            projects::storage::get,
            services::metrics::get,
            services::requests::get,
            services::logs::history,
            services::request_log::list,
            settings::store::get_setting,
            settings::store::set,
            settings::cluster_name::get_setting,
            settings::cluster_name::set,
            settings::domains::get_setting,
            settings::domains::set,
            settings::public_addresses::get_setting,
            settings::public_addresses::set,
            settings::sign_in::get_setting,
            settings::sign_in::set,
            account::get,
            account::admin,
            account::client_address,
            members::handlers::list,
            members::handlers::head,
            members::apps::list,
            members::plan::plan,
            members::plan::apply,
            members::handlers::revoke_invitation,
            members::handlers::setup_link,
            members::handlers::remove_passkey,
            members::token_rights::get,
        }
    };
}

macro_rules! described {
    (@ [$($module:ident)*] $segment:ident :: $($rest:tt)+) => {
        described!(@ [$($module)* $segment] $($rest)+)
    };
    (@ [$($module:ident)*] $handler:ident) => {
        pastey::paste!($($module::)* [<__path_ $handler>])
    };
    ($($path:tt)+) => {
        described!(@ [] $($path)+)
    };
}

fn routes() -> Router<AppState> {
    macro_rules! serve {
        ($($($segment:ident)::+),+ $(,)?) => {{
            let router = Router::new();
            $(let router = route::<described!($($segment)::+), _, _>(router, $($segment)::+);)+
            router
        }};
    }
    handlers!(serve)
}

fn route<P, H, T>(router: Router<AppState>, handler: H) -> Router<AppState>
where
    P: utoipa::Path,
    H: axum::handler::Handler<T, AppState>,
    T: 'static,
{
    use utoipa_axum::PathItemExt;
    let filter = P::methods()
        .iter()
        .map(PathItemExt::to_method_filter)
        .reduce(axum::routing::MethodFilter::or);
    match filter {
        Some(filter) => {
            let path = P::path();
            let mut method = axum::routing::on(filter, handler);
            // A 1 MiB file can appear in both the change and the reviewed patch, with JSON
            // escaping.
            if matches!(
                path.as_str(),
                "/api/v1/projects/{project}/plan" | "/api/v1/projects/{project}/apply"
            ) {
                method = method.layer(axum::extract::DefaultBodyLimit::max(20 << 20));
            }
            router.route(&path, method)
        }
        None => router,
    }
}

fn openapi_router() -> OpenApiRouter<AppState> {
    macro_rules! describe {
        ($($($segment:ident)::+),+ $(,)?) => {{
            // One function per handler keeps each description's stack frame apart; folding them
            // keeps one router on this frame, which an unoptimized build would copy per handler.
            let describe: &[fn(OpenApiRouter<AppState>) -> OpenApiRouter<AppState>] =
                &[$(|router| router.routes(routes!($($segment)::+))),+];
            describe
                .iter()
                .fold(OpenApiRouter::with_openapi(ApiDoc::openapi()), |router, add| add(router))
        }};
    }
    handlers!(describe)
}

/// The schema names that two different shapes share.
///
/// utoipa names a schema after its type and keeps only one of two types with the same name, so
/// the other type's fields get the wrong schema without an error. Each clash names the handlers
/// that reach each shape; rename one type with `#[schema(as = …)]`.
#[must_use]
pub fn schema_clashes() -> Vec<String> {
    macro_rules! collect {
        ($($($segment:ident)::+),+ $(,)?) => {{
            let mut found = Vec::new();
            $({
                let mut schemas = Vec::new();
                <described!($($segment)::+) as utoipa::__dev::SchemaReferences>::schemas(
                    &mut schemas,
                );
                let handler = stringify!($($segment)::+);
                found.extend(schemas.into_iter().map(|(name, schema)| (handler, name, schema)));
            })+
            found
        }};
    }
    clashes(handlers!(collect))
}

/// The names in `found` (handler, schema name, schema) that have more than one shape.
fn clashes(
    found: Vec<(
        &str,
        String,
        utoipa::openapi::RefOr<utoipa::openapi::schema::Schema>,
    )>,
) -> Vec<String> {
    let mut shapes: std::collections::BTreeMap<String, Vec<_>> = std::collections::BTreeMap::new();
    for (handler, name, schema) in found {
        let seen = shapes.entry(name).or_default();
        if !seen.iter().any(|(shape, _)| *shape == schema) {
            seen.push((schema, handler.replace(' ', "")));
        }
    }
    shapes
        .into_iter()
        .filter(|(_, seen)| seen.len() > 1)
        .map(|(name, seen)| {
            let handlers: Vec<&str> = seen.iter().map(|(_, handler)| handler.as_str()).collect();
            format!(
                "`{name}` has {} shapes, reached from {}",
                seen.len(),
                handlers.join(" and ")
            )
        })
        .collect()
}

/// What [`router_with`] builds the API with.
///
/// [`Options::default`] is what [`router`] uses: the system clock and resolver, a plan key made at
/// start, no direct store access and no terminal namespace. No private hosts are declared.
pub struct Options {
    /// Zeabur's settings (see [`settings`]).
    pub settings: Settings,
    /// The time now.
    pub clock: fn() -> zeabur_kube::k8s_openapi::jiff::Timestamp,
    /// The key values a plan carries are sealed with; a key read from a file outlives a restart.
    pub plan_key: Option<Arc<sealing::PlanKey>>,
    /// How long a terminal may idle before the server closes it.
    pub terminal_idle: std::time::Duration,
    /// How domains are looked up for a route's trace.
    pub resolver: Arc<dyn resolve::Resolve>,
    /// Where the issuer lets people manage how they sign in.
    pub sign_in: Arc<dyn account::SignInPage>,
    /// Reads the default stores at their Services' addresses: Zeabur runs in the cluster. `None`
    /// reads them through kube-apiserver's service proxy.
    pub store_http: Option<history::StoreHttp>,
    /// Reads images' configurations; `None` connects to registries at `reach`, trusting
    /// `settings.trusted_ca`.
    pub images: Option<Arc<images::Inspector>>,
    /// Which addresses registries, buckets and GitHub may be reached at.
    pub reach: zeabur_http::Reach,
    /// Asks services' sites; `None` connects at `reach`, trusting `settings.trusted_ca`.
    pub sites: Option<Arc<dyn services::response::Sites>>,
    /// The server's ServiceAccount. Absent in local mode.
    pub service_account: Option<Arc<dyn zeabur_kube::Cluster>>,
    /// Receives each feature a successful write used, for the experience program; `None` when
    /// the program is off, so nothing is classified.
    pub used: Option<used::Used>,
    /// Receives the answer to each save, for the experience program; `None` when the program is
    /// off.
    pub changes: Option<measure::Changes>,
    /// Reads Zeabur Catalog's API; `None` reads it over HTTPS at `settings.catalog_url`.
    pub catalog: Option<Arc<dyn cluster::catalog::Fetch>>,
    /// The person's own terminal, where the API runs on their computer (see [`own_terminal`]).
    pub own_terminal: Option<own_terminal::OwnTerminal>,
}

impl Options {
    /// For the CLI and Desktop running on the person's computer.
    #[must_use]
    pub fn local() -> Self {
        Self {
            reach: zeabur_http::Reach::Any,
            ..Self::default()
        }
    }
}

impl Default for Options {
    fn default() -> Self {
        Self {
            settings: Settings::default(),
            clock: zeabur_kube::k8s_openapi::jiff::Timestamp::now,
            plan_key: sealing::PlanKey::random().ok().map(Arc::new),
            terminal_idle: pods::exec::IDLE,
            resolver: Arc::new(resolve::System),
            sign_in: Arc::new(account::Fixed(None)),
            store_http: None,
            images: None,
            reach: zeabur_http::Reach::Public(Arc::default()),
            sites: None,
            service_account: None,
            used: None,
            changes: None,
            catalog: None,
            own_terminal: None,
        }
    }
}

impl std::fmt::Debug for Options {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Options").finish_non_exhaustive()
    }
}

/// The API, for `access`; mount it next to the web interface.
///
/// Every answer carries `Cache-Control: no-store` (see the `cache` module).
pub fn router(access: Arc<dyn ClusterAccess>) -> Router {
    router_with(access, Options::default())
}

/// [`router`] with `options`.
pub fn router_with(access: Arc<dyn ClusterAccess>, options: Options) -> Router {
    let Options {
        settings,
        clock,
        plan_key,
        terminal_idle,
        resolver,
        sign_in,
        store_http,
        images,
        reach,
        sites,
        service_account,
        used,
        changes,
        catalog,
        own_terminal,
    } = options;
    let tls = zeabur_http::tls(settings.trusted_ca.as_deref());
    let images = images.unwrap_or_else(|| {
        Arc::new(images::Inspector::connected(
            reach.clone(),
            &tls,
            settings.trusted_ca.clone(),
        ))
    });
    let github = tls
        .as_ref()
        .ok()
        .map(|tls| zeabur_http::Https::new(reach.clone(), tls));
    let sites = sites.or_else(|| {
        let tls = tls.as_ref().ok()?;
        Some(Arc::new(zeabur_http::Sites::new(reach.clone(), tls)))
    });
    let catalog = catalog.map_or_else(
        || {
            tls.as_ref()
                .map(|tls| {
                    let fetch: Arc<dyn cluster::catalog::Fetch> = Arc::new(
                        cluster::catalog::Https(zeabur_http::Https::new(reach.clone(), tls)),
                    );
                    fetch
                })
                .map_err(Clone::clone)
        },
        Ok,
    );
    let own = access::OwnAccess::new(service_account);
    let cache = settings.namespace.clone().map(|ns| (Arc::clone(&own), ns));
    let catalog = Arc::new(cluster::catalog::Catalog::new(
        settings.catalog_url.clone(),
        catalog,
        cache,
        settings.template_fetch,
    ));
    let trusted_ca = settings.trusted_ca.clone();
    let settings = Arc::new(settings);
    let state = AppState {
        project_reads: Arc::default(),
        access,
        catalog,
        component_step: Arc::default(),
        plan_key,
        clock,
        terminal_idle,
        history: history::Reader::new(Arc::clone(&settings), store_http, Arc::clone(&own)),
        settings,
        resolver,
        tools: Arc::new(tools::Sessions::default()),
        sign_in,
        pusher: Arc::new(zeabur_registry::push::Pusher::new(
            reach.clone(),
            &tls,
            trusted_ca.clone(),
        )),
        store: Arc::new(cluster::object_store::Fetcher::new(reach, &tls, trusted_ca)),
        images,
        github,
        sites,
        releases: Arc::new(cluster::upgrade::Releases::default()),
        own,
        used,
        changes,
        own_terminal,
    };
    // The in-cluster server reads the catalog now, so the first request does not wait for it.
    if state.own.client.is_some() && state.settings.namespace.is_some() {
        let state = state.clone();
        tokio::spawn(async move { cluster::catalog::current(&state).await });
    }
    routes()
        .method_not_allowed_fallback(handlers::method_not_allowed)
        .route("/api", axum::routing::any(handlers::not_found))
        .route("/api/{*rest}", axum::routing::any(handlers::not_found))
        .layer(axum::middleware::from_fn(cache::answer_headers))
        .layer(axum::middleware::from_fn(timing::server_timing))
        .layer(handlers::catch_panic())
        .with_state(state)
}

/// The OpenAPI document. A test writes it to `crates/zeabur-api/openapi.yaml`, which is committed;
/// the server does not serve it.
#[must_use]
pub fn openapi() -> utoipa::openapi::OpenApi {
    openapi_router().split_for_parts().1
}

#[cfg(test)]
mod schema_tests {
    use utoipa::openapi::schema::{ObjectBuilder, Type};

    use super::clashes;

    #[test]
    fn two_shapes_under_one_name_clash_and_one_shape_twice_does_not() {
        let text = ObjectBuilder::new().schema_type(Type::String).build();
        let number = ObjectBuilder::new().schema_type(Type::Number).build();
        let found = vec![
            ("a :: get", "Fit".to_owned(), text.clone().into()),
            ("b :: plan", "Fit".to_owned(), number.into()),
            ("a :: get", "Tool".to_owned(), text.clone().into()),
            ("c :: get", "Tool".to_owned(), text.into()),
        ];
        assert_eq!(
            clashes(found),
            ["`Fit` has 2 shapes, reached from a::get and b::plan"]
        );
    }
}
