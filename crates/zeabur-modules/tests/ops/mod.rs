//! The operations of the `modules` fixture area, each with its parameter type.

use std::collections::BTreeMap;

use k8s_openapi::api::core::v1::PersistentVolume;
use k8s_openapi::jiff::Timestamp;
use serde::Deserialize;
use serde_json::{Value, from_value, json, to_value};
use zeabur_graph::{ObjectKey, OwnerGraph, Snapshot};
use zeabur_kube::DynamicObject;
use zeabur_modules::changes::NoChange;
use zeabur_modules::database_backups::{KeysSecret, Target, Time, current_target};
use zeabur_modules::database_restore::{Point, Start, StoredBackup, copy};
use zeabur_modules::database_standing::standing;
use zeabur_modules::databases::{Database, DatabaseProvider, Engine, Objects, PROVIDERS, Shape};
use zeabur_modules::{backups, cloudnative_pg, k8up, longhorn, network_policy, velero};
use zeabur_test_support::fixtures::{Fixture, FixtureOp, run_op};

/// Runs a case through the operation it names.
///
/// # Errors
///
/// When the operation is unknown, its parameters do not fit, or the input does not.
pub(crate) fn run(fixture: &Fixture) -> Result<Value, String> {
    match fixture.case.operation.as_str() {
        NetworkReachability::NAME => run_op::<NetworkReachability>(fixture),
        NetworkGaps::NAME => run_op::<NetworkGaps>(fixture),
        Backups::NAME => run_op::<Backups>(fixture),
        BackupGaps::NAME => run_op::<BackupGaps>(fixture),
        LonghornGaps::NAME => run_op::<LonghornGaps>(fixture),
        DatabaseChanges::NAME => run_op::<DatabaseChanges>(fixture),
        other => Err(format!("{}: no runner for operation {other}", fixture.name)),
    }
}

fn wire<T: serde::Serialize>(value: T) -> Result<Value, String> {
    to_value(value).map_err(|e| e.to_string())
}

/// The input objects of a kind whose `apiVersion` is in `api_group`.
fn objects<K: serde::de::DeserializeOwned>(
    input: &[Value],
    kind: &str,
    api_group: &str,
) -> Result<Vec<K>, String> {
    let mut found = Vec::new();
    for object in input {
        let version = object["apiVersion"].as_str().unwrap_or_default();
        if object["kind"] == kind && version.starts_with(api_group) {
            found.push(from_value(object.clone()).map_err(|e| e.to_string())?);
        }
    }
    Ok(found)
}

fn of_kind<'a>(input: &'a [Value], kind: &'a str) -> impl Iterator<Item = &'a Value> + 'a {
    input.iter().filter(move |object| object["kind"] == kind)
}

/// A string map such as labels; absent is empty.
fn strings(value: Option<&Value>) -> Result<BTreeMap<String, String>, String> {
    match value {
        None | Some(Value::Null) => Ok(BTreeMap::new()),
        Some(map) => from_value(map.clone()).map_err(|e| e.to_string()),
    }
}

fn name(object: &Value) -> Result<String, String> {
    let name = object.pointer("/metadata/name").and_then(Value::as_str);
    name.map(str::to_owned)
        .ok_or_else(|| "an object without a name".to_owned())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NetworkParams {
    namespace: String,
    /// Caller and callee, by Deployment name.
    connections: Vec<(String, String)>,
}

fn reach(
    input: &[Value],
    params: &NetworkParams,
) -> Result<(Vec<network_policy::Workload>, network_policy::Reachability), String> {
    let namespace = &params.namespace;
    let id = |name: &str| format!("projects/{namespace}/services/deployment/{name}");
    let mut workloads = Vec::new();
    for deployment in of_kind(input, "Deployment") {
        workloads.push(network_policy::Workload {
            id: id(&name(deployment)?),
            labels: strings(deployment.pointer("/spec/template/metadata/labels"))?,
            ..network_policy::Workload::default()
        });
    }
    let mut connections = Vec::new();
    for (from, to) in &params.connections {
        connections.push((id(from), id(to)));
    }
    let policies = objects(input, "NetworkPolicy", "networking.k8s.io")?;
    let reach = network_policy::reachability(network_policy::Input {
        namespace,
        workloads: &workloads,
        policies: &policies,
        connections: &connections,
        namespaces: &[],
    });
    Ok((workloads, reach))
}

struct NetworkReachability;

impl FixtureOp for NetworkReachability {
    const NAME: &'static str = "modules.networkReachability";
    type Params = NetworkParams;

    fn run(input: &[Value], params: Self::Params) -> Result<Value, String> {
        let (_, reach) = reach(input, &params)?;
        wire(reach)
    }
}

struct NetworkGaps;

impl FixtureOp for NetworkGaps {
    const NAME: &'static str = "modules.networkGaps";
    type Params = NetworkParams;

    fn run(input: &[Value], params: Self::Params) -> Result<Value, String> {
        let (workloads, reach) = reach(input, &params)?;
        wire(network_policy::gaps(&reach, &workloads))
    }
}

/// The claims that are not a database's, as `zeabur-api` passes them to [`backups::targets`].
fn volumes(input: &[Value]) -> Result<Vec<String>, String> {
    let mut snapshot = Snapshot::default();
    for object in of_kind(input, "PersistentVolumeClaim").chain(of_kind(input, "StatefulSet")) {
        snapshot.insert(object.clone()).map_err(|e| e.to_string())?;
    }
    let graph = OwnerGraph::new(&snapshot);
    Ok(snapshot
        .persistent_volume_claims
        .iter()
        .filter(|claim| graph.database(&ObjectKey::of(*claim)).is_none())
        .filter_map(|claim| claim.metadata.name.clone())
        .collect())
}

fn coverage(input: &[Value], namespace: &str) -> Result<Vec<backups::Coverage>, String> {
    let mut claims = Vec::new();
    for claim in of_kind(input, "PersistentVolumeClaim") {
        claims.push(k8up::Volume {
            name: name(claim)?,
            labels: strings(claim.pointer("/metadata/labels"))?,
            annotations: strings(claim.pointer("/metadata/annotations"))?,
            created_at: None,
        });
    }
    let names: Vec<String> = claims.iter().map(|claim| claim.name.clone()).collect();
    let scheduled = objects(input, "ScheduledBackup", "postgresql.cnpg.io")?;
    let runs = objects(input, "Backup", "postgresql.cnpg.io")?;
    let mut with = Objects::default();
    with.insert(cloudnative_pg::SCHEDULED_BACKUPS, scheduled);
    with.insert(cloudnative_pg::BACKUPS, runs);
    let provider = DatabaseProvider::managed(Engine::Postgresql).ok_or("no provider")?;
    let databases = objects(input, "Cluster", "postgresql.cnpg.io")?
        .iter()
        .map(|cluster| read(provider, namespace, cluster, &with))
        .collect::<Result<Vec<_>, _>>()?;
    let findings = [
        k8up::findings(
            namespace,
            &objects(input, "Schedule", "k8up.io")?,
            &objects(input, "Backup", "k8up.io")?,
            &claims,
        ),
        velero::findings(
            namespace,
            &objects(input, "Schedule", "velero.io")?,
            &objects(input, "Backup", "velero.io")?,
            &names,
        ),
    ];
    let mut coverage = backups::coverage(&backups::targets(namespace, &volumes(input)?), &findings);
    coverage.extend(databases.into_iter().map(|database| {
        let standing = standing(&database, None, Timestamp::UNIX_EPOCH);
        backups::Coverage::of_database(database, standing)
    }));
    coverage.sort_by(|a, b| a.target.cmp(&b.target));
    Ok(coverage)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BackupsParams {
    namespace: String,
}

struct Backups;

impl FixtureOp for Backups {
    const NAME: &'static str = "modules.backups";
    type Params = BackupsParams;

    fn run(input: &[Value], params: Self::Params) -> Result<Value, String> {
        wire(coverage(input, &params.namespace)?)
    }
}

/// Which backup components the cluster runs.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InstalledParam {
    k8up: bool,
    velero: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BackupGapsParams {
    namespace: String,
    installed: InstalledParam,
}

struct BackupGaps;

impl FixtureOp for BackupGaps {
    const NAME: &'static str = "modules.backupGaps";
    type Params = BackupGapsParams;

    fn run(input: &[Value], params: Self::Params) -> Result<Value, String> {
        let installed = backups::Installed {
            k8up: params.installed.k8up,
            velero: params.installed.velero,
        };
        wire(backups::gaps(
            &coverage(input, &params.namespace)?,
            installed,
            |_| None,
        ))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LonghornGapsParams {
    namespace: String,
}

struct LonghornGaps;

impl FixtureOp for LonghornGaps {
    const NAME: &'static str = "modules.longhornGaps";
    type Params = LonghornGapsParams;

    fn run(input: &[Value], params: Self::Params) -> Result<Value, String> {
        let volumes = longhorn::volumes(
            &objects::<DynamicObject>(input, "Volume", "longhorn.io")?,
            &objects::<DynamicObject>(input, "Replica", "longhorn.io")?,
        );
        let persistent_volumes = objects::<PersistentVolume>(input, "PersistentVolume", "v1")?;
        let mut snapshot = Snapshot {
            namespace: params.namespace.clone(),
            ..Snapshot::default()
        };
        for kind in ["Deployment", "StatefulSet", "PersistentVolumeClaim"] {
            for object in of_kind(input, kind) {
                snapshot.insert(object.clone()).map_err(|e| e.to_string())?;
            }
        }
        let project = zeabur_graph::project(&snapshot);
        let mut claims = Vec::new();
        for claim in &snapshot.persistent_volume_claims {
            let name = claim.metadata.name.clone().unwrap_or_default();
            let bound = claim.spec.as_ref().and_then(|s| s.volume_name.as_deref());
            let Some(volume) = persistent_volumes
                .iter()
                .find(|pv| bound.is_some() && pv.metadata.name.as_deref() == bound)
                .and_then(|pv| longhorn::of_persistent_volume(pv, &volumes))
            else {
                continue;
            };
            claims.push(longhorn::ClaimVolume {
                owners: longhorn::claim_owners(&project, &name),
                claim: name,
                volume: volume.clone(),
            });
        }
        wire(longhorn::gaps(&params.namespace, &claims))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct DatabaseChangesParams {
    namespace: String,
    /// Whether the keys Secret has the region.
    #[serde(default)]
    region_saved: bool,
    /// What the backup to restore is called where it is; none for an operator without backups.
    restore_from: Option<String>,
}

/// The first object of `input` as its operator reads it, with the others.
fn database(
    input: &[Value],
    namespace: &str,
) -> Result<(&'static DatabaseProvider, Database), String> {
    let first = input.first().ok_or("no database in the input")?;
    let provider = PROVIDERS
        .iter()
        .find(|p| {
            let version = first["apiVersion"].as_str().unwrap_or_default();
            first["kind"] == p.clusters.kind && version.starts_with(p.clusters.group)
        })
        .ok_or("no provider reads the first object")?;
    let mut with = Objects::default();
    for read in provider.with {
        with.insert(*read, objects(input, read.kind, read.group)?);
    }
    let object = from_value(first.clone()).map_err(|e| e.to_string())?;
    Ok((provider, read(provider, namespace, &object, &with)?))
}

/// The database `object` is, or why it does not read.
fn read(
    provider: &DatabaseProvider,
    namespace: &str,
    object: &DynamicObject,
    with: &Objects,
) -> Result<Database, String> {
    let database = provider.database(namespace, object, with);
    if let Some(error) = database.unread() {
        return Err(error.to_string());
    }
    Ok(database)
}

/// The changes, each edit's YAML as an object, or why there are none.
fn changes(made: Result<impl serde::Serialize, NoChange>) -> Result<Value, String> {
    let mut changes = match made {
        Ok(changes) => wire(changes)?,
        Err(NoChange::Refused(why)) => return Ok(json!({ "refused": why })),
        Err(error @ NoChange::Unwritten { .. }) => return Err(format!("{error:?}")),
    };
    for change in changes.as_array_mut().into_iter().flatten() {
        if let Some(yaml) = change.get_mut("yaml") {
            let text = yaml.as_str().unwrap_or_default();
            *yaml = serde_json::from_str(text).map_err(|e| e.to_string())?;
        }
    }
    Ok(changes)
}

struct DatabaseChanges;

impl FixtureOp for DatabaseChanges {
    const NAME: &'static str = "modules.databaseChanges";
    type Params = DatabaseChangesParams;

    fn run(input: &[Value], params: Self::Params) -> Result<Value, String> {
        let (provider, backed_up) = database(input, &params.namespace)?;
        let mut found = serde_json::Map::new();
        if let Some(backups) = &provider.backups {
            let first = Target {
                endpoint: "https://s3.test".to_owned(),
                bucket: "backups".to_owned(),
                path: String::new(),
                region: String::new(),
                access_key: "id".to_owned(),
                secret_key: "key".to_owned(),
                destination: None,
                time: Time {
                    weekly: false,
                    day: 0,
                    minute: 180,
                },
                keep_days: 7,
            };
            let next = Target {
                path: "/deep/er/".to_owned(),
                region: "eu-west-1".to_owned(),
                time: Time {
                    weekly: true,
                    day: 6,
                    minute: 1439,
                },
                keep_days: 365,
                ..first.clone()
            };
            let keys = |exist, region_saved| KeysSecret {
                exist,
                region_saved,
            };
            let mut bare = input.first().cloned().unwrap_or_default();
            if let Some(spec) = bare.pointer_mut("/spec").and_then(Value::as_object_mut) {
                spec.retain(|field, _| {
                    !["plugins", "backup", "backupPolicyName"].contains(&field.as_str())
                });
            }
            let (_, bare) = database(&[bare], &params.namespace)?;
            let set_up = (backups.set_up)(&bare, &first, None, keys(false, false));
            found.insert("setUp".to_owned(), changes(set_up)?);
            let current = current_target(&backed_up);
            let saved = keys(true, params.region_saved);
            let move_to = (backups.set_up)(&backed_up, &next, Some(&current), saved);
            found.insert("move".to_owned(), changes(move_to)?);
            found.insert("stop".to_owned(), changes((backups.stop)(&backed_up))?);
            if let Some(now) = backups.now {
                let one = now(&backed_up, "once").map(|change| [change]);
                found.insert("now".to_owned(), changes(one)?);
            }
        }
        if let Some(from) = params.restore_from {
            let point = Point {
                name: "nightly".to_owned(),
                taken_at: None,
                start: Start::Backup(StoredBackup {
                    from,
                    place: backups::Location {
                        destination: format!("s3://backups/{}", backed_up.id.name),
                        endpoint: Some("https://s3.test".to_owned()),
                    },
                    recorded: None,
                }),
            };
            let made =
                copy(&backed_up, &params.namespace, "copy", &point).map_err(|e| e.to_string())?;
            let kept: BTreeMap<_, _> = made.kept.into_iter().map(|k| (k.into, k.from)).collect();
            let restore = json!({"objects": made.objects, "kept": kept});
            found.insert("restore".to_owned(), restore);
        }
        if let Some(resize) = provider.resize {
            let limits = BTreeMap::from([
                ("cpu".to_owned(), "2500m".to_owned()),
                ("memory".to_owned(), "3Gi".to_owned()),
            ]);
            let shape = Shape {
                members: 3,
                resources: Some(json!({
                    "requests": {"cpu": "1", "memory": "1Gi"},
                    "limits": limits,
                })),
                limits: Some(&limits),
                storage: "20Gi",
            };
            found.insert(
                "resize".to_owned(),
                changes(resize(&backed_up, shape).map(Vec::from_iter))?,
            );
        }
        if let Some(server) = &provider.server {
            let upgrade = json!({
                "from": (server.of)(&backed_up.object),
                "changes": changes((server.set)(&backed_up, "registry.test/server:2").map(Vec::from_iter))?,
            });
            found.insert("upgrade".to_owned(), upgrade);
        }
        Ok(Value::Object(found))
    }
}
