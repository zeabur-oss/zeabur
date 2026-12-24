use std::collections::BTreeMap;
use std::sync::Arc;

use axum::extract::State;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use utoipa::ToSchema;
use zeabur_core::problem::{Denied, Kind, Problem, Status, StatusDetails};
use zeabur_kube::k8s_openapi::api::core::v1::ConfigMap;
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_kube::{
    Cluster, ClusterError, ClusterExt as _, ObjectTarget, ServicePort, WriteBody, WriteRequest,
};
use zeabur_model::{AccessReview, ObjectReference};

use super::{CONFIG_MAP, METRICS_STORE_KEY, Settings, parse_service_port};
use crate::error::{ApiError, Problems, get_read, read_problem};
use crate::extract::Json;
use crate::handlers::{AppState, Person};
use crate::services::direct::{Read, ServiceHttp};

/// Where the metrics store in use comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "kebab-case")]
pub enum SettingSource {
    /// What the server was started with.
    Default,
    /// A person's choice, kept in the settings ConfigMap.
    Setting,
}

/// Whether the metrics store answered, as the person. An open set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "kebab-case")]
pub enum StoreState {
    /// It answered.
    Available,
    /// There is no such Service, or it does not serve the Prometheus HTTP API (`404`).
    NotConfigured,
    /// The person may not reach it through the service proxy (`403`).
    Unreadable,
    /// It is there but did not answer: no ready pod (`503`), an error, or an answer that is
    /// not the API's.
    Unavailable,
}

/// The metrics store in use, as one request sees it.
#[derive(Debug, Clone)]
pub(crate) struct Store {
    pub(crate) service: ServicePort,
    pub(crate) source: SettingSource,
    /// The settings ConfigMap, when it could not be read.
    pub(crate) errors: Option<Status>,
    /// The settings ConfigMap's `resourceVersion` and data, when it exists.
    pub(crate) stored: Option<ConfigMap>,
}

fn config_map(namespace: &str, name: &str) -> ObjectTarget {
    ObjectTarget {
        api_version: "v1".to_owned(),
        kind: "ConfigMap".to_owned(),
        plural: "configmaps".to_owned(),
        namespace: namespace.to_owned(),
        name: name.to_owned(),
    }
}

/// The settings ConfigMap as one person reads it.
#[derive(Debug, Clone, Default)]
pub(crate) struct Stored {
    /// The ConfigMap, when it exists and could be read.
    pub(crate) object: Option<ConfigMap>,
    /// The refusal, when it could not be read.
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

/// The settings ConfigMap, read as the person; nothing where Zeabur keeps no settings. A
/// refusal is kept to say so; another failure reads as no ConfigMap.
pub(crate) async fn read_stored(cluster: &dyn Cluster, settings: &Settings) -> Stored {
    let Some(namespace) = &settings.namespace else {
        return Stored::default();
    };
    read_config_map(cluster, namespace, CONFIG_MAP).await
}

/// The ConfigMap `name` in `namespace`, read as the person. A refusal is kept to say so;
/// another failure reads as no ConfigMap.
pub(crate) async fn read_config_map(cluster: &dyn Cluster, namespace: &str, name: &str) -> Stored {
    match cluster.find::<ConfigMap>(Some(namespace), name).await {
        Ok(object) => Stored {
            object,
            errors: None,
        },
        Err(error) => Stored {
            object: None,
            errors: error
                .into_unreadable(get_read("", "configmaps", Some(namespace), name))
                .ok()
                .map(Into::into),
        },
    }
}

/// The metrics store for this person: the setting when the ConfigMap holds a valid one, else
/// the default. A refused or failed read of the ConfigMap falls back to the default too, and
/// a refusal is kept to say so.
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
        errors: stored.errors,
        stored: stored.object,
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
/// `None`), as the person, from the ConfigMap as `stored` read it.
pub(crate) async fn write_key(
    cluster: &dyn Cluster,
    namespace: &str,
    stored: Option<&ConfigMap>,
    key: &str,
    value: Option<&str>,
) -> Result<(), ApiError> {
    write_config_map_key(cluster, namespace, CONFIG_MAP, stored, key, value).await
}

/// [`write_key`] for the ConfigMap `name`.
pub(crate) async fn write_config_map_key(
    cluster: &dyn Cluster,
    namespace: &str,
    name: &str,
    stored: Option<&ConfigMap>,
    key: &str,
    value: Option<&str>,
) -> Result<(), ApiError> {
    let Some(body) = write_body(name, stored, key, value) else {
        return Ok(());
    };
    let verb = match &body {
        WriteBody::Create(_) | WriteBody::CreateAs { .. } => "create",
        WriteBody::JsonPatch(_)
        | WriteBody::MergePatch(_)
        | WriteBody::Apply(_)
        | WriteBody::ApplyAs { .. }
        | WriteBody::Delete(_)
        | WriteBody::EphemeralContainers(_) => "patch",
    };
    let request = WriteRequest {
        target: config_map(namespace, name),
        body,
        dry_run: false,
    };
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

/// What a `GET` through the proxy gave: the answer, or the state it means and kube-apiserver's
/// (or the store's) words.
///
/// `Answer` is a raw wire format and an edge: the store's JSON as the proxy returned it, which
/// `zeabur_modules::prometheus_api` decodes.
#[expect(
    clippy::disallowed_types,
    reason = "the store's JSON as the proxy returned it, which `zeabur_modules::prometheus_api` decodes"
)]
pub(crate) enum Proxied {
    Answer(Value),
    Failed {
        state: StoreState,
        status: Option<Status>,
        message: String,
    },
}

/// Why a read through the proxy gave no answer: the state it means, kube-apiserver's status
/// when it answered, and the words.
pub(crate) struct ProxyFailure {
    pub(crate) state: StoreState,
    pub(crate) status: Option<Status>,
    pub(crate) message: String,
}

/// How a store is read: at its Service's address from inside the cluster, or through
/// kube-apiserver's service proxy. Both as the person, who needs `get` on the Service's
/// `services/proxy`.
#[derive(Clone, Copy)]
pub(crate) struct StoreRead<'a> {
    pub(crate) cluster: &'a dyn Cluster,
    pub(crate) service: &'a ServicePort,
    /// The client for the Service's address: Zeabur runs in the cluster and this is the
    /// default store, the one the cluster suggestion `store-open` fences.
    pub(crate) direct: Option<&'a dyn ServiceHttp>,
}

impl Store {
    /// How this store is read: at its address when it is the default and Zeabur runs in the
    /// cluster (`direct`), else through the service proxy.
    pub(crate) fn read<'a>(
        &'a self,
        cluster: &'a dyn Cluster,
        direct: Option<&'a Arc<dyn ServiceHttp>>,
    ) -> StoreRead<'a> {
        StoreRead {
            cluster,
            service: &self.service,
            direct: direct
                .filter(|_| self.source == SettingSource::Default)
                .map(AsRef::as_ref),
        }
    }
}

/// The failure a kube-apiserver error means.
fn failure(error: ClusterError) -> ProxyFailure {
    match error {
        ClusterError::Status(status) => ProxyFailure {
            state: if status.is_refusal() {
                StoreState::Unreadable
            } else if status.is_not_found() {
                StoreState::NotConfigured
            } else {
                StoreState::Unavailable
            },
            message: status.message.clone(),
            status: Some(status),
        },
        ClusterError::Transport(message) | ClusterError::Decode(message) => ProxyFailure {
            state: StoreState::Unavailable,
            status: None,
            message,
        },
        // A store whose Service name no object can have: there is no such store.
        ClusterError::InvalidName(message) => ProxyFailure {
            state: StoreState::NotConfigured,
            status: None,
            message,
        },
    }
}

/// `GET path_and_query` of the store, as the person: its body.
///
/// At the Service's address, a `SelfSubjectAccessReview` first asks whether the person may
/// `get` the Service's `services/proxy`, under the name kube-apiserver's proxy path gives it
/// (`name:port`) [k8s-request-info], so the same people read the store either way. A named
/// port has no address to connect to, so that store is read through the proxy.
///
/// [k8s-request-info]: https://github.com/kubernetes/kubernetes/blob/master/staging/src/k8s.io/apiserver/pkg/endpoints/request/requestinfo.go
pub(crate) async fn store_text(
    read: StoreRead<'_>,
    path_and_query: &str,
) -> Result<String, ProxyFailure> {
    let StoreRead {
        cluster,
        service,
        direct,
    } = read;
    let (Some(direct), Ok(port)) = (direct, service.port.parse::<u16>()) else {
        return cluster
            .proxy_get(service, path_and_query)
            .await
            .map_err(failure);
    };
    let name = format!("{}:{}", service.name, service.port);
    let right = Denied::new(
        "get",
        "",
        "services/proxy",
        Some(&service.namespace),
        Some(&name),
    );
    if !cluster.review_access(&right).await.map_err(failure)? {
        let message = format!(
            "services \"{name}\" is forbidden: you may not get services/proxy in the \
             namespace \"{}\"",
            service.namespace
        );
        return Err(ProxyFailure {
            state: StoreState::Unreadable,
            status: Some(Status::forbidden("", "services", message.clone())),
            message,
        });
    }
    match direct.get(service, port, path_and_query).await {
        Read::Answer(200..=299, body) => String::from_utf8(body).map_err(|error| ProxyFailure {
            state: StoreState::Unavailable,
            status: None,
            message: error.to_string(),
        }),
        Read::Answer(status, body) => Err(ProxyFailure {
            // As through the proxy: a store that has no such path is not the API's.
            state: if status == 404 {
                StoreState::NotConfigured
            } else {
                StoreState::Unavailable
            },
            status: None,
            message: format!(
                "The store answered {status}: {}",
                String::from_utf8_lossy(&body)
                    .chars()
                    .take(200)
                    .collect::<String>()
            ),
        }),
        Read::NoService(message) => Err(ProxyFailure {
            state: StoreState::NotConfigured,
            status: None,
            message,
        }),
        Read::Failed(message) => Err(ProxyFailure {
            state: StoreState::Unavailable,
            status: None,
            message,
        }),
    }
}

/// `GET path_and_query` of the store, as the person: its JSON.
pub(crate) async fn store_get(read: StoreRead<'_>, path_and_query: &str) -> Proxied {
    match store_text(read, path_and_query).await {
        Ok(text) => serde_json::from_str(&text).map_or_else(
            |error| Proxied::Failed {
                state: StoreState::Unavailable,
                status: None,
                message: error.to_string(),
            },
            Proxied::Answer,
        ),
        Err(ProxyFailure {
            state,
            status,
            message,
        }) => Proxied::Failed {
            state,
            status,
            message,
        },
    }
}

/// The part of a Prometheus HTTP API answer the probe reads.
#[derive(Deserialize)]
struct ProbeAnswer {
    status: String,
}

/// Whether the store answers its probe (`/api/v1/status/buildinfo`), and the refusal or the
/// words of a failure.
pub(crate) async fn probe(read: StoreRead<'_>) -> (StoreState, Option<Status>, Option<String>) {
    let path = zeabur_modules::prometheus_api::PROMETHEUS_HTTP.probe;
    match store_get(read, path).await {
        Proxied::Answer(answer)
            if ProbeAnswer::deserialize(&answer).is_ok_and(|a| a.status == "success") =>
        {
            (StoreState::Available, None, None)
        }
        Proxied::Answer(_) => (
            StoreState::Unavailable,
            None,
            Some("The Service answered, but not as the Prometheus HTTP API.".to_owned()),
        ),
        Proxied::Failed {
            state,
            status,
            message,
        } => {
            let refusal = (state == StoreState::Unreadable)
                .then_some(status)
                .flatten()
                .map(|status| proxy_refusal(read.service, status));
            (state, refusal, Some(message))
        }
    }
}

/// A refused proxy read, as an unreadable entry naming the Service.
pub(crate) fn proxy_refusal(service: &ServicePort, status: Status) -> Status {
    let details = StatusDetails {
        name: service.name.clone(),
        kind: "services/proxy".to_owned(),
        ..status.details.as_deref().cloned().unwrap_or_default()
    };
    status.with_details(details)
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
    /// Whether the store answers, as the person.
    pub state: StoreState,
    /// kube-apiserver's or the store's words when it does not.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// What could not be read: the settings ConfigMap, or the store through the proxy.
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
    let (state, refused, message) = probe(store.read(cluster, app.store_http.as_ref())).await;
    let can_change = can_change(cluster, settings, store.stored.is_some()).await;
    MetricsStoreSetting {
        id: "settings/metrics-store".to_owned(),
        service: store.service.to_string(),
        default: settings.metrics_store.to_string(),
        source: store.source,
        stored_in: settings.namespace.as_deref().map(|namespace| {
            ObjectReference::complete("v1", "ConfigMap", Some(namespace), CONFIG_MAP)
        }),
        can_change,
        state,
        message,
        errors: store.errors.into_iter().chain(refused).collect(),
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
        store.stored.as_ref(),
        METRICS_STORE_KEY,
        wanted.as_deref(),
    )
    .await?;
    let store = metrics_store(cluster.as_ref(), &state.settings).await;
    Ok(Json(view(cluster.as_ref(), &state, store).await))
}

/// The write that makes the ConfigMap hold `value` under `key` (or nothing, for the
/// default); `None` when it already does. A patch tests the `resourceVersion` it was read at,
/// so a change made in between is refused (`409`) rather than overwritten.
///
/// The JSON Patch operations are a raw wire format and an edge: `WriteBody::JsonPatch` sends
/// them as written.
fn write_body(
    name: &str,
    stored: Option<&ConfigMap>,
    key: &str,
    value: Option<&str>,
) -> Option<WriteBody> {
    let pointer = format!("/data/{key}");
    let Some(stored) = stored else {
        let value = value?;
        let config_map = ConfigMap {
            metadata: ObjectMeta {
                name: Some(name.to_owned()),
                ..ObjectMeta::default()
            },
            data: Some(BTreeMap::from([(key.to_owned(), value.to_owned())])),
            ..ConfigMap::default()
        };
        return serde_json::to_value(config_map).ok().map(WriteBody::Create);
    };
    let current = stored
        .data
        .as_ref()
        .and_then(|data| data.get(key))
        .map(String::as_str);
    let wanted = value.map(str::to_owned);
    if current == wanted.as_deref() {
        return None;
    }
    let test = json!({"op": "test", "path": "/metadata/resourceVersion",
        "value": stored.metadata.resource_version});
    let change = match (wanted, stored.data.is_some()) {
        (Some(wanted), true) => json!({"op": "add", "path": pointer, "value": wanted}),
        (Some(wanted), false) => {
            json!({"op": "add", "path": "/data", "value": {key: wanted}})
        }
        (None, _) => json!({"op": "remove", "path": pointer}),
    };
    Some(WriteBody::JsonPatch(json!([test, change])))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn service() -> ServicePort {
        super::super::default_metrics_store()
    }

    fn at_version(version: &str, data: Option<&[(&str, &str)]>) -> ConfigMap {
        ConfigMap {
            metadata: ObjectMeta {
                resource_version: Some(version.to_owned()),
                ..ObjectMeta::default()
            },
            data: data.map(|pairs| {
                pairs
                    .iter()
                    .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                    .collect()
            }),
            ..ConfigMap::default()
        }
    }

    #[test]
    fn the_first_choice_creates_the_config_map() {
        let Some(WriteBody::Create(body)) = write_body(
            CONFIG_MAP,
            None,
            METRICS_STORE_KEY,
            Some(&service().to_string()),
        ) else {
            panic!("not a create");
        };
        assert_eq!(
            body["data"][METRICS_STORE_KEY],
            "observability/vmsingle-vm-victoria-metrics-k8s-stack:8428"
        );
        assert_eq!(write_body(CONFIG_MAP, None, METRICS_STORE_KEY, None), None);
    }

    #[test]
    fn a_change_tests_the_version_it_was_read_at() {
        let stored = at_version("7", Some(&[("other", "x")]));
        let Some(WriteBody::JsonPatch(patch)) = write_body(
            CONFIG_MAP,
            Some(&stored),
            METRICS_STORE_KEY,
            Some(&service().to_string()),
        ) else {
            panic!("not a patch");
        };
        assert_eq!(
            patch[0],
            json!({"op": "test", "path": "/metadata/resourceVersion", "value": "7"})
        );
        assert_eq!(patch[1]["op"], "add");
        assert_eq!(patch[1]["path"], "/data/metrics-store");
        let empty = at_version("7", None);
        let Some(WriteBody::JsonPatch(patch)) = write_body(
            CONFIG_MAP,
            Some(&empty),
            METRICS_STORE_KEY,
            Some(&service().to_string()),
        ) else {
            panic!("not a patch");
        };
        assert_eq!(patch[1]["path"], "/data");
    }

    #[test]
    fn going_back_to_the_default_removes_the_key_once() {
        let stored = at_version("7", Some(&[(METRICS_STORE_KEY, "a/b:80")]));
        let Some(WriteBody::JsonPatch(patch)) =
            write_body(CONFIG_MAP, Some(&stored), METRICS_STORE_KEY, None)
        else {
            panic!("not a patch");
        };
        assert_eq!(
            patch[1],
            json!({"op": "remove", "path": "/data/metrics-store"})
        );
        let unchanged = at_version("7", Some(&[]));
        assert_eq!(
            write_body(CONFIG_MAP, Some(&unchanged), METRICS_STORE_KEY, None),
            None
        );
    }
}
