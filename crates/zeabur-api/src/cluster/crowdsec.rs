//! Whom CrowdSec blocks and why, whether it works, and letting an address through.
//!
//! Zeabur keeps no key of CrowdSec's. It runs `cscli` in CrowdSec's own Pods through the person's
//! `pods/exec`, as `kubectl exec` does, so whoever may do that sees and changes the same here.
//! The commands and their JSON are those of CrowdSec v1.8.3 (`cmd/crowdsec-cli`).

use std::collections::{BTreeMap, BTreeSet};
use std::net::IpAddr;
use std::time::Duration;

use axum::extract::State;
use axum::http::StatusCode;
use futures_util::StreamExt as _;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tokio::io::AsyncReadExt as _;
use utoipa::ToSchema;
use zeabur_core::message::Message;
use zeabur_core::problem::{Kind, Problem};
use zeabur_kube::k8s_openapi::api::core::v1::Pod;
use zeabur_kube::k8s_openapi::jiff::{SignedDuration, Timestamp};
use zeabur_kube::{Cluster, ClusterExt as _, ExecStream, ExitStatus, read_error};
use zeabur_modules::Read;

use crate::error::{ApiError, Problems, get_read, list_of, read_problem};
use crate::extract::Json;
use crate::handlers::{AppState, Person};
use crate::pods::exec::{exec_refusal, exec_right};

/// Where the catalog installs CrowdSec.
const NAMESPACE: &str = "crowdsec";
/// Where Traefik runs: the catalog's, and the one that K3s or RKE2 packages.
const TRAEFIK_NAMESPACES: [&str; 2] = ["traefik", "kube-system"];
/// The allowlist Zeabur writes to.
const ALLOWLIST: &str = "zeabur";
/// The most alerts with a decision read; the newest come first.
const MAX_BLOCKED: usize = 100;
const MAX_ATTACKS: usize = 20;
/// Agents asked at once.
const AT_ONCE: usize = 4;
/// CrowdSec sends each alert with its log lines, up to some tens of KiB.
const MAX_OUTPUT: u64 = 16 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(20);
/// How far back the attacks on a project are read, and the most alerts read for it. Each comes with
/// its events.
const ATTACK_DAYS: i64 = 7;
const MAX_ALERTS: usize = 100;
/// A longer name is not a host. The client of an attack writes it.
const MAX_HOST: usize = 253;
/// The bouncer whose pulls count, by the name it gives in its `User-Agent`. The others, such as a
/// firewall's, block nobody at Traefik.
const TRAEFIK_BOUNCER: &str = "Crowdsec-Bouncer-Traefik-Plugin";
/// The bouncer pulls every 60 seconds.
const PULL_LATE: SignedDuration = SignedDuration::from_mins(5);
const MAX_COMMENT: usize = 200;
const MAX_DAYS: u32 = 3650;

const MIDDLEWARES: Read = Read {
    group: "traefik.io",
    version: "v1alpha1",
    resource: "middlewares",
    kind: "Middleware",
};

/// How one step of the protection goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum ProtectionState {
    /// It works.
    Works,
    /// It runs, and has had nothing to do yet.
    Waiting,
    /// It does not run, or stopped.
    Stopped,
    /// The agents parsed none of the lines they read.
    NotUnderstood,
    /// The component's settings turn it off.
    Off,
    /// It could not be read.
    Unknown,
}

/// The agents that read Traefik's access log.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LogReading {
    /// How it goes.
    pub state: ProtectionState,
    /// The lines read since the agents started.
    pub lines: u64,
    /// The nodes whose access log an agent has to read.
    pub nodes: usize,
    /// How many of those agents answered.
    pub answered: usize,
}

/// The Traefik plugin that turns blocked addresses away.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Blocking {
    /// How it goes.
    pub state: ProtectionState,
    /// When it last asked CrowdSec whom to block.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_pull: Option<Timestamp>,
}

/// An address that CrowdSec blocks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BlockedAddress {
    /// The address or range, as CrowdSec saw it.
    pub address: String,
    /// The scenarios behind it (`crowdsecurity/http-probing`), the newest first.
    pub scenarios: Vec<String>,
    /// When the block ends.
    pub until: Timestamp,
    /// The two-letter code of its country, when CrowdSec knows it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub country: Option<String>,
}

/// An attack that CrowdSec saw.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SeenAttack {
    /// The address it came from.
    pub address: String,
    /// The scenario it matched.
    pub scenario: String,
    /// When CrowdSec reported it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<Timestamp>,
}

/// What CrowdSec decided.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Decisions {
    /// Whom it blocks now, the newest first.
    pub blocked: Vec<BlockedAddress>,
    /// There are more than `blocked` holds.
    pub more: bool,
    /// The latest attacks, the newest first.
    pub attacks: Vec<SeenAttack>,
}

/// CrowdSec as it works now.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CrowdSec {
    /// The first step: reading the visits.
    pub reading: LogReading,
    /// The last step: turning away whom CrowdSec decided to block.
    pub blocking: Blocking,
    /// The step between: absent while CrowdSec's local API does not run.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decisions: Option<Decisions>,
}

/// An address to let through.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AllowAddress {
    /// An IPv4 or IPv6 address, or a range (`203.0.113.0/24`).
    pub address: String,
    /// Why, for whoever reads CrowdSec's allowlist later.
    #[serde(default)]
    pub comment: String,
    /// For how many days; until someone removes it when absent.
    pub days: Option<u32>,
}

// What `cscli … -o json` writes. Only the fields read here.

#[derive(Deserialize)]
struct Alert {
    #[serde(default)]
    decisions: Option<Vec<Decision>>,
    scenario: String,
    source: Source,
    created_at: Option<Timestamp>,
}

#[derive(Deserialize)]
struct Source {
    #[serde(default)]
    cn: String,
    value: String,
}

#[derive(Deserialize)]
struct Decision {
    /// The time left, as Go writes a duration (`3h59m12s`).
    duration: SignedDuration,
    scenario: String,
    scope: String,
    value: String,
    #[serde(default)]
    simulated: bool,
}

/// An [`Alert`] with its events.
#[derive(Deserialize)]
struct EventfulAlert {
    #[serde(default)]
    decisions: Option<Vec<Decision>>,
    #[serde(default)]
    events: Option<Vec<Event>>,
    scenario: String,
    source: Source,
    created_at: Timestamp,
}

#[derive(Deserialize)]
struct Event {
    #[serde(default)]
    meta: Option<Vec<EventMeta>>,
}

#[derive(Deserialize)]
struct EventMeta {
    #[serde(default)]
    key: String,
    #[serde(default)]
    value: String,
}

#[derive(Deserialize)]
struct Bouncer {
    #[serde(rename = "type", default)]
    program: String,
    revoked: bool,
    last_pull: Option<Timestamp>,
}

#[derive(Deserialize)]
struct Metrics {
    acquisition: BTreeMap<String, SourceMetrics>,
}

#[derive(Deserialize)]
struct SourceMetrics {
    #[serde(default)]
    reads: u64,
    #[serde(default)]
    parsed: u64,
}

#[derive(Deserialize)]
struct Allowlist {
    name: String,
    items: Option<Vec<Exception>>,
}

#[derive(Deserialize)]
struct Exception {
    value: String,
    #[serde(default)]
    description: String,
    expiration: Option<Timestamp>,
}

#[derive(Deserialize)]
struct BouncerMiddleware {
    spec: BouncerMiddlewareSpec,
}

#[derive(Deserialize)]
struct BouncerMiddlewareSpec {
    plugin: BouncerPlugin,
}

#[derive(Deserialize)]
struct BouncerPlugin {
    #[serde(rename = "crowdsec-bouncer")]
    bouncer: BouncerSettings,
}

#[derive(Deserialize)]
struct BouncerSettings {
    #[serde(default)]
    enabled: bool,
}

/// Where `cscli` runs.
struct Place {
    pod: String,
    container: String,
}

/// The Pods of CrowdSec's part `part` (`lapi`, `agent`).
fn of_part<'a>(pods: &'a [Pod], part: &'a str) -> impl Iterator<Item = &'a Pod> {
    pods.iter().filter(move |pod| {
        let label = |key: &str| pod.metadata.labels.as_ref().and_then(|l| l.get(key));
        label("k8s-app").is_some_and(|app| app == "crowdsec")
            && label("type").is_some_and(|value| value == part)
    })
}

/// Where to run a command in `pod`: its first container; `None` while that is not ready.
fn place(pod: &Pod) -> Option<Place> {
    let container = &pod.spec.as_ref()?.containers.first()?.name;
    let statuses = pod.status.as_ref()?.container_statuses.as_ref()?;
    statuses
        .iter()
        .any(|status| &status.name == container && status.ready)
        .then_some(())?;
    Some(Place {
        pod: pod.metadata.name.clone()?,
        container: container.clone(),
    })
}

fn failed(detail: &str) -> ApiError {
    let mut problem = Problem::new(Kind::Conflict, detail);
    problem.summary = Message::new("crowdsec.failed").with("detail", detail);
    ApiError::from(problem)
}

/// Runs `cscli` with `arguments`; the process gets them as they are, never through a shell.
async fn cscli(
    cluster: &dyn Cluster,
    place: &Place,
    arguments: &[&str],
) -> Result<Vec<u8>, ApiError> {
    let command: Vec<&str> = std::iter::once("cscli")
        .chain(arguments.iter().copied())
        .collect();
    run(cluster, place, &command).await
}

/// What `command` writes in CrowdSec's Pod. It fails when it does not write all of it in time.
async fn run(cluster: &dyn Cluster, place: &Place, command: &[&str]) -> Result<Vec<u8>, ApiError> {
    let command: Vec<String> = command.iter().copied().map(ToOwned::to_owned).collect();
    let run = async {
        let ExecStream {
            input,
            output,
            error,
            exit,
        } = cluster
            .stream(NAMESPACE, &place.pod, &place.container, &command)
            .await
            .map_err(|e| {
                exec_refusal(read_problem(
                    e,
                    "what CrowdSec blocks",
                    exec_right(NAMESPACE, &place.pod),
                ))
            })?;
        drop(input);
        let mut out = Vec::new();
        // One more, to tell a cut answer from a whole one.
        let mut output = output.take(MAX_OUTPUT + 1);
        let whole = async {
            match output.read_to_end(&mut out).await {
                Ok(_) if out.len() as u64 > MAX_OUTPUT => {
                    Err(failed("CrowdSec's answer is over 16 MiB."))
                }
                Ok(_) => Ok(()),
                Err(error) => Err(failed(&error.to_string())),
            }
        };
        let ((), words) = futures_util::try_join!(whole, async { Ok(read_error(error).await) })?;
        match exit.await {
            ExitStatus::Exited(0) => Ok(out),
            ExitStatus::CommandNotFound => Err(failed(&format!(
                "The container has no {}.",
                command.first().map_or("command", String::as_str)
            ))),
            ExitStatus::Exited(_) | ExitStatus::Failed(_) => {
                Err(failed(String::from_utf8_lossy(&words).trim()))
            }
        }
    };
    tokio::time::timeout(TIMEOUT, run)
        .await
        .unwrap_or_else(|_elapsed| Err(failed("CrowdSec did not answer in time.")))
}

async fn read<T: DeserializeOwned>(
    cluster: &dyn Cluster,
    place: &Place,
    arguments: &[&str],
) -> Result<T, ApiError> {
    let arguments: Vec<&str> = arguments.iter().copied().chain(["-o", "json"]).collect();
    let out = cscli(cluster, place, &arguments).await?;
    serde_json::from_slice(&out).map_err(|e| failed(&e.to_string()))
}

async fn pods(cluster: &dyn Cluster, namespace: &str) -> Result<Vec<Pod>, ApiError> {
    cluster
        .list::<Pod>(Some(namespace))
        .await
        .map_err(|e| read_problem(e, "CrowdSec's Pods", list_of::<Pod>(Some(namespace))))
}

/// Merges the decisions by address: a second one for the same address only blocks it longer.
fn blocked(alerts: Vec<Alert>, now: Timestamp) -> Vec<BlockedAddress> {
    let mut all: Vec<BlockedAddress> = Vec::new();
    for alert in alerts {
        for decision in alert.decisions.unwrap_or_default() {
            let addressed = ["ip", "range"].contains(&decision.scope.to_lowercase().as_str());
            let Ok(until) = now.checked_add(decision.duration) else {
                continue;
            };
            if decision.simulated || !addressed || until <= now {
                continue;
            }
            if let Some(known) = all.iter_mut().find(|b| b.address == decision.value) {
                known.until = known.until.max(until);
                if !known.scenarios.contains(&decision.scenario) {
                    known.scenarios.push(decision.scenario);
                }
            } else {
                all.push(BlockedAddress {
                    address: decision.value,
                    scenarios: vec![decision.scenario],
                    until,
                    country: Some(alert.source.cn.clone()).filter(|c| !c.is_empty()),
                });
            }
        }
    }
    all
}

async fn decisions(
    cluster: &dyn Cluster,
    lapi: &Place,
    clock: fn() -> Timestamp,
) -> Result<Decisions, ApiError> {
    let (most, latest) = (MAX_BLOCKED.to_string(), MAX_ATTACKS.to_string());
    let active = ["decisions", "list", "--limit", &most];
    let seen = ["alerts", "list", "--limit", &latest];
    let (active, seen) = futures_util::try_join!(
        read::<Vec<Alert>>(cluster, lapi, &active),
        read::<Vec<Alert>>(cluster, lapi, &seen),
    )?;
    Ok(Decisions {
        more: active.len() >= MAX_BLOCKED,
        blocked: blocked(active, clock()),
        attacks: seen
            .into_iter()
            .map(|alert| SeenAttack {
                address: alert.source.value,
                scenario: alert.scenario,
                at: alert.created_at,
            })
            .collect(),
    })
}

/// Whether an agent reads the access log on every node that runs Traefik; the agents on the other
/// nodes have nothing to read.
async fn reading(cluster: &dyn Cluster, all: &[Pod]) -> Result<LogReading, ApiError> {
    let mut nodes = BTreeSet::new();
    for namespace in TRAEFIK_NAMESPACES {
        nodes.extend(
            pods(cluster, namespace)
                .await?
                .into_iter()
                .filter_map(|pod| {
                    let name = pod.metadata.name?;
                    (name.starts_with("traefik-") || name.starts_with("rke2-traefik-"))
                        .then_some(())?;
                    pod.spec?.node_name
                }),
        );
    }
    let agents: BTreeMap<&str, Place> = of_part(all, "agent")
        .filter_map(|pod| {
            let node = pod.spec.as_ref()?.node_name.as_deref()?;
            nodes.contains(node).then_some((node, place(pod)?))
        })
        .collect();
    let stopped = agents.is_empty() || agents.len() < nodes.len();
    let ask = async |agent: Place| read(cluster, &agent, &["metrics", "show", "acquisition"]).await;
    let answers: Vec<Result<Metrics, ApiError>> = futures_util::stream::iter(agents.into_values())
        .map(ask)
        .buffer_unordered(AT_ONCE)
        .collect()
        .await;
    let answered = answers.iter().flatten().count();
    let (lines, understood) = answers
        .iter()
        .flatten()
        .flat_map(|metrics| metrics.acquisition.values())
        .fold((0, false), |(lines, understood), source| {
            (lines + source.reads, understood || source.parsed > 0)
        });
    let state = match lines {
        _ if stopped => ProtectionState::Stopped,
        _ if answered < answers.len() => ProtectionState::Unknown,
        0 => ProtectionState::Waiting,
        _ if !understood => ProtectionState::NotUnderstood,
        _ => ProtectionState::Works,
    };
    Ok(LogReading {
        state,
        lines,
        nodes: nodes.len(),
        answered,
    })
}

/// Whether the bouncer's Middleware is on; its settings can turn it off.
async fn enabled(cluster: &dyn Cluster) -> Result<Option<bool>, ApiError> {
    let found = cluster
        .find_object(&MIDDLEWARES.resource(), Some(NAMESPACE), "bouncer")
        .await
        .map_err(|e| {
            let right = get_read(
                MIDDLEWARES.group,
                MIDDLEWARES.resource,
                Some(NAMESPACE),
                "bouncer",
            );
            read_problem(e, "CrowdSec's Middleware", right)
        })?;
    Ok(found.and_then(|object| {
        serde_json::from_value::<BouncerMiddleware>(object.data)
            .ok()
            .map(|middleware| middleware.spec.plugin.bouncer.enabled)
    }))
}

async fn blocking(
    cluster: &dyn Cluster,
    lapi: Option<&Place>,
    clock: fn() -> Timestamp,
) -> Result<Blocking, ApiError> {
    let enabled = enabled(cluster).await?;
    let bouncers: Vec<Bouncer> = match lapi {
        Some(lapi) => read(cluster, lapi, &["bouncers", "list"]).await?,
        None => Vec::new(),
    };
    let last_pull = bouncers
        .into_iter()
        .filter(|bouncer| !bouncer.revoked && bouncer.program == TRAEFIK_BOUNCER)
        .filter_map(|bouncer| bouncer.last_pull)
        .max();
    let state = match (enabled, last_pull) {
        (Some(false), _) => ProtectionState::Off,
        (None, _) => ProtectionState::Stopped,
        (Some(true), _) if lapi.is_none() => ProtectionState::Unknown,
        (Some(true), None) => ProtectionState::Waiting,
        (Some(true), Some(at)) if clock().duration_since(at) > PULL_LATE => {
            ProtectionState::Stopped
        }
        (Some(true), Some(_)) => ProtectionState::Works,
    };
    Ok(Blocking { state, last_pull })
}

/// The local API; `None` while it does not run, also when only the agents have Pods.
fn lapi(pods: &[Pod]) -> Result<Option<Place>, ApiError> {
    let absent = |part| of_part(pods, part).next().is_none();
    if absent("lapi") && absent("agent") {
        return Err(Problem::new(Kind::NotFound, "CrowdSec could not be found.").into());
    }
    Ok(of_part(pods, "lapi").find_map(place))
}

/// An attack with the hosts it was on.
pub(crate) struct Attack {
    /// The address it came from.
    pub(crate) address: String,
    /// The scenario it matched.
    pub(crate) scenario: String,
    /// When CrowdSec reported it.
    pub(crate) at: Timestamp,
    /// The hosts its requests named, in lower case. The client writes them.
    pub(crate) targets: BTreeSet<String>,
    /// Whether CrowdSec decided to block the address and Traefik follows. A simulated decision
    /// blocks nobody.
    pub(crate) blocked: bool,
}

/// The latest attacks.
pub(crate) struct Attacks {
    pub(crate) newest_first: Vec<Attack>,
    /// When the oldest of them was, when older ones of the same days were left out.
    pub(crate) since: Option<Timestamp>,
}

/// The attacks of the last [`ATTACK_DAYS`] days, at most the newest [`MAX_ALERTS`].
///
/// `timeout` ends the command in the Pod too: it goes on when only the connection ends. It is
/// BusyBox's or coreutils', by the image's variant [image].
///
/// [image]: https://github.com/crowdsecurity/crowdsec/blob/v1.8.3/build/docker/Dockerfile
///
/// # Errors
///
/// When CrowdSec is not installed, does not run or does not give a whole answer, or when the person
/// may not run a command in its Pod.
pub(crate) async fn attacks(cluster: &dyn Cluster, now: Timestamp) -> Result<Attacks, ApiError> {
    let lapi = lapi(&pods(cluster, NAMESPACE).await?)?
        .ok_or_else(|| failed("CrowdSec's local API does not run."))?;
    let (time, days, most) = (
        TIMEOUT.as_secs().to_string(),
        format!("{ATTACK_DAYS}d"),
        MAX_ALERTS.to_string(),
    );
    let command = [
        "timeout", "-s", "KILL", &time, "cscli", "alerts", "list", "--since", &days, "--limit",
        &most, "-o", "json",
    ];
    let (out, enabled) = futures_util::try_join!(run(cluster, &lapi, &command), enabled(cluster))?;
    let alerts: Option<Vec<EventfulAlert>> =
        serde_json::from_slice(&out).map_err(|e| failed(&e.to_string()))?;
    let newest_first: Vec<Attack> = alerts
        .unwrap_or_default()
        .into_iter()
        .map(|alert| attack(alert, enabled == Some(true)))
        .collect();
    let start = now - SignedDuration::from_hours(24 * ATTACK_DAYS);
    Ok(Attacks {
        since: newest_first
            .last()
            .filter(|_| newest_first.len() >= MAX_ALERTS)
            .map(|oldest| oldest.at)
            .filter(|at| *at > start),
        newest_first,
    })
}

/// `alert` as an attack; `follows` is whether Traefik follows CrowdSec's decisions now.
fn attack(alert: EventfulAlert, follows: bool) -> Attack {
    let targets = alert
        .events
        .into_iter()
        .flatten()
        .filter_map(|event| event.meta)
        .flatten()
        .filter(|meta| meta.key == "target_fqdn")
        .map(|meta| meta.value.trim_end_matches('.').to_ascii_lowercase())
        .filter(|host| !host.is_empty() && host.len() <= MAX_HOST)
        .collect();
    Attack {
        address: alert.source.value,
        scenario: alert.scenario,
        at: alert.created_at,
        targets,
        blocked: follows
            && alert
                .decisions
                .iter()
                .flatten()
                .any(|decision| !decision.simulated),
    }
}

/// Whether CrowdSec works, whom it blocks and why, read as the person.
#[utoipa::path(get, path = "/api/v1/cluster/components/crowdsec/state", tag = "cluster",
    operation_id = "getCrowdSec",
    responses((status = 200, body = CrowdSec), Problems<403>, Problems<404>, Problems<409>))]
pub(crate) async fn get(
    State(state): State<AppState>,
    Person(cluster): Person,
) -> Result<Json<CrowdSec>, ApiError> {
    let cluster = cluster.as_ref();
    let pods = pods(cluster, NAMESPACE).await?;
    let lapi = lapi(&pods)?;
    let decided = async {
        match &lapi {
            Some(lapi) => decisions(cluster, lapi, state.clock).await.map(Some),
            None => Ok(None),
        }
    };
    let (reading, blocking, decisions) = futures_util::try_join!(
        reading(cluster, &pods),
        blocking(cluster, lapi.as_ref(), state.clock),
        decided,
    )?;
    Ok(Json(CrowdSec {
        reading,
        blocking,
        decisions,
    }))
}

/// `address` as CrowdSec takes it, and whether it is a range.
fn parse(address: &str) -> Option<(String, bool)> {
    let address = address.trim();
    let Some((start, length)) = address.split_once('/') else {
        return Some((address.parse::<IpAddr>().ok()?.to_string(), false));
    };
    let start: IpAddr = start.parse().ok()?;
    let length: u8 = length.parse().ok()?;
    let most = if start.is_ipv4() { 32 } else { 128 };
    (1..=most)
        .contains(&length)
        .then(|| (format!("{start}/{length}"), true))
}

async fn add_exception(
    cluster: &dyn Cluster,
    lapi: &Place,
    address: &str,
    comment: &str,
    time: Option<&str>,
) -> Result<(), ApiError> {
    let mut add = vec!["allowlists", "add", ALLOWLIST, address, "-d", comment];
    if let Some(time) = time {
        add.extend(["-e", time]);
    }
    cscli(cluster, lapi, &add).await?;
    Ok(())
}

async fn restore_exception(
    cluster: &dyn Cluster,
    lapi: &Place,
    old: &Exception,
    now: Timestamp,
) -> Result<(), ApiError> {
    // Go's zero time means the exception never expires.
    let expires = old
        .expiration
        .filter(|t| *t != Timestamp::constant(-62_135_596_800, 0));
    if expires.is_some_and(|t| t <= now) {
        return Ok(());
    }
    let time = expires.map(|t| {
        let left = t.duration_since(now);
        if left.subsec_nanos() == 0 {
            format!("{}s", left.as_secs())
        } else {
            format!("{}ns", left.as_nanos())
        }
    });
    add_exception(cluster, lapi, &old.value, &old.description, time.as_deref()).await
}

/// Lets an address through: adds it to CrowdSec's allowlist, so that no scenario blocks it again,
/// and deletes the decisions against it. Traefik follows at its next pull, within a minute.
#[utoipa::path(post, path = "/api/v1/cluster/components/crowdsec/allow", tag = "cluster",
    operation_id = "allowAddress", request_body = AllowAddress,
    responses((status = 204, description = "CrowdSec lets the address through"),
              Problems<400>, Problems<403>, Problems<404>, Problems<409>))]
pub(crate) async fn allow(
    State(state): State<AppState>,
    Person(cluster): Person,
    Json(request): Json<AllowAddress>,
) -> Result<StatusCode, ApiError> {
    let refused = |detail: &str| ApiError::from(Problem::new(Kind::BadRequest, detail));
    let (address, range) = parse(&request.address)
        .ok_or_else(|| refused("The address is not an IPv4 or IPv6 address or range."))?;
    let comment = request.comment.trim();
    if comment.len() > MAX_COMMENT || comment.chars().any(char::is_control) {
        return Err(refused("The comment is one line of at most 200 bytes."));
    }
    if request
        .days
        .is_some_and(|days| !(1..=MAX_DAYS).contains(&days))
    {
        return Err(refused("The days are between 1 and 3650."));
    }
    let cluster = cluster.as_ref();
    let lapi = lapi(&pods(cluster, NAMESPACE).await?)?
        .ok_or_else(|| failed("CrowdSec's local API does not run."))?;
    let lists: Option<Vec<Allowlist>> = read(cluster, &lapi, &["allowlists", "list"]).await?;
    let list = lists.iter().flatten().find(|list| list.name == ALLOWLIST);
    if list.is_some() {
        // `add` skips an address the list already holds, also one whose time is over.
        cscli(
            cluster,
            &lapi,
            &["allowlists", "remove", ALLOWLIST, &address],
        )
        .await?;
    } else {
        let about = "Addresses let through in Zeabur";
        cscli(
            cluster,
            &lapi,
            &["allowlists", "create", ALLOWLIST, "-d", about],
        )
        .await?;
    }
    let time = request
        .days
        .map(|days| format!("{}h", days.saturating_mul(24)));
    if let Err(error) = add_exception(cluster, &lapi, &address, comment, time.as_deref()).await {
        let old = list
            .and_then(|l| l.items.as_ref())
            .and_then(|items| items.iter().find(|item| item.value == address));
        if let Some(old) = old
            && let Err(restore) = restore_exception(cluster, &lapi, old, (state.clock)()).await
        {
            let mut problem = Problem::new(
                Kind::Conflict,
                format!(
                    "{address} no longer has an exception. Unblock it again. {} ({})",
                    error.0.detail, restore.0.detail
                ),
            );
            problem.summary = Message::new("crowdsec.exceptionLost").with("address", address);
            "Unblock the address again.".clone_into(&mut problem.fix);
            problem.fix_key = Some(Message::new("crowdsec.exceptionLost.fix"));
            return Err(ApiError::from(problem));
        }
        return Err(error);
    }
    let which = if range { "--range" } else { "--ip" };
    cscli(cluster, &lapi, &["decisions", "delete", which, &address]).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crowdsec_without_its_local_api_is_stopped_not_absent() {
        let agent: Pod = serde_json::from_value(serde_json::json!({
            "metadata": {"name": "crowdsec-agent-x2x4z",
                         "labels": {"k8s-app": "crowdsec", "type": "agent"}},
        }))
        .unwrap();
        assert!(matches!(lapi(&[agent]), Ok(None)));
        assert!(lapi(&[]).is_err());
    }

    #[test]
    fn only_an_address_or_a_range_is_let_through() {
        assert_eq!(parse(" 203.0.113.7 "), Some(("203.0.113.7".into(), false)));
        assert_eq!(parse("2001:DB8::1"), Some(("2001:db8::1".into(), false)));
        assert_eq!(
            parse("203.0.113.0/24"),
            Some(("203.0.113.0/24".into(), true))
        );
        for refused in [
            "",
            "--all",
            "example.com",
            "0.0.0.0/0",
            "203.0.113.0/33",
            "::/0",
        ] {
            assert_eq!(parse(refused), None, "{refused}");
        }
    }
}
