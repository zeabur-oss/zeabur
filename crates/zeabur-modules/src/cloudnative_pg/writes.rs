//! What Zeabur writes for a CloudNativePG `Cluster`: the Barman Cloud plugin's `ObjectStore`, the
//! `ScheduledBackup`, a `Backup` now, and edits of the cluster's spec.

use std::collections::BTreeMap;

use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use serde::{Deserialize, Serialize};
use zeabur_plan::Change;

use super::crd::{
    Backup, BackupSpec, Compression, Configuration, LocalObjectReference, ObjectStore,
    ObjectStoreSpec, PluginConfiguration, Resources, S3Credentials, ScheduledBackup,
    ScheduledBackupSpec, SecretKeySelector, SidecarConfiguration,
};
use crate::backups::Location;
use crate::changes::{Changes, NoChange, created, write_object};
use crate::database_backups::{
    KeysSecret, Names, Target, current_target, key_changes, own_schedule, paused, region_entry,
    write,
};
use crate::database_restore::{Copy, Start, StoredBackup, database};
use crate::databases::{Database, Store, labelled};
use crate::merge_patch::{Json, Object, SizeEdit, set, spec_of};

/// The Barman Cloud plugin.
pub const PLUGIN: &str = "barman-cloud.cloudnative-pg.io";

/// Snappy is the fastest compression in the plugin's benchmark; gzip takes about 14 times as
/// long. <https://github.com/cloudnative-pg/plugin-barman-cloud/blob/v0.15.1/web/docs/compression.md>
const COMPRESSION: &str = "snappy";

fn quantities(pairs: [(&str, &str); 2]) -> BTreeMap<String, String> {
    pairs
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect()
}

/// Where the backups of the cluster `name` go. `region` names the keys Secret's `REGION`.
///
/// The sidecar in each instance runs the backups and the archive, so its CPU limit keeps a backup
/// from taking the node's CPU.
#[must_use]
pub fn object_store(name: &str, target: &Target, region: bool) -> ObjectStore {
    let names = Names::of(name);
    let key = |key: &str| SecretKeySelector {
        name: names.secret.clone(),
        key: key.to_owned(),
    };
    let Location {
        destination,
        endpoint,
    } = location(name, target);
    let compression = || {
        Some(Compression {
            compression: Some(COMPRESSION.to_owned()),
        })
    };
    ObjectStore::new(
        &names.store,
        ObjectStoreSpec {
            configuration: Configuration {
                destination_path: destination,
                endpoint_url: endpoint,
                s3_credentials: Some(S3Credentials {
                    access_key_id: Some(key("ACCESS_KEY_ID")),
                    secret_access_key: Some(key("ACCESS_SECRET_KEY")),
                    region: region.then(|| key("REGION")),
                }),
                wal: compression(),
                data: compression(),
            },
            retention_policy: Some(format!("{}d", target.keep_days)),
            instance_sidecar_configuration: Some(SidecarConfiguration {
                resources: Some(Resources {
                    requests: quantities([("cpu", "50m"), ("memory", "128Mi")]),
                    limits: quantities([("cpu", "500m"), ("memory", "512Mi")]),
                }),
            }),
        },
    )
}

fn location(name: &str, target: &Target) -> Location {
    Location {
        destination: format!("s3://{}/{}", target.bucket.trim(), target.folder(name)),
        endpoint: Some(target.endpoint.trim().to_owned()),
    }
}

/// The keys of [`location_parameters`], as the `ObjectStore` names them.
const DESTINATION: &str = "destinationPath";
const ENDPOINT: &str = "endpointURL";

/// `location` as the plugin parameters of a `Backup`.
///
/// Neither CloudNativePG nor the plugin records where a backup went [cnpg-plugin-backup], and the
/// `ObjectStore` says only where backups go now. CloudNativePG copies the parameters of a
/// `ScheduledBackup` into each `Backup`.
///
/// [cnpg-plugin-backup]: https://github.com/cloudnative-pg/cloudnative-pg/blob/v1.31.0/pkg/management/postgres/webserver/plugin_backup.go
fn location_parameters(location: &Location) -> BTreeMap<String, String> {
    let endpoint = location.endpoint.clone();
    [
        Some((DESTINATION.to_owned(), location.destination.clone())),
        endpoint.map(|endpoint| (ENDPOINT.to_owned(), endpoint)),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// The location that `plugin` records ([`location_parameters`]).
pub(super) fn recorded_location(plugin: &PluginConfiguration) -> Option<Location> {
    let parameters = plugin.parameters.as_ref()?;
    Some(Location {
        destination: parameters.get(DESTINATION)?.clone(),
        endpoint: parameters.get(ENDPOINT).cloned(),
    })
}

fn plugin(location: Option<&Location>) -> PluginConfiguration {
    PluginConfiguration {
        name: PLUGIN.to_owned(),
        parameters: location.map(location_parameters),
    }
}

/// The schedule of the cluster `name`'s backups, paused when `suspend`.
#[must_use]
pub fn scheduled_backup(name: &str, target: &Target, suspend: bool) -> ScheduledBackup {
    ScheduledBackup::new(
        &Names::of(name).schedule,
        ScheduledBackupSpec {
            schedule: target.time.cron(true),
            cluster: LocalObjectReference {
                name: name.to_owned(),
            },
            suspend: suspend.then_some(true),
            backup_owner_reference: Some("self".to_owned()),
            method: Some("plugin".to_owned()),
            plugin_configuration: Some(plugin(Some(&location(name, target)))),
        },
    )
}

/// One backup of the cluster `cluster` now into `location`, named `name`.
#[must_use]
pub fn backup(cluster: &str, name: &str, location: Option<&Location>) -> Backup {
    Backup::new(
        name,
        BackupSpec {
            cluster: LocalObjectReference {
                name: cluster.to_owned(),
            },
            method: Some("plugin".to_owned()),
            plugin_configuration: Some(plugin(location)),
        },
    )
}

/// The fields of a `Cluster`'s spec Zeabur edits; the others stay as they are.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClusterEdit {
    /// How many instances it runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instances: Option<i64>,
    /// What each instance asks for and may use.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resources: Option<Json>,
    /// Each instance's volume.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storage: Option<SizeEdit>,
    /// The plugins.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plugins: Option<Vec<PluginEdit>>,
    /// The other fields.
    #[serde(flatten)]
    pub rest: Object,
}

/// An entry of `plugins`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginEdit {
    /// The plugin's name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Whether it is on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    /// Whether it archives the write-ahead log.
    #[serde(
        default,
        rename = "isWALArchiver",
        skip_serializing_if = "Option::is_none"
    )]
    pub is_wal_archiver: Option<bool>,
    /// Its settings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parameters: Option<Object>,
    /// The other fields.
    #[serde(flatten)]
    pub rest: Object,
}

/// The cluster archives to `store` through the Barman plugin.
///
/// The plugin entry keeps its other fields. Without `store`, the entry is disabled, not removed:
/// its parameters, such as the archive's server name, are what restoring and turning backups on
/// again read.
pub fn with_plugin(spec: &mut ClusterEdit, store: Option<&str>) {
    let mut plugins = spec.plugins.clone().unwrap_or_default();
    let own = plugins
        .iter()
        .position(|p| p.name.as_deref() == Some(PLUGIN));
    let entry = match (store, own.and_then(|i| plugins.get(i))) {
        (Some(store), own) => {
            let mut entry = own.cloned().unwrap_or_default();
            entry.name = Some(PLUGIN.to_owned());
            if entry.enabled.is_some() {
                entry.enabled = Some(true);
            }
            entry.is_wal_archiver = Some(true);
            entry.parameters.get_or_insert_default().insert(
                "barmanObjectName".to_owned(),
                Json::String(store.to_owned()),
            );
            entry
        }
        (None, Some(own)) => PluginEdit {
            enabled: Some(false),
            ..own.clone()
        },
        (None, None) => return,
    };
    match own.and_then(|i| plugins.get_mut(i)) {
        Some(slot) => *slot = entry,
        None => plugins.push(entry),
    }
    spec.plugins = Some(plugins);
}

/// Where a copy's data comes from: a backup by its ID, or a time to replay the log to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", untagged)]
enum RecoveryTarget {
    #[serde(rename_all = "camelCase")]
    Backup {
        #[serde(rename = "backupID")]
        backup_id: String,
        target_immediate: bool,
    },
    #[serde(rename_all = "camelCase")]
    Time { target_time: String },
}

/// `spec.bootstrap` of a copy.
#[derive(Debug, Serialize)]
struct Bootstrap {
    recovery: Recovery,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Recovery {
    source: String,
    database: String,
    owner: String,
    #[serde(rename = "recoveryTarget")]
    target: RecoveryTarget,
}

/// An entry of `spec.externalClusters`: the original, as its archive.
#[derive(Debug, Serialize)]
struct ExternalCluster {
    name: String,
    plugin: Archive,
}

#[derive(Debug, Serialize)]
struct Archive {
    name: String,
    parameters: ArchiveParameters,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ArchiveParameters {
    #[serde(skip_serializing_if = "Option::is_none")]
    barman_object_name: Option<Json>,
    server_name: Json,
}

/// The spec of a copy of `source` that recovers from `start` through the Barman plugin, without
/// the original's backups.
///
/// It reads the archive under the server name the original writes it with, its own name unless
/// its plugin entry sets another.
///
/// # Errors
///
/// When a field does not serialize.
pub fn restore(
    spec: &mut ClusterEdit,
    source: &Database,
    start: &Start,
) -> Result<(), serde_json::Error> {
    let entry = spec
        .plugins
        .take()
        .unwrap_or_default()
        .into_iter()
        .find(|p| p.name.as_deref() == Some(PLUGIN));
    let mut parameters = entry.and_then(|p| p.parameters).unwrap_or_default();
    let store = source.backups.store.as_ref();
    let app = source.overview.app.as_ref();
    let bootstrap = Bootstrap {
        recovery: Recovery {
            source: source.id.name.clone(),
            database: app
                .and_then(|a| a.database.clone())
                .or_else(|| source.overview.connection.database.clone())
                .unwrap_or_else(|| "app".to_owned()),
            owner: app.map_or_else(|| "app".to_owned(), |a| a.username.clone()),
            target: match start {
                Start::Backup(StoredBackup { from: id, .. }) => RecoveryTarget::Backup {
                    backup_id: id.clone(),
                    target_immediate: true,
                },
                Start::Time(time) => RecoveryTarget::Time {
                    target_time: time.to_string(),
                },
            },
        },
    };
    let archive = ExternalCluster {
        name: source.id.name.clone(),
        plugin: Archive {
            name: PLUGIN.to_owned(),
            parameters: ArchiveParameters {
                barman_object_name: parameters
                    .remove("barmanObjectName")
                    .or_else(|| store.map(|s| Json::String(s.name.clone()))),
                server_name: parameters
                    .remove("serverName")
                    .unwrap_or_else(|| Json::String(source.id.name.clone())),
            },
        },
    };
    set(&mut spec.rest, "bootstrap", &bootstrap)?;
    set(&mut spec.rest, "externalClusters", &[archive])
}

/// The cluster with `members` instances, `resources` when given, and volumes of `storage`.
pub fn reshape(spec: &mut ClusterEdit, members: i64, resources: Option<Json>, storage: &str) {
    spec.instances = Some(members);
    if resources.is_some() {
        spec.resources = resources;
    }
    spec.storage.get_or_insert_default().size = Some(storage.to_owned());
}

/// The keys Secret, the store, the plugin that archives to it, and the schedule.
pub(crate) fn set_up_backups(
    database: &Database,
    target: &Target,
    current: Option<&Target>,
    keys: KeysSecret,
) -> Changes {
    let name = database.id.name.as_str();
    let mut changes = key_changes(database, target, keys)?;
    // The ObjectStore names the region only when the Secret will hold it.
    let region = keys.region_saved || region_entry(database, target, keys).is_some();
    let store = current.map(|c| object_store(name, c, keys.region_saved));
    changes.extend(write(
        database,
        object_store(name, target, region),
        store.as_ref(),
    )?);
    changes.extend(database.edit(|spec| with_plugin(spec, Some(&Names::of(name).store)))?);
    let scheduled = current
        .filter(|_| own_schedule(database).is_some())
        .map(|c| {
            let mut now = scheduled_backup(name, c, paused(database));
            // It may not say where its backups go, so every save writes the whole place.
            now.spec.plugin_configuration = None;
            now
        });
    changes.extend(write(
        database,
        scheduled_backup(name, target, false),
        scheduled.as_ref(),
    )?);
    Ok(changes)
}

/// The plugin disabled and the schedule paused.
pub(crate) fn stop_backups(database: &Database) -> Changes {
    let mut changes = Vec::from_iter(database.edit(|spec| with_plugin(spec, None))?);
    if own_schedule(database).is_some() {
        let current = current_target(database);
        let schedule = |suspend| scheduled_backup(&database.id.name, &current, suspend);
        changes.extend(write_object(
            &schedule(true),
            Some(&schedule(paused(database))),
        )?);
    }
    Ok(changes)
}

/// A `Backup` named `name`, to where the backups of `database` go.
pub(crate) fn back_up_now(database: &Database, name: &str) -> Result<Change, NoChange> {
    let store = database.backups.store.as_ref();
    let backup = backup(
        &database.id.name,
        name,
        store.and_then(Store::location).as_ref(),
    );
    created(&labelled(backup, &database.id.name), "Backup")
}

/// The copy, which recovers from the backups of `source`.
pub(crate) fn restored(
    source: &Database,
    _namespace: &str,
    _name: &str,
    metadata: ObjectMeta,
    start: &Start,
) -> Result<Copy, serde_json::Error> {
    let mut spec = spec_of(&source.object)?;
    restore(&mut spec, source, start)?;
    Ok(Copy {
        objects: vec![database(source, metadata, &spec)?],
        ..Copy::default()
    })
}

#[cfg(test)]
mod tests {
    use serde_json::{from_value, json, to_value};

    use super::*;
    use crate::database_backups::DEFAULT_TIME;

    fn target() -> Target {
        Target {
            endpoint: "http://s3.test:8333".to_owned(),
            bucket: "backups".to_owned(),
            path: "/shop/".to_owned(),
            region: "garage".to_owned(),
            access_key: "id".to_owned(),
            secret_key: "secret".to_owned(),
            destination: None,
            time: DEFAULT_TIME,
            keep_days: 7,
        }
    }

    #[test]
    fn the_store_names_the_keys_and_compresses_with_snappy() {
        let store = to_value(object_store("pg", &target(), true)).unwrap();
        assert_eq!(store["metadata"]["name"], "pg-backups");
        let spec = &store["spec"];
        assert_eq!(spec["retentionPolicy"], "7d");
        assert_eq!(
            spec["configuration"]["destinationPath"],
            "s3://backups/shop"
        );
        assert_eq!(
            spec["configuration"]["s3Credentials"]["region"],
            json!({"name": "pg-backups-s3", "key": "REGION"})
        );
        assert_eq!(spec["configuration"]["wal"]["compression"], "snappy");
        assert_eq!(spec["configuration"]["data"]["compression"], "snappy");
        let resources = &spec["instanceSidecarConfiguration"]["resources"];
        assert_eq!(resources["limits"]["cpu"], "500m");
        assert!(resources["requests"]["memory"].is_string());
    }

    #[test]
    fn the_schedule_and_a_backup_go_through_the_plugin() {
        let schedule = to_value(scheduled_backup("pg", &target(), false)).unwrap();
        assert_eq!(schedule["spec"]["schedule"], "0 0 3 * * *");
        assert_eq!(schedule["spec"]["method"], "plugin");
        assert!(schedule["spec"].get("suspend").is_none());
        let parameters = schedule["spec"]["pluginConfiguration"]["parameters"].clone();
        assert_eq!(
            parameters["destinationPath"],
            to_value(object_store("pg", &target(), false)).unwrap()["spec"]["configuration"]["destinationPath"]
        );
        let now = to_value(backup(
            "pg",
            "pg-20261022-080910",
            Some(&location("pg", &target())),
        ))
        .unwrap();
        assert_eq!(
            now,
            json!({
                "apiVersion": "postgresql.cnpg.io/v1",
                "kind": "Backup",
                "metadata": {"name": "pg-20261022-080910"},
                "spec": {
                    "cluster": {"name": "pg"},
                    "method": "plugin",
                    "pluginConfiguration": {"name": PLUGIN, "parameters": parameters},
                },
            })
        );
    }

    fn plugins(spec: &ClusterEdit) -> Json {
        to_value(&spec.plugins).unwrap()
    }

    #[test]
    fn backups_add_the_plugin_after_the_others() {
        let mut spec: ClusterEdit =
            from_value(json!({"instances": 1, "plugins": [{"name": "other"}]})).unwrap();
        with_plugin(&mut spec, Some("pg-backups"));
        assert_eq!(
            plugins(&spec),
            json!([
                {"name": "other"},
                {"name": PLUGIN, "isWALArchiver": true, "parameters": {"barmanObjectName": "pg-backups"}},
            ])
        );
        let mut null: ClusterEdit = from_value(json!({"plugins": null})).unwrap();
        with_plugin(&mut null, Some("pg-backups"));
        assert_eq!(plugins(&null)[0]["name"], PLUGIN);
    }

    #[test]
    fn turning_off_and_on_keeps_the_archive_server_name() {
        let entry = json!({
            "name": PLUGIN,
            "isWALArchiver": true,
            "parameters": {"barmanObjectName": "db-backups", "serverName": "db-v2"},
        });
        let mut spec: ClusterEdit = from_value(json!({"plugins": [entry]})).unwrap();
        with_plugin(&mut spec, None);
        let mut off = entry.clone();
        off["enabled"] = json!(false);
        assert_eq!(plugins(&spec), json!([off]));
        with_plugin(&mut spec, Some("db-backups"));
        let mut on = entry;
        on["enabled"] = json!(true);
        assert_eq!(plugins(&spec), json!([on]));
    }

    #[test]
    fn turning_off_without_the_plugin_changes_nothing() {
        let mut spec = ClusterEdit::default();
        with_plugin(&mut spec, None);
        assert_eq!(spec, ClusterEdit::default());
    }
}
