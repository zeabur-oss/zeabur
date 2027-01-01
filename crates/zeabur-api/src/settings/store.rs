use axum::extract::State;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use zeabur_core::problem::{Denied, Kind, Problem, Status};
use zeabur_kube::k8s_openapi::api::core::v1::ConfigMap;
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_kube::{Cluster, ClusterError, ClusterExt as _, ServicePort};
use zeabur_model::{AccessReview, ObjectReference};

use super::{CONFIG_MAP, METRICS_STORE_KEY, Settings, parse_service_port};
use crate::error::{ApiError, Problems, get_read, read_problem};
use crate::extract::Json;
use crate::handlers::{AppState, Person};
use crate::writes::{ClusterWrite, object};

/// Where the metrics store in use comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "kebab-case")]
pub enum SettingSource {
    /// What the server was started with.
    Default,
    /// A person's choice, kept in the settings ConfigMap.
    Setting,
}

/// The metrics store in use, as one request sees it.
#[derive(Debug, Clone)]
pub(crate) struct Store {
    pub(crate) service: ServicePort,
    pub(crate) source: SettingSource,
    /// The settings ConfigMap it was read from.
    pub(crate) stored: Stored,
}

/// The settings ConfigMap as one person reads it.
#[derive(Debug, Clone, Default)]
pub(crate) struct Stored {
    /// The ConfigMap, when it exists and could be read.
    pub(crate) object: Option<ConfigMap>,
    /// Why it could not be read.
    pub(crate) errors: Option<Status>,
}

impl Stored {
    /// The text kept under `key`.
    pub(crate) fn get(&self, key: &str) -> Option<&str> {
        self.object
            .as_ref()?
            .data
            .as_ref()?
            .get(key)
            .map(String::as_str)
    }
}

/// The settings ConfigMap, read as the person; nothing where Zeabur keeps no settings.
pub(crate) async fn read_stored(cluster: &dyn Cluster, settings: &Settings) -> Stored {
    let Some(namespace) = &settings.namespace else {
        return Stored::default();
    };
    read_config_map(cluster, namespace, CONFIG_MAP).await
}

/// The ConfigMap `name` in `namespace`, read as the person.
pub(crate) async fn read_config_map(cluster: &dyn Cluster, namespace: &str, name: &str) -> Stored {
    match cluster.find::<ConfigMap>(Some(namespace), name).await {
        Ok(object) => Stored {
            object,
            errors: None,
        },
        Err(error) => Stored {
            object: None,
            errors: Some(crate::views::unread(
                get_read("", "configmaps", Some(namespace), name),
                error,
            )),
        },
    }
}

/// The metrics store for this person: the setting when the ConfigMap holds a valid one, else
/// the default. A refused or failed read of the ConfigMap falls back to the default too, and
/// is kept to say so.
pub(crate) async fn metrics_store(cluster: &dyn Cluster, settings: &Settings) -> Store {
    let stored = read_stored(cluster, settings).await;
    let chosen = stored
        .get(METRICS_STORE_KEY)
        .and_then(|text| parse_service_port(text).ok());
    Store {
        source: if chosen.is_some() {
            SettingSource::Setting
        } else {
            SettingSource::Default
        },
        service: chosen.unwrap_or_else(|| settings.metrics_store.clone()),
        stored,
    }
}

/// Whether the person may write the settings ConfigMap (`patch` it, or `create` it when
/// `exists` is false), as far as their RBAC rules in Zeabur's namespace tell.
pub(crate) async fn can_change(
    cluster: &dyn Cluster,
    settings: &Settings,
    exists: bool,
) -> AccessReview {
    let Some(namespace) = &settings.namespace else {
        return AccessReview::denied();
    };
    can_change_config_map(cluster, namespace, CONFIG_MAP, exists).await
}

/// Whether the person may change the ConfigMap `name` in `namespace`, or create it when it
/// does not exist, from one `SelfSubjectAccessReview`.
pub(crate) async fn can_change_config_map(
    cluster: &dyn Cluster,
    namespace: &str,
    name: &str,
    exists: bool,
) -> AccessReview {
    let verb = if exists { "patch" } else { "create" };
    // Creating has no name to authorise yet.
    let request = Denied::new(
        verb,
        "",
        "configmaps",
        Some(namespace),
        exists.then_some(name),
    );
    cluster.review_access(&request).await.into()
}

/// Keeps `value` under `key` in the settings ConfigMap of `namespace` (removes the key for
/// `None`), as the person, from the ConfigMap as `stored` read it; refused when it could not be
/// read, since what it holds is not known.
pub(crate) async fn write_key(
    cluster: &dyn Cluster,
    namespace: &str,
    stored: &Stored,
    key: &str,
    value: Option<&str>,
) -> Result<(), ApiError> {
    write_config_map_keys(cluster, namespace, CONFIG_MAP, stored, &[(key, value)]).await
}

/// [`write_key`] for the ConfigMap `name` and several keys, all in one write.
pub(crate) async fn write_config_map_keys(
    cluster: &dyn Cluster,
    namespace: &str,
    name: &str,
    stored: &Stored,
    keys: &[(&str, Option<&str>)],
) -> Result<(), ApiError> {
    if let Some(status) = &stored.errors {
        let get = Denied::new("get", "", "configmaps", Some(namespace), Some(name));
        let error = ClusterError::Status(status.clone());
        return Err(read_problem(error, "the settings ConfigMap", get));
    }
    let Some(write) = keys_write(namespace, name, stored.object.as_ref(), keys)? else {
        return Ok(());
    };
    let verb = if stored.object.is_some() {
        "patch"
    } else {
        "create"
    };
    let request = zeabur_apply::request(&write.target, &write.write);
    cluster.write(&request).await.map(|_| ()).map_err(|error| {
        // The `test` of the version read failed: someone changed the settings meanwhile.
        if matches!(&error, ClusterError::Status(status) if status.code == 422) {
            return ApiError::from(Problem::new(
                Kind::Conflict,
                "Someone changed the settings after you loaded them. Load them again, then \
                 make your change.",
            ));
        }
        let refused = Denied::new(
            verb,
            "",
            "configmaps",
            Some(namespace),
            (verb == "patch").then_some(name),
        );
        read_problem(error, "the settings ConfigMap", refused)
    })
}

/// The metrics store setting.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MetricsStoreSetting {
    /// `settings/metrics-store`.
    pub id: String,
    /// The Service port in use, `namespace/name:port`.
    pub service: String,
    /// What the server was started with (`ZEABUR_METRICS_SERVICE`).
    pub default: String,
    /// Where `service` comes from.
    pub source: SettingSource,
    /// The ConfigMap a change is kept in; absent where Zeabur keeps no settings (on a
    /// person's computer).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stored_in: Option<ObjectReference>,
    /// Whether the person may change it, as far as their RBAC rules in that namespace tell.
    pub can_change: AccessReview,
    /// Why the store does not answer, as the person; absent when it does. `404`: there is no
    /// such Service, or it does not serve the Prometheus HTTP API.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<Status>,
    /// The settings ConfigMap, when it could not be read.
    pub errors: Vec<Status>,
}

/// A change of the metrics store.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MetricsStoreChange {
    /// The Service port, `namespace/name:port`; `null` goes back to the default.
    pub service: Option<String>,
}

/// The setting as `cluster` sees it, `store` already read.
async fn view(cluster: &dyn Cluster, app: &AppState, store: Store) -> MetricsStoreSetting {
    let settings = app.settings.as_ref();
    let error = app.history.probe(cluster, &store).await;
    let can_change = can_change(cluster, settings, store.stored.object.is_some()).await;
    MetricsStoreSetting {
        id: "settings/metrics-store".to_owned(),
        service: store.service.to_string(),
        default: settings.metrics_store.to_string(),
        source: store.source,
        stored_in: settings.namespace.as_deref().map(|namespace| {
            ObjectReference::complete("v1", "ConfigMap", Some(namespace), CONFIG_MAP)
        }),
        can_change,
        error,
        errors: store.stored.errors.into_iter().collect(),
    }
}

/// The metrics store: which Service history is read from, where that came from, whether it
/// answers and whether you may change it. Readable by everyone signed in; the store answers
/// only those allowed `get` on its `services/proxy`.
#[utoipa::path(get, path = "/api/v1/settings/metrics-store", tag = "settings",
    operation_id = "getMetricsStore",
    responses((status = 200, body = MetricsStoreSetting),
              Problems<401>))]
pub(crate) async fn get_setting(
    State(state): State<AppState>,
    Person(cluster): Person,
) -> Json<MetricsStoreSetting> {
    let store = metrics_store(cluster.as_ref(), &state.settings).await;
    Json(view(cluster.as_ref(), &state, store).await)
}

/// Changes the metrics store, or goes back to the default with `null`, by writing the
/// settings ConfigMap as you (created the first time). Whoever may update (and
/// create) the ConfigMap `zeabur-settings` in Zeabur's namespace may do this. Answers with the
/// setting after the change, with the new store's probe.
#[utoipa::path(put, path = "/api/v1/settings/metrics-store", tag = "settings",
    operation_id = "setMetricsStore",
    request_body = MetricsStoreChange,
    responses((status = 200, body = MetricsStoreSetting),
              Problems<400>,
              Problems<403>,
              Problems<409>))]
pub(crate) async fn set(
    State(state): State<AppState>,
    Person(cluster): Person,
    Json(change): Json<MetricsStoreChange>,
) -> Result<Json<MetricsStoreSetting>, ApiError> {
    let Some(namespace) = state.settings.namespace.clone() else {
        return Err(ApiError::from(Problem::new(
            Kind::BadRequest,
            "Zeabur runs on this computer and keeps no settings. To read history from \
             another store, start it with --metrics-service namespace/name:port.",
        )));
    };
    let service = change
        .service
        .as_deref()
        .map(parse_service_port)
        .transpose()
        .map_err(|detail| ApiError::from(Problem::new(Kind::BadRequest, detail)))?;
    let store = metrics_store(cluster.as_ref(), &state.settings).await;
    let wanted = service.as_ref().map(ToString::to_string);
    write_key(
        cluster.as_ref(),
        &namespace,
        &store.stored,
        METRICS_STORE_KEY,
        wanted.as_deref(),
    )
    .await?;
    let store = metrics_store(cluster.as_ref(), &state.settings).await;
    Ok(Json(view(cluster.as_ref(), &state, store).await))
}

/// The write that makes the ConfigMap hold each value under its key (or nothing, for the
/// default); `None` when it already does.
fn keys_write(
    namespace: &str,
    name: &str,
    stored: Option<&ConfigMap>,
    keys: &[(&str, Option<&str>)],
) -> Result<Option<ClusterWrite>, ApiError> {
    let before = stored.and_then(|s| s.data.clone()).unwrap_or_default();
    let mut data = before.clone();
    for &(key, value) in keys {
        match value {
            Some(value) => data.insert(key.to_owned(), value.to_owned()),
            None => data.remove(key),
        };
    }
    if data == before {
        return Ok(None);
    }
    let mut after = stored.cloned().unwrap_or_else(|| ConfigMap {
        metadata: ObjectMeta {
            name: Some(name.to_owned()),
            namespace: Some(namespace.to_owned()),
            ..ObjectMeta::default()
        },
        ..ConfigMap::default()
    });
    after.data = Some(data);
    object::put(stored, &after)
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    #[test]
    fn a_change_writes_only_its_keys() {
        let create = |data: Value| {
            json!({"type": "create", "body": {"apiVersion": "v1", "kind": "ConfigMap",
                "metadata": {"name": "settings", "namespace": "zeabur"}, "data": data}})
        };
        let patch = |changes: &[Value]| {
            let test = json!({"op": "test", "path": "/metadata/resourceVersion", "value": "7"});
            let operations: Vec<_> = std::iter::once(&test).chain(changes).collect();
            json!({"type": "patch", "uid": "u", "operations": operations})
        };
        let set = [("new", Some("z"))];
        let gone = [("old", None)];
        for (case, stored, keys, wanted) in [
            ("first", None, &set[..], Some(create(json!({"new": "z"})))),
            ("default of nothing", None, &gone, None),
            (
                "no data yet",
                Some(json!(null)),
                &set,
                Some(patch(&[
                    json!({"op": "add", "path": "/data", "value": {"new": "z"}}),
                ])),
            ),
            (
                "one more",
                Some(json!({"other": "x"})),
                &set,
                Some(patch(&[
                    json!({"op": "add", "path": "/data/new", "value": "z"}),
                ])),
            ),
            (
                "back to the default",
                Some(json!({"old": "x", "other": "y"})),
                &gone,
                Some(patch(&[json!({"op": "remove", "path": "/data/old"})])),
            ),
            ("the same", Some(json!({"new": "z"})), &set, None),
            ("the default again", Some(json!({})), &gone, None),
        ] {
            let stored = stored.map(|data| {
                serde_json::from_value::<ConfigMap>(json!({"apiVersion": "v1", "kind": "ConfigMap",
                    "metadata": {"name": "settings", "namespace": "zeabur", "uid": "u",
                        "resourceVersion": "7"},
                    "data": data}))
                .unwrap()
            });
            let write = keys_write("zeabur", "settings", stored.as_ref(), keys).unwrap();
            assert_eq!(write.map(|w| json!(w.write)), wanted, "{case}");
        }
    }
}
