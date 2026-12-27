//! Zeabur Builder: images built from a Git ref, from its `Build` and `BuildRun` objects
//! [builder].
//!
//! A `Build` follows a ref and keeps an image built from it; `status.latestImage` is the newest
//! successful one, `repository:tag@sha256:…`, and `spec.output.image` the repository it pushes
//! to when set (otherwise the controller's default registry, which only the first image shows).
//! A `BuildRun` is one build of one commit, labelled with its `Build`; its Job and pod are named
//! after it and live next to it.
//!
//! [builder]: https://github.com/zeabur-oss/builder

use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use k8s_openapi::jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use zeabur_builder_api::build::{Build, ConditionReason, NotifyType, SourceKind};
use zeabur_builder_api::build_run::{self, BuildRun};
pub use zeabur_builder_api::cluster_builder::{ClusterBuilder, ModelAuth, ModelSpec};
use zeabur_builder_api::cluster_builder::{Credential, Planner};
pub use zeabur_builder_api::common::SecretKeyRef;
use zeabur_builder_api::common::{Condition, ConditionStatus, ConditionType};
use zeabur_builder_api::{GROUP, annotations, labels};
use zeabur_model::adapters::images::tag;
use zeabur_model::readiness::{self, Condition as SentCondition, GenericStatus, Readiness};
use zeabur_model::{Health, placement};

use crate::{Module, Read, filled};

pub mod phases;

/// The module.
pub static MODULE: Module = Module {
    id: "zeabur-builder",
    component: Some("zeabur-builder"),
    capability: "builds",
    reads: &[BUILDS, BUILD_RUNS],
    http: &[],
};

/// `builder.zeabur.com/v1alpha1` `Build`, in the project's namespace.
pub const BUILDS: Read = Read {
    group: GROUP,
    version: "v1alpha1",
    resource: "builds",
    kind: "Build",
};

/// `builder.zeabur.com/v1alpha1` `BuildRun`, in the project's namespace.
pub const BUILD_RUNS: Read = Read {
    group: GROUP,
    version: "v1alpha1",
    resource: "buildruns",
    kind: "BuildRun",
};

/// `builder.zeabur.com/v1alpha1` `ClusterBuilder`, cluster-wide.
pub const CLUSTER_BUILDERS: Read = Read {
    group: GROUP,
    version: "v1alpha1",
    resource: "clusterbuilders",
    kind: "ClusterBuilder",
};

/// The `ClusterBuilder` whose model writes a Dockerfile.
pub const AGENT: &str = "agent";

/// The label a `BuildRun` and its pod carry with the `BuildRun`'s name.
pub const RUN_LABEL: &str = labels::BUILD_RUN;

/// A `Build`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[expect(clippy::struct_excessive_bools, reason = "each is a fact of its own")]
pub struct ZeaburBuilderBuild {
    /// Its name.
    pub name: String,
    /// The repository it pushes to, without tag or digest; unknown until the first image when
    /// the controller's default registry is used.
    pub repository: Option<String>,
    /// The Git repository; none for an uploaded folder.
    pub git_url: Option<String>,
    /// Built from an uploaded folder (`spec.source.type: archive`) instead of a Git ref.
    pub archive: bool,
    /// The uploaded folder's manifest digest, once it is named.
    pub archive_digest: Option<String>,
    /// An uploaded folder not yet named: the `Build` waits for its upload.
    pub awaiting_upload: bool,
    /// The upload token request the controller last answered
    /// (`status.uploadToken.request`).
    pub upload_request: Option<String>,
    /// When that upload token expires.
    pub upload_expires_at: Option<Timestamp>,
    /// The branch or tag it follows; `HEAD` (or none) follows the repository's default branch.
    pub git_ref: Option<String>,
    /// The ref the newest commit came from, such as `refs/heads/master`, when the controller
    /// reports it.
    pub resolved_ref: Option<String>,
    /// The Secret it reads the repository's credentials from.
    pub credentials: Option<BuildCredentials>,
    /// How it reads the repository; none for an uploaded folder.
    pub access: Option<BuildGitAccess>,
    /// The GitHub App installation that reads this source.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub installation_id: Option<i64>,
    /// The build context inside the repository or folder; none for its root.
    pub context_dir: Option<String>,
    /// The Dockerfile, relative to the context; none for `Dockerfile`.
    pub dockerfile: Option<String>,
    /// The build variables, by name. A literal value is left out.
    pub env: Vec<ZeaburBuilderEnv>,
    /// The `ClusterBuilder`.
    pub builder: Option<String>,
    /// Whether builds are paused.
    pub suspended: bool,
    /// The newest successful image, `repository:tag@sha256:…`.
    pub latest_image: Option<String>,
    /// The ports that image declares, `3000/tcp` each (`status.exposedPorts`); none when it
    /// declares none.
    pub exposed_ports: Option<Vec<String>>,
    /// The commit it was built from.
    pub latest_revision: Option<String>,
    /// The commit the ref points at.
    pub remote_revision: Option<String>,
    /// Its kstatus readiness.
    pub readiness: Readiness,
    /// Its `status.conditions`, as the controller writes them.
    pub conditions: Vec<SentCondition>,
    /// Why it cannot build: `SourceReady` or `BuilderReady` when `False`.
    pub problem: Option<ZeaburBuilderProblem>,
    /// The Keel webhooks it tells of new images.
    pub keel_webhooks: Vec<String>,
    /// The value of the rebuild annotation, when set.
    pub rebuild_requested: Option<String>,
    /// `builder.zeabur.com/plan: fresh` is set: every run asks the model for a new Dockerfile.
    #[serde(default)]
    pub fresh_plan: bool,
}

/// A build variable of a `Build`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ZeaburBuilderEnv {
    /// The name.
    pub name: String,
    /// The Secret the value comes from; none for a literal value.
    pub secret_name: Option<String>,
    /// The key in that Secret.
    pub key: Option<String>,
}

fn env(build: &Build) -> Vec<ZeaburBuilderEnv> {
    build
        .spec
        .env
        .iter()
        .map(|e| {
            let from = e.value_from.as_ref().map(|v| &v.secret_key_ref);
            ZeaburBuilderEnv {
                name: e.name.clone(),
                secret_name: from.and_then(|r| filled(Some(&r.name))),
                key: from.and_then(|r| filled(Some(&r.key))),
            }
        })
        .collect()
}

/// A `Build` that cannot build: the ref cannot be resolved (`SourceReady`) or its
/// `ClusterBuilder` is missing (`BuilderReady`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ZeaburBuilderProblem {
    /// `SourceReady` or `BuilderReady`.
    pub condition: String,
    /// The controller's reason, such as `RefNotFound`, `AuthFailed` or `HostKeyMismatch`.
    pub reason: Option<String>,
    /// The controller's message.
    pub message: Option<String>,
    /// When the condition turned `False`.
    pub started_at: Option<Timestamp>,
    /// Whether it needs someone to act. Only `ResolveFailed` (a timeout or a server error) may
    /// clear by itself, so it counts once it has lasted [`TRANSIENT`].
    pub lasting: bool,
}

/// How long a `ResolveFailed` may last before it counts as a failure.
pub const TRANSIENT: SignedDuration = SignedDuration::from_mins(5);

const fn awaiting_upload(build: &Build) -> bool {
    matches!(&build.spec.source.kind, SourceKind::Archive { archive } if archive.digest.is_none())
}

/// The `Build`'s condition of type `kind`.
fn condition(build: &Build, kind: ConditionType) -> Option<&Condition> {
    build
        .status
        .as_ref()
        .and_then(|s| s.conditions.iter().find(|c| c.kind == kind))
}

fn problem(build: &Build, now: Option<Timestamp>) -> Option<ZeaburBuilderProblem> {
    let waiting = ConditionReason::WaitingForUpload.to_string();
    let transient = ConditionReason::ResolveFailed.to_string();
    [ConditionType::SourceReady, ConditionType::BuilderReady]
        .into_iter()
        .find_map(|kind| {
            let found = condition(build, kind)
                .filter(|c| c.status == ConditionStatus::False && c.reason != waiting)?;
            let since = Some(found.last_transition_time);
            let lasting = found.reason != transient
                || match (now, since) {
                    (Some(now), Some(since)) => now.duration_since(since) >= TRANSIENT,
                    _ => true,
                };
            Some(ZeaburBuilderProblem {
                condition: written(kind).unwrap_or_default(),
                reason: filled(Some(&found.reason)),
                message: filled(Some(&found.message)),
                started_at: since,
                lasting,
            })
        })
}

/// A `BuildRun`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ZeaburBuilderRun {
    /// Its name, also its Job's and its pod's label.
    pub name: String,
    /// The `Build`.
    pub build: String,
    /// The commit.
    pub revision: Option<String>,
    /// The ref the commit came from, such as `refs/heads/master`.
    pub git_ref: Option<String>,
    /// `webhook`, `poll` or `manual`.
    pub trigger: Option<String>,
    /// `Pending`, `Planning`, `Building`, `Succeeded`, `Failed` or `Cancelled`.
    pub phase: Option<String>,
    /// Why it waits or failed.
    pub reason: Option<String>,
    /// Details, at most 1 KiB of the Job's output.
    pub message: Option<String>,
    /// When it was created.
    pub created_at: Option<Timestamp>,
    /// When it started.
    pub started_at: Option<Timestamp>,
    /// When it finished.
    pub finished_at: Option<Timestamp>,
    /// The tags pushed.
    pub tags: Vec<String>,
    /// The pushed manifest's digest.
    pub digest: Option<String>,
    /// What the `agent` builder's planner reported (`status.plan`); none for another builder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<PlanReport>,
    /// How many build steps it ran and how many of them came from the cache, once it finished.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_stats: Option<CacheStats>,
}

/// A finished run's build steps (`status.cacheStats`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CacheStats {
    /// Distinct steps.
    pub total: u32,
    /// Steps answered from the cache.
    pub cached: u32,
}

/// What the `agent` builder's planner reported for a run: where the Dockerfile came from, or why
/// it stopped, and what the model used.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(default, rename_all = "camelCase")]
pub struct PlanReport {
    /// `repository` (the repository's own), `previous` (the Dockerfile an earlier run saved) or
    /// `agent` (the model wrote it in this run); none when it stopped.
    pub dockerfile: Option<String>,
    /// Why it stopped without a Dockerfile, such as `ModelKeyMissing` or `NoAppFound`.
    pub stopped: Option<String>,
    /// What the person must do, when it stopped.
    pub detail: Option<String>,
    /// The model's API refused the key.
    pub key_refused: bool,
    /// The model's API has no model of the name the builder asked for.
    pub model_unknown: bool,
    /// Whether the model was called.
    pub model_called: bool,
    /// Input tokens over every model call.
    pub input_tokens: u64,
    /// Output tokens over every model call.
    pub output_tokens: u64,
    /// The port the app listens on, when the model wrote the Dockerfile.
    pub port: Option<u16>,
    /// The language, such as `Node.js`.
    pub language: Option<String>,
    /// Its version, such as `24.9`.
    pub version: Option<String>,
    /// Variables the build reads.
    pub build_variables: Vec<String>,
    /// Variables the app reads when it starts.
    pub runtime_variables: Vec<String>,
}

/// The `agent` `ClusterBuilder`: whether it builds, and how its runs sign in to the model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AgentBuilder {
    /// What its status dot shows; the controller always writes `Ready`.
    pub health: Health,
    /// Its kstatus readiness.
    pub readiness: Readiness,
    /// Its `status.conditions`, as the controller writes them.
    pub conditions: Vec<SentCondition>,
    /// The model provider, such as `anthropic`.
    pub provider: Option<String>,
    /// The model, such as `claude-opus-5-6`.
    pub model: Option<String>,
    /// What each project whose services build with it needs, to sign in to the model.
    pub credential: Option<AgentCredential>,
}

/// What a project needs for the `agent` builder's runs to sign in to the model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", tag = "type")]
pub enum AgentCredential {
    /// A Secret with the API key.
    #[serde(rename_all = "camelCase")]
    Secret {
        /// The Secret.
        name: String,
        /// Its key.
        key: String,
    },
    /// A ServiceAccount whose token the provider exchanges for an access token.
    #[serde(rename_all = "camelCase")]
    ServiceAccount {
        /// The ServiceAccount.
        name: String,
    },
}

/// The model that plans for `builder`; none when no agent plans.
#[must_use]
pub const fn agent_model(builder: &ClusterBuilder) -> Option<&ModelSpec> {
    match &builder.spec.planner {
        Planner::Agent { agent } => Some(&agent.model),
        Planner::Dockerfile | Planner::Railpack { .. } => None,
    }
}

/// The `agent` `ClusterBuilder` among `objects`; none when nobody set it up, or when it does not
/// plan with an agent.
#[must_use]
pub fn agent_builder(objects: &[ClusterBuilder]) -> Option<AgentBuilder> {
    let builder = objects
        .iter()
        .find(|o| o.metadata.name.as_deref() == Some(AGENT))?;
    let model = agent_model(builder)?;
    let credential = match model.auth.credential() {
        Credential::Secret(key) => AgentCredential::Secret {
            name: key.name.clone(),
            key: key.key.clone(),
        },
        Credential::ServiceAccount(name) => AgentCredential::ServiceAccount {
            name: name.to_owned(),
        },
    };
    let reported = builder.status.as_ref().map_or(&[][..], |s| &s.conditions);
    let observed = reported
        .iter()
        .find(|c| c.kind == ConditionType::Ready)
        .and_then(|c| c.observed_generation);
    let (readiness, mut conditions) = kstatus(&builder.metadata, observed.or(Some(0)), reported);
    if builder.metadata.generation.is_some() && builder.metadata.generation != observed {
        conditions.retain(|c| c.type_ != "Ready");
    }
    Some(AgentBuilder {
        health: placement::health_once_ready(Some(readiness)),
        readiness,
        conditions,
        provider: filled(Some(&model.provider)),
        model: filled(Some(&model.model)),
        credential: Some(credential),
    })
}

/// Whether a planner that stopped for its model was refused by the API's sign-in. `ModelFailed`
/// also stands for a wrong model name or a spent quota, so the answer's status tells. Gemini
/// answers a bad key with 400 and a reason of its own.
fn key_refused(stopped: Option<&str>, detail: Option<&str>) -> bool {
    stopped == Some("ModelFailed")
        && detail.is_some_and(|detail| {
            ["status 401", "status 403", "API_KEY_INVALID"]
                .iter()
                .any(|answer| detail.contains(answer))
        })
}

/// Whether a planner that stopped for its model asked for one the API does not have. An address
/// that is wrong also answers 404, without a word on the model.
fn model_unknown(stopped: Option<&str>, detail: Option<&str>) -> bool {
    stopped == Some("ModelFailed")
        && detail.is_some_and(|detail| {
            detail.contains("status 404") && detail.to_ascii_lowercase().contains("model")
        })
}

impl From<build_run::PlanReport> for PlanReport {
    fn from(report: build_run::PlanReport) -> Self {
        let stopped = report.stopped.and_then(written);
        let detail = report.detail.filter(|d| !d.is_empty());
        Self {
            dockerfile: report.dockerfile.and_then(written),
            key_refused: key_refused(stopped.as_deref(), detail.as_deref()),
            model_unknown: model_unknown(stopped.as_deref(), detail.as_deref()),
            stopped,
            detail,
            model_called: report.model_called,
            input_tokens: u64::try_from(report.input_tokens).unwrap_or_default(),
            output_tokens: u64::try_from(report.output_tokens).unwrap_or_default(),
            port: report.port.and_then(|p| u16::try_from(p).ok()),
            language: filled(Some(&report.language)),
            version: filled(Some(&report.version)),
            build_variables: report.build_variables,
            runtime_variables: report.runtime_variables,
        }
    }
}

/// How a `Build` reads its Git repository.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum BuildGitAccess {
    /// Through a GitHub App installation.
    GithubApp,
    /// Over HTTP or HTTPS with no credentials.
    Public,
    /// Over HTTP or HTTPS with a token or password in a Secret.
    Token,
    /// Over SSH, with a deploy key.
    DeployKey,
}

fn access_of(url: Option<&str>, credentials: bool) -> Option<BuildGitAccess> {
    let url = url?.trim();
    let web = ["http:", "https:"].iter().any(|scheme| {
        url.get(..scheme.len())
            .is_some_and(|s| s.eq_ignore_ascii_case(scheme))
    });
    Some(if !web {
        BuildGitAccess::DeployKey
    } else if credentials {
        BuildGitAccess::Token
    } else {
        BuildGitAccess::Public
    })
}

/// The Secret a `Build` reads its repository's credentials from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct BuildCredentials {
    /// Its name.
    pub name: String,
    /// Whether it is the one Zeabur made for this `Build` (`<name>-git`), which goes with it.
    pub own: bool,
}

/// The Secret Zeabur makes for a `Build`'s repository credentials.
#[must_use]
pub fn credentials_name(build: &str) -> String {
    format!("{build}-git")
}

/// How a value of Zeabur Builder's types is written in its objects, such as `Succeeded`.
fn written<T: Serialize>(value: T) -> Option<String> {
    crate::wire_name(&value)
}

/// The kstatus readiness of a builder object by the generic rule, and its conditions as the API
/// sends them. A condition of a type this version does not know is left out: the typed read lost
/// its name.
fn kstatus(
    metadata: &ObjectMeta,
    observed_generation: Option<i64>,
    conditions: &[Condition],
) -> (Readiness, Vec<SentCondition>) {
    let status = GenericStatus {
        observed_generation,
        conditions: conditions
            .iter()
            .filter(|c| c.kind != ConditionType::Unknown)
            .filter_map(|c| {
                Some(SentCondition {
                    type_: written(c.kind)?,
                    status: written(c.status)?,
                    reason: filled(Some(&c.reason)),
                    message: filled(Some(&c.message)),
                    last_transition_time: Some(c.last_transition_time),
                })
            })
            .collect(),
    };
    (
        readiness::generic(metadata, &status).readiness,
        status.conditions,
    )
}

/// The `Build`s, sorted by name, read at `now` (see [`ZeaburBuilderProblem::lasting`]).
#[must_use]
pub fn builds(objects: &[Build], now: Option<Timestamp>) -> Vec<ZeaburBuilderBuild> {
    let mut out: Vec<ZeaburBuilderBuild> =
        objects.iter().map(|build| read_build(build, now)).collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

fn read_build(build: &Build, now: Option<Timestamp>) -> ZeaburBuilderBuild {
    let (spec, status) = (&build.spec, build.status.clone().unwrap_or_default());
    let source = &spec.source;
    let git = source.git();
    let archive = match &source.kind {
        SourceKind::Archive { archive } => Some(archive),
        SourceKind::Git { .. } => None,
    };
    let latest_image = filled(status.latest_image.as_ref());
    let (readiness, conditions) = kstatus(
        &build.metadata,
        status.observed_generation,
        &status.conditions,
    );
    let name = build.metadata.name.clone().unwrap_or_default();
    let credentials = source
        .credentials_ref()
        .and_then(|c| filled(Some(&c.name)))
        .map(|secret| BuildCredentials {
            own: secret == credentials_name(&name),
            name: secret,
        });
    let upload_token = status.upload_token.as_ref();
    let text = |value: Option<&str>| value.filter(|v| !v.is_empty()).map(str::to_owned);
    let git_url = git.and_then(|g| filled(Some(&g.url)));
    let installation_id = source.github_app().map(|app| app.installation_id);
    ZeaburBuilderBuild {
        installation_id,
        access: installation_id.map_or_else(
            || access_of(git_url.as_deref(), credentials.is_some()),
            |_| Some(BuildGitAccess::GithubApp),
        ),
        credentials,
        name,
        repository: spec
            .output
            .as_ref()
            .and_then(|o| filled(o.image.as_ref()))
            .or_else(|| latest_image.clone())
            .as_deref()
            .map(zeabur_graph::builds::repository),
        git_url,
        git_ref: git.and_then(|g| filled(Some(&g.git_ref))),
        resolved_ref: filled(status.resolved_ref.as_ref()),
        archive: archive.is_some(),
        archive_digest: filled(archive.and_then(|a| a.digest.as_ref())),
        awaiting_upload: awaiting_upload(build),
        upload_request: upload_token.and_then(|t| filled(Some(&t.request))),
        upload_expires_at: upload_token.map(|t| t.expires_at),
        context_dir: text(source.context_dir.as_deref()),
        dockerfile: text(source.dockerfile.as_deref()),
        env: env(build),
        builder: filled(Some(&spec.builder_ref)),
        suspended: spec.suspend,
        latest_image,
        exposed_ports: (!status.exposed_ports.is_empty()).then(|| status.exposed_ports.clone()),
        latest_revision: filled(status.latest_revision.as_ref()),
        remote_revision: filled(status.remote_revision.as_ref()),
        readiness,
        conditions,
        problem: problem(build, now),
        keel_webhooks: spec
            .notify
            .iter()
            .filter(|t| match t.kind {
                NotifyType::Keel => true,
            })
            .map(|t| t.url.clone())
            .collect(),
        rebuild_requested: build
            .metadata
            .annotations
            .as_ref()
            .and_then(|a| a.get(annotations::REBUILD).cloned()),
        fresh_plan: build
            .metadata
            .annotations
            .as_ref()
            .and_then(|a| a.get(annotations::PLAN))
            .is_some_and(|v| v == annotations::PLAN_FRESH),
    }
}

/// The `BuildRun`s, newest first.
#[must_use]
pub fn runs(objects: &[BuildRun]) -> Vec<ZeaburBuilderRun> {
    // Sequence numbers belong to one Build. Group timestamp ties by Build before
    // comparing attempts, so the order stays transitive across the whole project.
    let mut ordered: Vec<_> = objects.iter().collect();
    ordered.sort_unstable_by(|a, b| {
        b.metadata
            .creation_timestamp
            .cmp(&a.metadata.creation_timestamp)
            .then_with(|| a.spec.build_ref.cmp(&b.spec.build_ref))
            .then_with(|| build_run::creation_order(b).cmp(&build_run::creation_order(a)))
    });
    ordered
        .into_iter()
        .cloned()
        .filter_map(|run| {
            let BuildRun {
                metadata,
                spec,
                status,
            } = run;
            let status = status.unwrap_or_default();
            Some(ZeaburBuilderRun {
                name: metadata.name?,
                build: filled(Some(&spec.build_ref))?,
                revision: filled(Some(&spec.revision)),
                git_ref: filled(spec.git_ref.as_ref()),
                trigger: spec.trigger.and_then(written),
                phase: status.phase.and_then(written),
                reason: status.reason.and_then(written),
                message: filled(status.message.as_ref()),
                created_at: metadata.creation_timestamp.map(|t| t.0),
                started_at: status.start_time,
                finished_at: status.completion_time,
                tags: status.tags,
                digest: filled(status.image_digest.as_ref()),
                plan: status.plan.map(PlanReport::from),
                cache_stats: status.cache_stats.map(|c| CacheStats {
                    total: u32::try_from(c.total).unwrap_or_default(),
                    cached: u32::try_from(c.cached).unwrap_or_default(),
                }),
            })
        })
        .collect()
}

/// Whether `image` is `build`'s newest: the same digest, or the same tag when either has none.
#[must_use]
pub fn runs_latest(image: &str, build: &ZeaburBuilderBuild) -> bool {
    let Some(latest) = build.latest_image.as_deref() else {
        return false;
    };
    let digest = |image: &str| image.split_once('@').map(|(_, digest)| digest.to_owned());
    if let (Some(have), Some(want)) = (digest(image), digest(latest)) {
        return have == want;
    }
    tag(image).is_some() && tag(image) == tag(latest)
}

/// The reason a service shows when the build of its image failed.
pub const BUILD_FAILED: &str = "BuildFailed";

/// Gives a service that runs a `Build`'s image the build's status when it matters, and returns the
/// `Build` when it failed.
///
/// A container runs a `Build`'s image when the repositories match the `Build`'s own
/// (`spec.output.image`). The build has failed when the newest run failed, or nothing runs and the
/// `Build` is not ready or has a lasting [`ZeaburBuilderProblem`]. A `Build` that waits for its
/// folder to be uploaded has not failed.
///
/// Only a service waiting on the pending image with no ready replicas takes the build's status
/// and drops its diagnoses. A failed build warns while the earlier image still serves.
pub fn built_image<'a>(
    service: &mut zeabur_model::Service,
    builds: &'a [ZeaburBuilderBuild],
    runs: &[ZeaburBuilderRun],
) -> Option<&'a ZeaburBuilderBuild> {
    let (container, build) = service.containers.iter().find_map(|c| {
        let name = service.build_sources.get(&c.name)?.build.as_deref()?;
        Some((c, builds.iter().find(|b| b.name == name)?))
    })?;
    let newest = runs.iter().find(|run| run.build == build.name);
    let running = newest.is_some_and(|run| {
        !matches!(
            run.phase.as_deref(),
            Some("Succeeded" | "Failed" | "Cancelled")
        )
    });
    let failed = newest.is_some_and(|run| run.phase.as_deref() == Some("Failed"))
        || (!running
            && !build.awaiting_upload
            && (build
                .conditions
                .iter()
                .any(|c| c.type_ == "Ready" && c.status == "False")
                || build.problem.as_ref().is_some_and(|p| p.lasting)));
    let build_failed = |health, word| zeabur_model::ServiceStatus {
        health,
        word,
        reason: Some(BUILD_FAILED.to_owned()),
        cause: Some(zeabur_model::PodCause::BuildFailed),
    };
    let serving = service.workload.replicas.is_some_and(|r| r.ready > 0);
    let pending = container.image.as_deref().is_some_and(|image| {
        !image.contains('@')
            && tag(image) == Some(zeabur_graph::builds::PENDING_TAG)
            && build.repository.as_deref() == Some(zeabur_graph::builds::repository(image).as_str())
    });
    if build.latest_image.is_some() || serving || !pending {
        if failed && service.status.health != Health::Fail {
            let health = if serving { Health::Warn } else { Health::Fail };
            service.status = build_failed(health, zeabur_model::StatusWord::RolloutStuck);
        }
        return failed.then_some(build);
    }
    if build.suspended && !running && !failed {
        return None;
    }
    service.status = if failed {
        build_failed(Health::Fail, zeabur_model::StatusWord::Failed)
    } else if build.awaiting_upload && !running {
        zeabur_model::ServiceStatus {
            health: Health::Idle,
            word: zeabur_model::StatusWord::WaitingUpload,
            reason: None,
            cause: None,
        }
    } else {
        zeabur_model::ServiceStatus {
            health: Health::Progress,
            word: zeabur_model::StatusWord::Building,
            reason: None,
            cause: None,
        }
    };
    service.diagnoses.clear();
    failed.then_some(build)
}

#[cfg(test)]
mod tests {
    use zeabur_kube::DynamicObject;
    use zeabur_model::adapters::images::repository;
    use zeabur_model::readiness::Reason;

    use super::*;

    #[test]
    fn a_build_and_a_cluster_builder_send_their_readiness_and_conditions_as_written() {
        for (conditions, readiness) in crate::cases::conditions() {
            let status = crate::cases::with(serde_json::json!({}), conditions.as_ref());
            let build: Build = object(serde_json::json!({
                "apiVersion": "builder.zeabur.com/v1alpha1", "kind": "Build",
                "metadata": {"name": "web", "namespace": "demo"},
                "spec": {"builderRef": "railpack",
                    "source": {"type": "git", "git": {"url": "https://example.com/acme/web"}}},
                "status": status
            }));
            let found = &builds(&[build], None)[0];
            assert_eq!((found.readiness.status, found.readiness.reason), readiness);
            assert_eq!(found.conditions, crate::cases::sent(conditions.as_ref()));
            let agent: ClusterBuilder = object(serde_json::json!({
                "apiVersion": "builder.zeabur.com/v1alpha1", "kind": "ClusterBuilder",
                "metadata": {"name": "agent"},
                "spec": {"type": "agent", "agent": {"image": "planner:1", "model": {
                    "provider": "anthropic", "model": "claude-opus-5-6",
                    "auth": {"type": "apiKey", "apiKey": {"name": "model", "key": "anthropic"}}}},
                    "frontend": {"type": "dockerfile.v0"}},
                "status": status
            }));
            let found = agent_builder(&[agent]).unwrap();
            assert_eq!((found.readiness.status, found.readiness.reason), readiness);
            assert_eq!(found.conditions, crate::cases::sent(conditions.as_ref()));
        }
    }

    #[test]
    fn a_condition_type_this_version_does_not_know_is_left_out() {
        let build: Build = object(serde_json::json!({
            "apiVersion": "builder.zeabur.com/v1alpha1", "kind": "Build",
            "metadata": {"name": "web", "namespace": "demo"},
            "spec": {"builderRef": "railpack",
                "source": {"type": "git", "git": {"url": "https://example.com/acme/web"}}},
            "status": {"conditions": [{"type": "Mirrored", "status": "True", "reason": "Done",
                "lastTransitionTime": "2026-10-23T08:00:00Z"}]}
        }));
        assert_eq!(builds(&[build], None)[0].conditions, []);
    }

    fn object<K: serde::de::DeserializeOwned>(value: serde_json::Value) -> K {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn repository_drops_tag_and_digest_but_not_a_port() {
        assert_eq!(
            repository("zot.zot.svc:5000/demo/web:main-1-abc@sha256:00"),
            "zot.zot.svc:5000/demo/web"
        );
        assert_eq!(
            repository("zot.zot.svc:5000/demo/web"),
            "zot.zot.svc:5000/demo/web"
        );
        assert_eq!(repository("nginx:1.27"), "nginx");
        assert_eq!(repository("nginx@sha256:00"), "nginx");
    }

    #[test]
    fn build_options_show_variable_names_but_never_a_literal_value() {
        let build = object(serde_json::json!({
            "apiVersion": "builder.zeabur.com/v1alpha1", "kind": "Build",
            "metadata": {"name": "web", "namespace": "demo"},
            "spec": {"builderRef": "dockerfile",
                "source": {"type": "git", "git": {"url": "https://example.com/acme/web"},
                    "contextDir": "apps/web", "dockerfile": "Dockerfile.prod"},
                "env": [{"name": "NODE_ENV", "value": "production"},
                        {"name": "NPM_TOKEN", "valueFrom": {"secretKeyRef":
                            {"name": "web-build-env", "key": "NPM_TOKEN"}}}]}
        }));
        let found = builds(&[build], None);
        assert_eq!(found[0].context_dir.as_deref(), Some("apps/web"));
        assert_eq!(found[0].dockerfile.as_deref(), Some("Dockerfile.prod"));
        assert_eq!(
            found[0].env,
            [
                ZeaburBuilderEnv {
                    name: "NODE_ENV".to_owned(),
                    secret_name: None,
                    key: None
                },
                ZeaburBuilderEnv {
                    name: "NPM_TOKEN".to_owned(),
                    secret_name: Some("web-build-env".to_owned()),
                    key: Some("NPM_TOKEN".to_owned()),
                },
            ]
        );
        assert!(
            !serde_json::to_string(&found[0])
                .unwrap()
                .contains("production")
        );
    }

    #[test]
    fn git_sources_keep_their_app_installation() {
        let build = object(serde_json::json!({
            "apiVersion":"builder.zeabur.com/v1alpha1","kind":"Build","metadata":{"name":"site"},
            "spec":{"builderRef":"dockerfile","source":{"type":"git","git":{
                "url":"https://github.com/acme/site.git","githubApp":{"installationId":42}
            }}}
        }));
        let read = read_build(&build, None);
        assert_eq!(read.access, Some(BuildGitAccess::GithubApp));
        assert_eq!(read.installation_id, Some(42));
    }

    #[test]
    fn suspended_builds_leave_service_health_alone() {
        let build = object(serde_json::json!({"metadata":{"name":"web"},
            "spec":{"suspend":true,"builderRef":"dockerfile","output":{"image":"r/web"},
            "source":{"type":"git","git":{"url":"https://github.com/acme/site.git"}}}}));
        let mut snapshot = zeabur_graph::Snapshot::default();
        snapshot.insert(serde_json::json!({"apiVersion":"apps/v1","kind":"Deployment","metadata":{"name":"web"},
          "spec":{"selector":{},"template":{"spec":{"containers":[{"name":"web","image":"r/web:pending"}]}}}})).unwrap();
        let mut service = zeabur_graph::project(&snapshot).services.pop().unwrap();
        service.build_sources.insert(
            "web".to_owned(),
            zeabur_model::BuildSourceMatch {
                candidates: vec!["web".to_owned()],
                build: Some("web".to_owned()),
                reason: Some(zeabur_model::BuildMatchReason::Repository),
            },
        );
        let status = service.status.clone();
        let mut builds = builds(&[build], None);
        assert!(built_image(&mut service, &builds, &[]).is_none());
        assert_eq!(service.status, status);
        builds[0].suspended = false;
        built_image(&mut service, &builds, &[]);
        assert_eq!(service.status.word, zeabur_model::StatusWord::Building);
    }

    #[test]
    fn a_build_says_how_it_reads_its_repository() {
        assert_eq!(access_of(None, false), None);
        assert_eq!(
            access_of(Some("https://h/a"), false),
            Some(BuildGitAccess::Public)
        );
        assert_eq!(
            access_of(Some("HTTP://h/a"), true),
            Some(BuildGitAccess::Token)
        );
        assert_eq!(
            access_of(Some("git@h:a/b"), true),
            Some(BuildGitAccess::DeployKey)
        );
        assert_eq!(
            access_of(Some("ssh://git@h/a"), false),
            Some(BuildGitAccess::DeployKey)
        );
    }

    #[test]
    fn only_the_secret_made_for_a_build_is_its_own() {
        let build = |name: &str, secret: &str| {
            object(serde_json::json!({
                "apiVersion": "builder.zeabur.com/v1alpha1", "kind": "Build",
                "metadata": {"name": name, "namespace": "demo"},
                "spec": {"builderRef": "dockerfile",
                    "source": {"type": "git", "git": {"url": "ssh://git@example.com/acme/web",
                        "credentialsRef": {"name": secret}}}}
            }))
        };
        let found = builds(&[build("api", "shared-git"), build("web", "web-git")], None);
        let own = |b: &ZeaburBuilderBuild| b.credentials.as_ref().map(|c| c.own);
        assert_eq!(own(&found[0]), Some(false));
        assert_eq!(own(&found[1]), Some(true));
    }

    #[test]
    fn a_build_waiting_for_its_folder_has_not_failed() {
        let build = object(serde_json::json!({
            "apiVersion": "builder.zeabur.com/v1alpha1", "kind": "Build",
            "metadata": {"name": "site", "namespace": "demo"},
            "spec": {"builderRef": "railpack", "source": {"type": "archive", "archive": {}},
                "output": {"image": "zot:5000/demo/site"}},
            "status": {"uploadToken": {"request": "u1", "secretName": "site-upload",
                    "expiresAt": "2026-10-23T08:15:00Z"},
                "conditions": [
                    {"type": "SourceReady", "status": "False", "reason": "WaitingForUpload",
                        "lastTransitionTime": "2026-10-23T08:00:00Z"},
                    {"type": "Ready", "status": "False", "reason": "NotBuilt",
                        "lastTransitionTime": "2026-10-23T08:00:00Z"}]}
        }));
        let found = builds(&[build], None);
        assert!(found[0].archive && found[0].awaiting_upload);
        assert_eq!(found[0].upload_request.as_deref(), Some("u1"));
        assert!(found[0].problem.is_none());
    }

    #[test]
    fn an_object_this_release_does_not_know_fails_the_read_by_name() {
        let build = |name: &str, notify: &str| -> DynamicObject {
            object(serde_json::json!({
                "apiVersion": "builder.zeabur.com/v1alpha1", "kind": "Build",
                "metadata": {"name": name},
                "spec": {"builderRef": "railpack",
                    "source": {"type": "git", "git": {"url": "https://example.com/acme/web"}},
                    "notify": [{"type": notify, "url": "https://example.com/hook"}]}
            }))
        };
        let error = crate::try_parsed_all::<Build>(&[build("new", "slack"), build("web", "keel")])
            .unwrap_err()
            .to_string();
        assert!(error.contains("Build new"), "{error}");
    }

    #[test]
    fn a_built_build_with_keel() {
        let build = object(serde_json::json!({
            "apiVersion": "builder.zeabur.com/v1alpha1", "kind": "Build",
            "metadata": {"name": "web", "namespace": "demo",
                "annotations": {"builder.zeabur.com/rebuild": "2026-10-23T08:00:00Z"}},
            "spec": {"builderRef": "railpack",
                "source": {"type": "git", "git": {"url": "https://example.com/acme/web", "ref": "main"}},
                "notify": [{"type": "keel", "url": "http://keel:9300/v1/webhooks/native"}]},
            "status": {"latestImage": "zot:5000/demo/web:main-1-abc@sha256:00",
                "exposedPorts": ["3000/tcp", "53/udp"],
                "conditions": [{"type": "Ready", "status": "True", "reason": "Succeeded",
                    "lastTransitionTime": "2026-10-23T08:00:00Z"}]}
        }));
        let found = builds(&[build], None);
        assert_eq!(found[0].repository.as_deref(), Some("zot:5000/demo/web"));
        assert_eq!(found[0].readiness.reason, Reason::Ready);
        assert_eq!(
            found[0].exposed_ports.as_deref(),
            Some(&["3000/tcp".to_owned(), "53/udp".to_owned()][..])
        );
        assert_eq!(
            found[0].keel_webhooks,
            ["http://keel:9300/v1/webhooks/native"]
        );
        assert_eq!(
            found[0].rebuild_requested.as_deref(),
            Some("2026-10-23T08:00:00Z")
        );
    }

    #[test]
    fn the_output_repository_wins_and_runs_are_newest_first() {
        let build = object(serde_json::json!({
            "apiVersion": "builder.zeabur.com/v1alpha1", "kind": "Build",
            "metadata": {"name": "api"},
            "spec": {"builderRef": "dockerfile", "output": {"image": "ghcr.io/acme/api"},
                "source": {"type": "git", "git": {"url": "https://example.com/acme/api", "ref": "main"}}}
        }));
        assert_eq!(
            builds(&[build], None)[0].repository.as_deref(),
            Some("ghcr.io/acme/api")
        );
        let run = |name: &str, created: &str| {
            object(serde_json::json!({
                "apiVersion": "builder.zeabur.com/v1alpha1", "kind": "BuildRun",
                "metadata": {"name": name, "creationTimestamp": created},
                "spec": {"buildRef": "api", "revision": "1ce75d01b6978863647da42557a707a479da3a51"},
                "status": {"phase": "Failed", "reason": "BuildFailed"}
            }))
        };
        let found = runs(&[
            run("api-a", "2026-10-21T18:44:23Z"),
            run("api-b", "2026-10-22T18:44:23Z"),
        ]);
        assert_eq!(found[0].name, "api-b");
        assert_eq!(found[1].reason.as_deref(), Some("BuildFailed"));
    }

    #[test]
    fn a_source_that_cannot_be_resolved_is_a_problem_and_a_timeout_only_once_it_lasts() {
        let build = |reason: &str, since: &str| {
            object(serde_json::json!({
                "apiVersion": "builder.zeabur.com/v1alpha1", "kind": "Build",
                "metadata": {"name": "web"},
                "spec": {"builderRef": "railpack",
                    "source": {"type": "git", "git": {"url": "https://example.com/acme/web", "ref": "HEAD"}}},
                "status": {"resolvedRef": "refs/heads/master", "conditions": [
                    {"type": "BuilderReady", "status": "True", "reason": "Found",
                        "lastTransitionTime": "2026-10-23T08:00:00Z"},
                    {"type": "SourceReady", "status": "False", "reason": reason,
                        "message": "no branch or tag `main`", "lastTransitionTime": since},
                    {"type": "Ready", "status": "Unknown", "reason": "NotBuilt",
                        "lastTransitionTime": "2026-10-23T08:00:00Z"}]}
            }))
        };
        let now: Timestamp = "2026-10-23T08:10:00Z".parse().unwrap();
        let found = builds(&[build("RefNotFound", "2026-10-23T08:09:00Z")], Some(now));
        assert_eq!(found[0].resolved_ref.as_deref(), Some("refs/heads/master"));
        let problem = found[0].problem.as_ref().unwrap();
        assert_eq!(problem.condition, "SourceReady");
        assert_eq!(problem.reason.as_deref(), Some("RefNotFound"));
        assert_eq!(problem.message.as_deref(), Some("no branch or tag `main`"));
        assert!(problem.lasting);

        let recent = builds(&[build("ResolveFailed", "2026-10-23T08:09:00Z")], Some(now));
        assert!(!recent[0].problem.as_ref().unwrap().lasting);
        let old = builds(&[build("ResolveFailed", "2026-10-23T08:00:00Z")], Some(now));
        assert!(old[0].problem.as_ref().unwrap().lasting);

        let missing = object(serde_json::json!({
            "apiVersion": "builder.zeabur.com/v1alpha1", "kind": "Build",
            "metadata": {"name": "web"},
            "spec": {"builderRef": "nope", "source": {"type": "git", "git": {"url": "https://example.com/a/b"}}},
            "status": {"conditions": [{"type": "BuilderReady", "status": "False",
                "reason": "BuilderNotFound", "message": "no ClusterBuilder `nope`",
                "lastTransitionTime": "2026-10-23T08:00:00Z"}]}
        }));
        let found = builds(&[missing], Some(now));
        let problem = found[0].problem.as_ref().unwrap();
        assert_eq!(problem.condition, "BuilderReady");
        assert!(problem.lasting);
        assert_eq!(found[0].git_ref.as_deref(), Some("HEAD"));
    }
    fn cluster_builder(name: &str, auth: &serde_json::Value, ready: &str) -> DynamicObject {
        object(serde_json::json!({
            "apiVersion": "builder.zeabur.com/v1alpha1", "kind": "ClusterBuilder",
            "metadata": {"name": name},
            "spec": {"type": "agent", "agent": {"image": "planner:1", "model": {
                "provider": "anthropic", "model": "claude-opus-5-6", "auth": auth}},
                "frontend": {"type": "dockerfile.v0"}},
            "status": {"conditions": [{"type": "Ready", "status": ready, "reason": "Checked",
                "lastTransitionTime": "2026-10-23T08:00:00Z"}]},
        }))
    }

    #[test]
    fn the_agent_builder_and_what_a_project_needs_to_sign_in() {
        let key =
            serde_json::json!({"type": "apiKey", "apiKey": {"name": "model", "key": "anthropic"}});
        let found = agent_builder(
            &crate::try_parsed_all(&[
                cluster_builder("railpack", &serde_json::json!({"type": "apiKey", "apiKey": {"name": "model", "key": "anthropic"}}), "True"),
                cluster_builder("agent", &key, "True"),
            ])
            .unwrap(),
        )
        .unwrap();
        assert_eq!(found.health, Health::Ok);
        assert_eq!(
            (found.provider.as_deref(), found.model.as_deref()),
            (Some("anthropic"), Some("claude-opus-5-6"))
        );
        assert_eq!(
            found.credential,
            Some(AgentCredential::Secret {
                name: "model".to_owned(),
                key: "anthropic".to_owned(),
            })
        );
        let federation = serde_json::json!({"type": "anthropicFederation",
            "anthropicFederation": {"serviceAccountName": "builder-agent", "federationRuleId": "r",
                "organizationId": "o"}});
        let found = agent_builder(
            &crate::try_parsed_all(&[cluster_builder("agent", &federation, "False")]).unwrap(),
        )
        .unwrap();
        assert_eq!(found.health, Health::Progress);
        assert_eq!(
            found.credential,
            Some(AgentCredential::ServiceAccount {
                name: "builder-agent".to_owned()
            })
        );
        assert_eq!(
            agent_builder(
                &crate::try_parsed_all(&[cluster_builder(
                    "railpack",
                    &serde_json::json!({"type": "apiKey", "apiKey": {"name": "model", "key": "anthropic"}}),
                    "True"
                )])
                .unwrap()
            ),
            None
        );
    }

    #[test]
    fn a_run_carries_the_plan_report() {
        let run = object(serde_json::json!({
            "apiVersion": "builder.zeabur.com/v1alpha1", "kind": "BuildRun",
            "metadata": {"name": "web-1"},
            "spec": {"buildRef": "web", "revision": "1ce75d01b6978863647da42557a707a479da3a51"},
            "status": {"phase": "Succeeded", "planSource": "generated", "plan": {
                "dockerfile": "agent", "modelCalled": true, "inputTokens": 10616,
                "outputTokens": 704, "port": 5006, "language": "Node.js", "version": "24.9",
                "runtimeVariables": ["PORT"]}},
        }));
        let plan = runs(&[run])[0].plan.clone().unwrap();
        assert_eq!(plan.dockerfile.as_deref(), Some("agent"));
        assert_eq!((plan.input_tokens, plan.output_tokens), (10616, 704));
        assert_eq!(plan.port, Some(5006));
        assert_eq!(plan.runtime_variables, ["PORT"]);
    }

    #[test]
    fn only_a_refused_sign_in_blames_the_key() {
        let refused = |stopped: &str, detail: &str| {
            let run = object(serde_json::json!({
                "apiVersion": "builder.zeabur.com/v1alpha1", "kind": "BuildRun",
                "metadata": {"name": "web-1"}, "spec": {"buildRef": "web", "revision": "1ce75d0"},
                "status": {"phase": "Failed", "reason": "PlanFailed", "plan": {
                    "stopped": stopped, "detail": detail, "modelCalled": true}},
            }));
            runs(&[run])[0].plan.clone().unwrap().key_refused
        };
        assert!(refused(
            "ModelFailed",
            "ProviderResponseError: status 401 Unauthorized: {\"type\":\"error\"}"
        ));
        assert!(!refused(
            "ModelFailed",
            "ProviderResponseError: status 404 Not Found: {\"type\":\"error\"}"
        ));
        assert!(!refused("NoAppFound", "status 401 is in the README"));
    }

    #[test]
    fn only_an_answer_about_the_model_blames_its_name() {
        let unknown = |stopped, detail| model_unknown(Some(stopped), Some(detail));
        assert!(unknown(
            "ModelFailed",
            "ProviderResponseError: status 404 Not Found: {\"type\":\"error\",\"error\":\
             {\"type\":\"not_found_error\",\"message\":\"model: claude-opus-9\"}}"
        ));
        assert!(!unknown(
            "ModelFailed",
            "ProviderResponseError: status 404 Not Found: <h1>Not Found</h1>"
        ));
        assert!(!unknown(
            "ModelFailed",
            "ProviderResponseError: status 429 Too Many Requests: the model is busy"
        ));
        assert!(!unknown("NoAppFound", "status 404 for the model"));
    }
}
