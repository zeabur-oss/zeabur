//! Whether a project's domains answer, from Prometheus Blackbox Exporter's checks (see
//! `zeabur_modules::blackbox_exporter`).
//!
//! The page names the URLs it shows. For each the answer has the `VMProbe` that checks it, or the
//! one that turning the check on creates, and what the metrics store measured. The store is read
//! as in [`crate::services::metrics`], so a project's members read their own project's checks.

use std::collections::BTreeMap;

use axum::extract::{RawQuery, State};
use serde::Serialize;
use url::Url;
use utoipa::ToSchema;
use zeabur_catalog::ComponentRef;
use zeabur_core::problem::{Denied, Kind, Problem, Status};
use zeabur_kube::Cluster;
use zeabur_kube::k8s_openapi::api::apps::v1::Deployment;
use zeabur_kube::k8s_openapi::jiff::Timestamp;
use zeabur_model::{AccessReview, Health, ObjectReference};
use zeabur_modules::Reading;
use zeabur_modules::blackbox_exporter::crd::VMProbe;
use zeabur_modules::blackbox_exporter::{self as blackbox, DEPLOYMENTS, EXPORTER, PROBES};
use zeabur_modules::prometheus_api::{self, PrometheusSample};

use crate::cluster::modules;
use crate::error::{ApiError, Problems};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Credential, Person};
use crate::services::metrics::through_proxy;
use crate::services::requests::{ask, unexpected};
use crate::services::store::{Missed, Source, read};
use crate::settings::metrics_store;

#[expect(
    clippy::disallowed_types,
    reason = "the object a create change carries, as JSON"
)]
type RawObject = serde_json::Value;

/// The most URLs of one request.
const MAX_URLS: usize = 64;

/// The checks of a project's domains.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ProjectUptime {
    /// `projects/{project}/uptime`.
    pub id: String,
    /// The component that checks domains.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub component: Option<ComponentRef>,
    /// Whether the component runs: `Ok`, `Fail` when no replica is available, `Idle` when it is
    /// not installed. Absent when the person may not read its Deployment.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub health: Option<Health>,
    /// Why the checks could not be read: `404` when the cluster does not serve `VMProbe`, else the
    /// refusal.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<Status>,
    /// Whether the person may turn a check on.
    pub can_change: AccessReview,
    /// Why there are no measurements: `404` when there is no metrics store, a refusal, else that
    /// it did not answer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metrics_error: Option<Status>,
    /// One for each `url` asked for, in that order.
    pub domains: Vec<DomainUptime>,
    /// What else could not be read.
    pub errors: Vec<Status>,
}

/// The check of one URL.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DomainUptime {
    /// The URL.
    pub url: String,
    /// The `VMProbe` that checks it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub check: Option<UptimeCheck>,
    /// The `VMProbe` that checks it once created, for a `create` change; absent when one does.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(value_type = Option<zeabur_model::object_schema::KubeObject>)]
    pub create: Option<RawObject>,
    /// What was measured; absent before the first check and without a metrics store.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub measured: Option<UptimeMeasured>,
}

/// The object that checks a URL.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UptimeCheck {
    /// The `VMProbe`.
    pub object: ObjectReference,
    /// The other URLs it checks; deleting it stops their checks too.
    pub others: Vec<String>,
    /// Why the operator did not take it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refused: Option<String>,
}

/// What the checks of a URL measured.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UptimeMeasured {
    /// Whether the last check got a 2xx; absent when none ran in the last 5 minutes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub up: Option<bool>,
    /// The seconds the last check took.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration: Option<f64>,
    /// The share of the last 7 days' checks that got a 2xx, from 0 to 1.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answered: Option<f64>,
    /// When a check last did not get a 2xx, in the last 7 days.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_failure: Option<Timestamp>,
    /// Seconds between two steps of `history`.
    pub step: i64,
    /// The steps of the last 24 hours in which a check ran, oldest first.
    pub history: Vec<UptimeStep>,
}

/// One step of a check's history.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UptimeStep {
    /// The end of the step.
    pub timestamp: Timestamp,
    /// Whether every check in it got a 2xx.
    pub up: bool,
}

/// The parameters (for the description; parsed by hand).
#[expect(
    dead_code,
    reason = "describes the parameter in the OpenAPI document; parsed by hand"
)]
#[derive(Debug, Default, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub(crate) struct UptimeParams {
    /// The address of a domain to report on, such as `https://shop.example.com`, without a path;
    /// repeat it for more, up to 64.
    url: Vec<String>,
}

/// The address `text` as the exporter gets it, and the name its probe gets: the host, then what
/// tells the address from the host's `https` one. `None` for anything but the address of a domain:
/// a scheme, a host and a port.
pub(super) fn target(text: &str) -> Option<(String, String)> {
    let url = Url::parse(text).ok()?;
    let host = url.host_str().filter(|host| {
        matches!(url.scheme(), "http" | "https")
            && url.username().is_empty()
            && url.password().is_none()
            && url.path() == "/"
            && url.query().is_none()
            && url.fragment().is_none()
            && !host.contains(['*', '[', '%'])
    })?;
    let scheme = (url.scheme() == "http").then(|| "http".to_owned());
    let port = url.port().map(|port| port.to_string());
    let name = std::iter::once(host.to_owned())
        .chain(scheme)
        .chain(port)
        .collect::<Vec<_>>()
        .join("-");
    (name.len() <= 253).then(|| (plain(url.as_str()).to_owned(), name))
}

/// `url` without the `/` it may end with: a domain's address, written two ways.
fn plain(url: &str) -> &str {
    url.trim_end_matches('/')
}

fn targets(raw: Option<&str>) -> Result<Vec<(String, String)>, ApiError> {
    let refused = |detail: String| ApiError::from(Problem::new(Kind::BadRequest, detail));
    let asked = form_urlencoded::parse(raw.unwrap_or_default().as_bytes())
        .filter(|(key, _)| key == "url")
        .map(|(_, text)| {
            target(&text).ok_or_else(|| {
                refused(format!(
                    "`url` must be an http or https URL with a host, not {text:?}."
                ))
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    if asked.len() > MAX_URLS {
        return Err(refused(format!("Ask for at most {MAX_URLS} URLs.")));
    }
    Ok(asked)
}

/// Whether the exporter runs; `None` when the person may not read its Deployment.
async fn health(cluster: &dyn Cluster) -> Option<Health> {
    let (namespace, name) = EXPORTER;
    match cluster
        .get_object(&DEPLOYMENTS.resource(), Some(namespace), name)
        .await
    {
        Ok(None) => Some(Health::Idle),
        Ok(Some(object)) => object.try_parse::<Deployment>().ok().map(|exporter| {
            if blackbox::running(&exporter) {
                Health::Ok
            } else {
                Health::Fail
            }
        }),
        Err(_) => None,
    }
}

/// The store's answers, by URL.
#[derive(Default)]
struct Readings {
    up: BTreeMap<String, f64>,
    duration: BTreeMap<String, f64>,
    answered: BTreeMap<String, f64>,
    last_failure: BTreeMap<String, f64>,
    history: BTreeMap<String, Vec<Option<f64>>>,
}

fn by_url(samples: Vec<PrometheusSample>) -> BTreeMap<String, f64> {
    samples
        .into_iter()
        .map(|sample| (plain(sample.label("instance")).to_owned(), sample.value))
        .collect()
}

async fn read_all(
    source: Source<'_>,
    queries: &blackbox::Queries,
    now: i64,
    times: &[i64],
) -> Result<Readings, Missed> {
    let instant = async |promql: &str| {
        let answer = ask(source, promql, &[now], None).await?;
        prometheus_api::samples(&answer)
            .map(by_url)
            .map_err(unexpected)
    };
    let (up, duration, answered, last_failure, history) = futures_util::try_join!(
        instant(&queries.up),
        instant(&queries.duration),
        instant(&queries.answered),
        instant(&queries.last_failure),
        ask(source, &queries.history, times, Some(blackbox::STEP)),
    )?;
    Ok(Readings {
        up,
        duration,
        answered,
        last_failure,
        history: prometheus_api::series_by(&history, "instance", times, 1.0)
            .map_err(unexpected)?
            .into_iter()
            .map(|(url, values)| (plain(&url).to_owned(), values))
            .collect(),
    })
}

/// Whether a value of `probe_success`, or the lowest of some, says that the URL answered.
fn answers(value: f64) -> bool {
    value >= 1.0
}

impl Readings {
    /// What was measured of `url`; `None` before its first check.
    fn of(&self, url: &str, times: &[i64]) -> Option<UptimeMeasured> {
        Some(UptimeMeasured {
            answered: Some(self.answered.get(url).copied()?),
            up: self.up.get(url).copied().map(answers),
            duration: self.duration.get(url).copied(),
            #[expect(
                clippy::cast_possible_truncation,
                reason = "Unix seconds fit an i64 and have no fraction to keep"
            )]
            last_failure: self
                .last_failure
                .get(url)
                .and_then(|&at| Timestamp::from_second(at as i64).ok()),
            step: blackbox::STEP,
            history: self
                .history
                .get(url)
                .into_iter()
                .flatten()
                .zip(times)
                .filter_map(|(value, &time)| {
                    Some(UptimeStep {
                        timestamp: Timestamp::from_second(time).ok()?,
                        up: answers((*value)?),
                    })
                })
                .collect(),
        })
    }
}

/// The probe among `probes` that checks `url`.
fn check(probes: &[VMProbe], project: &str, url: &str) -> Option<UptimeCheck> {
    let probe = probes
        .iter()
        .find(|probe| blackbox::targets(probe).iter().any(|t| plain(t) == url))?;
    Some(UptimeCheck {
        object: ObjectReference::complete(
            &PROBES.resource().api_version(),
            PROBES.kind,
            Some(project),
            probe.metadata.name.as_deref().unwrap_or_default(),
        ),
        others: blackbox::targets(probe)
            .iter()
            .filter(|t| plain(t) != url)
            .cloned()
            .collect(),
        refused: probe
            .status
            .as_ref()
            .filter(|status| status.update_status.as_deref() == Some("failed"))
            .and_then(|status| status.reason.clone()),
    })
}

/// Whether each URL answers, as Prometheus Blackbox Exporter sees it from inside the cluster: the
/// `VMProbe` that checks it, or the one to create, the last check, the last 24 hours, and the
/// share that answered over 7 days. Always `200` once the parameters are valid. Who may read the
/// measurements: see `GET /api/v1/projects/{project}/services/{kind}/{name}/metrics`.
#[utoipa::path(get, path = "/api/v1/projects/{project}/uptime", tag = "projects",
    operation_id = "getProjectUptime",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace"),
           UptimeParams),
    responses((status = 200, body = ProjectUptime), Problems<400>, Problems<401>))]
pub(crate) async fn get(
    State(state): State<AppState>,
    Person(cluster): Person,
    Credential(handoff): Credential,
    Path(project): Path<String>,
    RawQuery(raw): RawQuery,
) -> Result<Json<ProjectUptime>, ApiError> {
    let targets = targets(raw.as_deref())?;
    if !zeabur_core::dns::is_dns_label(&project) {
        return Err(ApiError::from(Problem::new(
            Kind::BadRequest,
            format!("{project:?} is not a project's name."),
        )));
    }
    let cluster = cluster.as_ref();
    let catalogue = crate::cluster::catalog::current(&state).await;
    let create = Denied::new(
        "create",
        PROBES.group,
        PROBES.resource,
        Some(&project),
        None,
    );
    let (probes, health, can_change, store) = futures_util::join!(
        modules::read_in(cluster, &PROBES, Some(&project)),
        health(cluster),
        cluster.review_access(&create),
        metrics_store(cluster, &state.settings),
    );
    let mut errors: Vec<Status> = store.stored.errors.clone().into_iter().collect();
    let (probes, error) = match probes {
        Ok(Reading::Objects(objects)) => {
            let mut probes = Vec::new();
            for object in &objects {
                match zeabur_modules::try_parsed::<VMProbe>(object) {
                    Ok(probe) => probes.push(probe),
                    Err(error) => errors.push(error.status()),
                }
            }
            (probes, None)
        }
        Ok(Reading::NotInstalled(error) | Reading::Refused(error)) => (Vec::new(), Some(error)),
        Err(error) => return Err(ApiError::from(error.into_problem("the VMProbes"))),
    };

    let now = (state.clock)().as_second();
    let times = blackbox::times(now);
    let queries = blackbox::queries(&project);
    let direct = Source::Store(store.read(cluster, state.store_http.as_ref()));
    let proxy = through_proxy(&state, handoff.as_ref(), store.source, &project);
    let (readings, _) = read(proxy, direct, |source| {
        Box::pin(read_all(source, &queries, now, &times))
    })
    .await;
    let (readings, metrics_error) = match readings {
        Ok(readings) => (readings, None),
        Err(missed) => (Readings::default(), Some(Status::from(missed))),
    };

    let domains = targets
        .into_iter()
        .map(|(url, name)| {
            let check = check(&probes, &project, &url);
            let create = (check.is_none() && error.is_none())
                .then(|| serde_json::to_value(blackbox::probe(&project, &name, &url)))
                .transpose()
                .map_err(|e| {
                    ApiError::from(Problem::new(
                        Kind::Internal,
                        format!("Zeabur could not write the VMProbe: {e}"),
                    ))
                })?;
            Ok(DomainUptime {
                measured: readings.of(&url, &times),
                url,
                check,
                create,
            })
        })
        .collect::<Result<Vec<_>, ApiError>>()?;
    Ok(Json(ProjectUptime {
        id: format!("projects/{project}/uptime"),
        component: modules::component(&catalogue.components, &blackbox::MODULE),
        health,
        error,
        can_change: AccessReview::from(can_change),
        metrics_error,
        domains,
        errors,
    }))
}

#[cfg(test)]
mod tests {
    use super::target;

    #[test]
    fn each_url_of_a_host_has_a_probe_of_its_own() {
        let named = |url: &str| target(url);
        assert_eq!(
            named("https://Shop.example.com/"),
            Some((
                "https://shop.example.com".to_owned(),
                "shop.example.com".to_owned()
            ))
        );
        assert_eq!(
            named("http://shop.example.com:8080"),
            Some((
                "http://shop.example.com:8080".to_owned(),
                "shop.example.com-http-8080".to_owned()
            ))
        );
        for url in [
            "shop.example.com",
            "ftp://shop.example.com",
            "https://user:pw@shop.example.com",
            "https://*.example.com",
            "https://[::1]/",
            "https://shop.example.com/api/",
            "https://shop.example.com/?page=2",
        ] {
            assert_eq!(named(url), None, "{url}");
        }
    }
}
