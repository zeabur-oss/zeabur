//! Which features a successful write used, for the experience program
//! (docs/reference/telemetry.mdx). The server reads only the kinds of what a plan creates, never
//! a name, and hands each feature to [`Used`].

use std::sync::Arc;

use serde::Deserialize;
use zeabur_kube::Cluster;
use zeabur_model::ImagePolicy;
use zeabur_modules::databases::{DatabaseProvider, Engine};
use zeabur_modules::{k8up, seaweedfs};
use zeabur_plan::compose::{ComposeChange, convert};
use zeabur_plan::{BuildSource, Change, Update, created_object};
use zeabur_telemetry::{
    AccessLimit, DatabaseKind, DomainKind, Feature, RestoreKind, Source, UpdatePolicy,
};

use crate::handlers::AppState;
use crate::projects::compose::template_of;
use crate::projects::templates::{PAGE_SERVER_TEMPLATE, object_storage};
use crate::settings::{Settings, domains};

/// What receives a feature after the call that used it succeeded; it decides whether to send.
pub type Used = Arc<dyn Fn(Feature) + Send + Sync>;

/// Hands `feature` to the program; nothing when the program is off.
pub(crate) fn tell(state: &AppState, feature: Feature) {
    if let Some(used) = &state.used {
        used(feature);
    }
}

/// The kind of database a created object of `api_version` and `kind` is, if Zeabur makes such
/// databases.
fn database_kind(api_version: &str, kind: &str) -> Option<DatabaseKind> {
    let seaweed = &seaweedfs::SEAWEEDS;
    if api_version.split('/').next() == Some(seaweed.group) && kind == seaweed.kind {
        return Some(DatabaseKind::ObjectStorage);
    }
    let provider = DatabaseProvider::of(api_version, kind).filter(|p| !p.unmanaged)?;
    Some(match provider.engine {
        Engine::Postgresql => DatabaseKind::Postgresql,
        Engine::Mongodb => DatabaseKind::Mongodb,
        Engine::Mysql => DatabaseKind::Mysql,
        Engine::Mariadb => DatabaseKind::Mariadb,
        Engine::Dragonfly => DatabaseKind::Dragonfly,
    })
}

/// What the changes of an applied plan used, and the host names they add.
#[derive(Debug, Default)]
struct Found {
    features: Vec<Feature>,
    hosts: Vec<String>,
}

impl Found {
    fn feature(&mut self, feature: Feature) {
        if !self.features.contains(&feature) {
            self.features.push(feature);
        }
    }
}

/// The features of a [`Change::Compose`]: its images, and the template of each service an
/// operator makes.
fn composed(compose: &ComposeChange, templates: &zeabur_catalog::Catalog, found: &mut Found) {
    found.hosts.extend(compose.published.values().cloned());
    let Ok(conversion) = convert(&compose.file(), "") else {
        return;
    };
    for service in conversion.services {
        if !compose.managed.contains(&service.name) {
            if service.image.is_some() {
                found.feature(Feature::ServiceCreated(Source::Image));
            }
        } else if let Some(id) = service
            .counterpart
            .and_then(|c| templates.id(template_of(c)))
        {
            found.feature(Feature::ServiceCreated(Source::Template(id.to_owned())));
        }
    }
}

fn read(changes: &[Change], templates: &zeabur_catalog::Catalog) -> Found {
    let mut found = Found::default();
    let mut workloads = 0;
    let mut builds = 0;
    for change in changes {
        if let Change::Template(template) = change {
            if let Some(id) = templates.id(&template.template) {
                found.feature(Feature::ServiceCreated(Source::Template(id.to_owned())));
            }
            found.hosts.extend(template.domain.clone());
        } else if let Change::PageServer(_) = change {
            if let Some(id) = templates.id(PAGE_SERVER_TEMPLATE) {
                found.feature(Feature::ServiceCreated(Source::Template(id.to_owned())));
            }
        } else if let Change::CreateObjectStorage(_) = change {
            if let Some(id) = templates.id(object_storage::TEMPLATE) {
                found.feature(Feature::ServiceCreated(Source::Template(id.to_owned())));
            }
        } else if let Change::Compose(compose) = change {
            composed(compose, templates, &mut found);
        } else if let Change::CreateBuiltService(service) = change {
            found.feature(Feature::ServiceCreated(match service.build.source {
                BuildSource::Upload { .. } => Source::Upload,
                BuildSource::Git { .. } => Source::Git,
            }));
            found.hosts.extend(service.host.clone());
        } else if let Change::SetBuild(set) = change {
            found.feature(Feature::BuildSourceSet(match set.build.source {
                BuildSource::Upload { .. } => Source::Upload,
                BuildSource::Git { .. } => Source::Git,
            }));
        } else if let Change::CreateImageService(image) = change {
            found.feature(Feature::ServiceCreated(Source::Image));
            found.hosts.extend(image.host.clone());
        } else if let Change::AddDomain(add) = change {
            found.hosts.push(add.hostname.clone());
        } else if let Some(feature) = turned_on(change) {
            found.feature(feature);
        } else if let Some(Ok(object)) = created_object(change) {
            created(
                &Created::deserialize(&object).unwrap_or_default(),
                &mut found,
                &mut workloads,
                &mut builds,
            );
        }
    }
    // Each built service has one Build and one workload; a workload more is an image service.
    if workloads > builds {
        found.feature(Feature::ServiceCreated(Source::Image));
    }
    found
}

/// The feature a change that turns something on or acts on a workload uses.
fn turned_on(change: &Change) -> Option<Feature> {
    if let Change::PublicPort(port) = change {
        (!port.remove).then_some(Feature::PublicPortOpened)
    } else if let Change::IpAllow(allow) = change {
        allow
            .enabled
            .then_some(Feature::AccessLimited(AccessLimit::IpAllow))
    } else if let Change::BasicAuth(auth) = change {
        auth.user
            .is_some()
            .then_some(Feature::AccessLimited(AccessLimit::BasicAuth))
    } else if let Change::Maintenance(page) = change {
        page.enabled
            .then_some(Feature::AccessLimited(AccessLimit::Maintenance))
    } else if let Change::AutoUpdate {
        update: Update::Image { policy, .. },
        ..
    } = change
    {
        Some(Feature::AutoUpdateEnabled(update_policy(*policy)))
    } else if let Change::ScheduleTask { .. } = change {
        Some(Feature::CronJobCreated)
    } else if let Change::Rollback { .. } = change {
        Some(Feature::RollbackUsed)
    } else {
        None
    }
}

/// The fields of a created object that [`created`] reads.
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Created {
    #[serde(default)]
    api_version: String,
    #[serde(default)]
    kind: String,
    #[serde(default)]
    spec: CreatedSpec,
}

#[derive(Default, Deserialize)]
struct CreatedSpec {
    source: Option<CreatedSource>,
    #[serde(default)]
    rules: Vec<CreatedRule>,
    #[serde(default)]
    hostnames: Vec<String>,
}

#[derive(Deserialize)]
struct CreatedSource {
    #[serde(rename = "type")]
    kind: Option<String>,
}

#[derive(Deserialize)]
struct CreatedRule {
    host: Option<String>,
}

/// What one created object shows: a database, a volume restore, a build, a workload, or host
/// names.
fn created(object: &Created, found: &mut Found, workloads: &mut usize, builds: &mut usize) {
    let kind = object.kind.as_str();
    let group = object.api_version.split('/').next().unwrap_or_default();
    if let Some(database) = database_kind(&object.api_version, kind) {
        found.feature(Feature::DatabaseCreated(database));
    }
    if group == k8up::RESTORES.group && kind == k8up::RESTORES.kind {
        found.feature(Feature::DataRestored(RestoreKind::Volume));
    }
    match (group, kind) {
        ("apps", "Deployment" | "StatefulSet") => *workloads += 1,
        (zeabur_plan::builds::BUILDER_GROUP, "Build") => {
            *builds += 1;
            let archive = object
                .spec
                .source
                .as_ref()
                .is_some_and(|source| source.kind.as_deref() == Some("archive"));
            found.feature(Feature::ServiceCreated(if archive {
                Source::Upload
            } else {
                Source::Git
            }));
        }
        ("networking.k8s.io", "Ingress") => {
            found.hosts.extend(
                object
                    .spec
                    .rules
                    .iter()
                    .filter_map(|rule| rule.host.clone()),
            );
        }
        ("gateway.networking.k8s.io", "HTTPRoute") => {
            found.hosts.extend(object.spec.hostnames.iter().cloned());
        }
        _ => {}
    }
}

const fn update_policy(policy: ImagePolicy) -> UpdatePolicy {
    match policy {
        ImagePolicy::SameTag => UpdatePolicy::SameTag,
        ImagePolicy::Patch => UpdatePolicy::Patch,
        ImagePolicy::Minor => UpdatePolicy::Minor,
        ImagePolicy::Major => UpdatePolicy::Major,
    }
}

fn is_under(host: &str, suffix: &str) -> bool {
    host.strip_suffix(suffix)
        .is_some_and(|front| front.ends_with('.'))
}

/// The kinds of domain `hosts` are, each once: under one of the offered `suffixes` is generated.
fn domain_kinds(hosts: &[String], suffixes: &[String]) -> Vec<DomainKind> {
    let mut kinds: Vec<DomainKind> = Vec::new();
    for host in hosts {
        let host = host.to_ascii_lowercase();
        let mut kind = DomainKind::Custom;
        for suffix in suffixes {
            if is_under(&host, suffix) {
                kind = DomainKind::Generated;
            }
        }
        if !kinds.contains(&kind) {
            kinds.push(kind);
        }
    }
    kinds
}

/// Hands `used` each feature the applied `changes` used.
pub(crate) async fn report(
    used: &Used,
    cluster: &dyn Cluster,
    settings: &Settings,
    templates: &zeabur_catalog::Catalog,
    changes: &[Change],
) {
    let found = read(changes, templates);
    for feature in found.features {
        used(feature);
    }
    if found.hosts.is_empty() {
        return;
    }
    let (suffixes, ..) = domains::effective(cluster, settings).await;
    for kind in domain_kinds(&found.hosts, &suffixes) {
        used(Feature::DomainAdded(kind));
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn changes(value: Value) -> Vec<Change> {
        serde_json::from_value(value).unwrap()
    }

    fn found(changes: &[Change]) -> Found {
        let snapshot = zeabur_catalog::api::fixture().unwrap();
        read(changes, &zeabur_catalog::Catalog::new(&snapshot).0)
    }

    fn features(value: Value) -> Vec<Feature> {
        found(&changes(value)).features
    }

    fn deployment() -> Value {
        json!({"op": "create", "object": {"apiVersion": "apps/v1", "kind": "Deployment",
            "metadata": {"name": "api"}}})
    }

    fn build() -> Value {
        json!({"op": "create", "object": {"apiVersion": "builder.zeabur.com/v1alpha1",
            "kind": "Build", "metadata": {"name": "site"},
            "spec": {"source": {"type": "git", "git": {"url": "https://github.com/acme/site.git"}}}}})
    }

    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(|v| (*v).to_owned()).collect()
    }

    #[test]
    fn an_image_service_is_found_once() {
        assert_eq!(
            features(json!([deployment(), deployment()])),
            [Feature::ServiceCreated(Source::Image)]
        );
    }

    #[test]
    fn a_service_built_from_git_is_not_also_an_image_service() {
        assert_eq!(
            features(json!([build(), deployment()])),
            [Feature::ServiceCreated(Source::Git)]
        );
    }

    #[test]
    fn a_git_service_and_an_image_service_are_both_found() {
        assert_eq!(
            features(json!([build(), deployment(), deployment()])),
            [
                Feature::ServiceCreated(Source::Git),
                Feature::ServiceCreated(Source::Image)
            ]
        );
    }

    #[test]
    fn an_upload_service_brings_its_hostname() {
        let found = found(&changes(json!([
            {"op": "createBuiltService", "name": "site", "port": 8080, "host": "site.example.com",
             "build": {"source": {"type": "upload", "request": "r1"}, "method": "railpack"}},
        ])));
        assert_eq!(found.features, [Feature::ServiceCreated(Source::Upload)]);
        assert_eq!(found.hosts, ["site.example.com"]);
    }

    #[test]
    fn a_running_service_given_git_or_a_folder_is_found_by_its_source() {
        let set = |source: Value| {
            json!({"op": "setBuild", "workload": {"kind": "Deployment", "name": "web"},
                "build": {"source": source, "method": "railpack"}})
        };
        let git = json!({"type": "git", "url": "https://github.com/acme/site.git",
            "access": {"type": "public"}});
        let folder = json!({"type": "upload", "request": "r1"});
        assert_eq!(
            features(json!([set(git)])),
            [Feature::BuildSourceSet(Source::Git)]
        );
        assert_eq!(
            features(json!([set(folder)])),
            [Feature::BuildSourceSet(Source::Upload)]
        );
    }

    #[test]
    fn a_template_is_found_by_its_catalog_id_with_its_domain() {
        let found = found(&changes(json!([
            {"op": "template", "template": "miniflux", "revision": "r", "domain": "rss.example.com"},
        ])));
        assert_eq!(
            found.features,
            [Feature::ServiceCreated(Source::Template(
                "miniflux".to_owned()
            ))]
        );
        assert_eq!(found.hosts, ["rss.example.com"]);
    }

    #[test]
    fn a_compose_file_is_found_by_what_makes_each_service() {
        let found = found(&changes(json!([{"op": "compose",
            "yaml": "services:\n  db: {image: 'postgres:17'}\n  web: {image: 'web:1', ports: ['80']}\n",
            "managed": ["db"], "published": {"web": "web.example.com"}}])));
        assert_eq!(
            found.features,
            [
                Feature::ServiceCreated(Source::Template("postgresql".to_owned())),
                Feature::ServiceCreated(Source::Image),
            ]
        );
        assert_eq!(found.hosts, ["web.example.com"]);
    }

    #[test]
    fn a_page_server_is_found_as_its_template() {
        assert_eq!(
            features(json!([{"op": "pageServer", "maintenance": "<p>Back soon</p>"}])),
            [Feature::ServiceCreated(Source::Template(
                "error-pages".to_owned()
            ))]
        );
    }

    #[test]
    fn a_database_is_found_by_its_kind() {
        let created = json!([{"op": "create", "object": {
            "apiVersion": "postgresql.cnpg.io/v1", "kind": "Cluster",
            "metadata": {"name": "db"}}}]);
        assert_eq!(
            features(created),
            [Feature::DatabaseCreated(DatabaseKind::Postgresql)]
        );
    }

    #[test]
    fn a_write_that_creates_no_service_finds_nothing() {
        let scale = json!([{"op": "scale",
            "workload": {"kind": "Deployment", "name": "web"}, "replicas": 2}]);
        let found = found(&changes(scale));
        assert_eq!(found.features, Vec::<Feature>::new());
        assert_eq!(found.hosts, Vec::<String>::new());
    }

    #[test]
    fn a_domain_under_an_offered_suffix_is_generated_and_any_other_is_custom() {
        let suffixes = strings(&["apps.example.com"]);
        assert_eq!(
            domain_kinds(&strings(&["web-shop.apps.example.com"]), &suffixes),
            [DomainKind::Generated]
        );
        assert_eq!(
            domain_kinds(&strings(&["notapps.example.com"]), &suffixes),
            [DomainKind::Custom]
        );
    }

    #[test]
    fn each_kind_of_domain_is_found_once() {
        let hosts = strings(&["a.apps.example.com", "b.apps.example.com", "a.org", "b.org"]);
        assert_eq!(
            domain_kinds(&hosts, &strings(&["apps.example.com"])),
            [DomainKind::Generated, DomainKind::Custom]
        );
    }

    fn web() -> Value {
        json!({"kind": "Deployment", "name": "web"})
    }

    fn route() -> Value {
        json!({"kind": "Ingress", "name": "web"})
    }

    #[test]
    fn opening_a_port_is_found_and_closing_one_is_not() {
        let port = |remove| {
            json!([{"op": "publicPort", "workload": web(), "service": "web", "port": 25565,
                    "remove": remove}])
        };
        assert_eq!(features(port(false)), [Feature::PublicPortOpened]);
        assert_eq!(features(port(true)), Vec::<Feature>::new());
    }

    #[test]
    fn each_limit_turned_on_is_found_by_its_kind_and_one_turned_off_is_not() {
        let on = json!([
            {"op": "ipAllow", "route": route(), "enabled": true, "cidrs": ["10.0.0.0/8"]},
            {"op": "basicAuth", "route": route(),
             "user": {"username": "ada", "password": "correct horse"}},
            {"op": "maintenance", "route": route(), "hostname": "web.example.com", "enabled": true},
        ]);
        assert_eq!(
            features(on),
            [
                Feature::AccessLimited(AccessLimit::IpAllow),
                Feature::AccessLimited(AccessLimit::BasicAuth),
                Feature::AccessLimited(AccessLimit::Maintenance),
            ]
        );
        let off = json!([
            {"op": "ipAllow", "route": route(), "enabled": false},
            {"op": "basicAuth", "route": route()},
            {"op": "maintenance", "route": route(), "hostname": "web.example.com", "enabled": false},
        ]);
        assert_eq!(features(off), Vec::<Feature>::new());
    }

    #[test]
    fn automatic_image_updates_are_found_by_policy_and_other_updates_are_not() {
        let update =
            |update: Value| json!([{"op": "autoUpdate", "workload": web(), "update": update}]);
        assert_eq!(
            features(update(json!({"type": "image", "policy": "sameTag"}))),
            [Feature::AutoUpdateEnabled(UpdatePolicy::SameTag)]
        );
        assert_eq!(
            features(update(json!({"type": "image", "policy": "minor"}))),
            [Feature::AutoUpdateEnabled(UpdatePolicy::Minor)]
        );
        assert_eq!(
            features(update(json!({"type": "off"}))),
            Vec::<Feature>::new()
        );
    }

    #[test]
    fn a_scheduled_task_and_a_rollback_are_found() {
        assert_eq!(
            features(
                json!([{"op": "scheduleTask", "from": web(), "name": "nightly",
                             "schedule": "0 3 * * *", "command": "./cleanup"}])
            ),
            [Feature::CronJobCreated]
        );
        assert_eq!(
            features(json!([{"op": "rollback", "workload": web(), "revision": 2}])),
            [Feature::RollbackUsed]
        );
    }

    #[test]
    fn a_volume_restore_is_found() {
        let restore = json!([{"op": "create", "object": {"apiVersion": "k8up.io/v1",
            "kind": "Restore", "metadata": {"name": "data-restore"}}}]);
        assert_eq!(
            features(restore),
            [Feature::DataRestored(RestoreKind::Volume)]
        );
    }
}
