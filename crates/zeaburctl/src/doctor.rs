//! `zeaburctl doctor`: the cluster's version, its components and the Zeabur Identity setup, as the
//! person whose kubeconfig this is may see them.
//!
//! # The API's answers, not a second opinion
//!
//! Every check reads the API in this process ([`InProcess`]) and words its answer: the badge
//! of the version comes from `GET /cluster/upgrades`, the missing components from
//! `GET /cluster/capabilities` and `GET /cluster/gaps`, the Zeabur Identity objects from the
//! project endpoints and the identity from `GET /whoami`. A read the cluster refuses is skipped
//! with the rule the API names in `denied`; it is not a failure.
//!
//! `setup-rights` and `project-rules` read the cluster themselves: no page shows the
//! `ClusterRoleBinding` of the chart's set-up Job, nor what the chart's admission policies would
//! refuse now, so the API has no answer about them.
//!
//! Only the Zeabur dashboard running in the cluster signs people in through Zeabur Identity. When
//! the projects the person can see hold no Deployment with the chart's selector label, the Zeabur
//! Identity checks are skipped; when that cannot be read, they run.
//!
//! Whether kube-apiserver trusts Zeabur Identity's issuer is in its `AuthenticationConfiguration`,
//! a file on the control plane that no RBAC rule can read, so it is reported as not checked.
//!
//! # Exit codes
//!
//! The Nagios plugin convention [nagios]: 0 when nothing needs doing, 1 for a warning, 2 for
//! something critical, 3 when the cluster cannot be reached or a check could not run. Several
//! results give the most serious one, in the order critical, warning, could not run. clap's own
//! usage error is also 2.
//!
//! [nagios]: https://nagios-plugins.org/doc/guidelines.html

mod project_rules;

use std::collections::BTreeMap;
use std::process::ExitCode;

use futures_util::StreamExt as _;
use serde::{Deserialize, Serialize};
use zeabur_api::gaps::{GapList, ListedGap};
use zeabur_api::projects::namespace::ProjectNamespace;
use zeabur_api::resources::objects::{ObjectDocument, ObjectList};
use zeabur_api::views::{CapabilityList, ProjectList, Upgrades, WhoAmI};
use zeabur_catalog::ComponentUpgrade;
use zeabur_catalog::versions::UpgradeState;
use zeabur_core::problem::{Kind, Problem};
use zeabur_kube::k8s_openapi::api::batch::v1::Job;
use zeabur_kube::{Cluster, ClusterError, ClusterExt as _, ResourceRef, UserClient};
use zeabur_model::kernel::denied::Denied;
use zeabur_model::{Fix, Gap, Health};

use crate::failure::Failure;
use crate::in_process::InProcess;
use crate::output::{self, Format};

/// Zeabur Identity's API group (zeabur-identity-k8s).
const ZEABUR_IDENTITY_GROUP: &str = "identity.zeabur.com";
/// The namespace Zeabur Identity installs into by default.
const ZEABUR_IDENTITY_NAMESPACE: &str = "zeabur-identity";
/// The `OAuthClient` Zeabur's in-cluster server signs in with (`--client-id`).
const ZEABUR_CLIENT: &str = "zeabur";
/// The audience kube-apiserver accepts Zeabur Identity's tokens for.
const KUBERNETES_AUDIENCE: &str = "kubernetes";
/// The prefix Zeabur Identity's `AuthenticationConfiguration` gives usernames.
const ZEABUR_IDENTITY_USER_PREFIX: &str = "zeabur:";
const ZEABUR_IDENTITY_GET_STARTED: &str =
    "https://github.com/zeabur-oss/identity/blob/main/docs/get-started.md";
/// The chart's selector label on the Zeabur dashboard's Deployment (`deploy/chart/zeabur`).
const ZEABUR_DASHBOARD_LABEL: &str = "app.kubernetes.io/name=zeabur";
/// The longest name the chart gives an object.
const CHART_NAME_MAX: usize = 63;
/// Projects read at once while looking for the Zeabur dashboard.
const PROJECT_READS: usize = 8;
const VERSION_SKEW_POLICY: &str = "https://kubernetes.io/releases/version-skew-policy/";

/// Options of `zeaburctl doctor`.
#[derive(Debug, clap::Args)]
#[command(after_long_help = "Exit codes (the Nagios plugin convention, \
https://nagios-plugins.org/doc/guidelines.html): 0 nothing to fix, 1 a warning, 2 something \
critical, 3 the cluster cannot be reached or a check could not run. A usage error is also 2.")]
pub(crate) struct DoctorArgs {
    /// The kubeconfig context to use (default: the current one).
    #[arg(long)]
    context: Option<String>,
}

/// The result of one check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Status {
    /// Nothing to do.
    Ok,
    /// Plan to act.
    Warning,
    /// Act now.
    Critical,
    /// The person may not read what the check needs, or it does not apply.
    Skipped,
    /// The check could not run.
    Error,
}

impl Status {
    /// As `--output json` names it.
    const fn label(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Warning => "warning",
            Self::Critical => "critical",
            Self::Skipped => "skipped",
            Self::Error => "error",
        }
    }

    /// The exit code of a run whose most serious result this is.
    const fn exit_code(self) -> u8 {
        match self {
            Self::Ok | Self::Skipped => 0,
            Self::Warning => 1,
            Self::Critical => 2,
            Self::Error => 3,
        }
    }

    /// How serious it is, next to the other results of a run.
    const fn weight(self) -> u8 {
        match self {
            Self::Ok | Self::Skipped => 0,
            Self::Error => 1,
            Self::Warning => 2,
            Self::Critical => 3,
        }
    }
}

/// One check: its stable name, result, what it found and how to fix it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct Check {
    name: &'static str,
    status: Status,
    findings: Vec<String>,
    fix: Option<String>,
}

impl Check {
    const fn new(name: &'static str) -> Self {
        Self {
            name,
            status: Status::Ok,
            findings: Vec::new(),
            fix: None,
        }
    }

    /// A check that ends at a refused or failed read: skipped with the rule the API names in
    /// `denied`, an error otherwise.
    fn from_problem(name: &'static str, problem: &Problem) -> Self {
        let mut check = Self::new(name);
        if let Some(denied) = &problem.denied {
            check.status = Status::Skipped;
            check
                .findings
                .push(format!("skipped: needs {}", rule(denied)));
        } else {
            check.status = Status::Error;
            check.findings.push(detail(problem));
        }
        check.add_fix(&problem.fix);
        check
    }

    /// Raises the result to `status` unless it is already as serious.
    const fn raise(&mut self, status: Status) {
        if status.weight() > self.status.weight() {
            self.status = status;
        }
    }

    fn add_fix(&mut self, fix: &str) {
        if fix.is_empty() {
            return;
        }
        match &mut self.fix {
            Some(text) => {
                text.push_str("; ");
                text.push_str(fix);
            }
            None => self.fix = Some(fix.to_owned()),
        }
    }
}

/// Every check of one run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct Report {
    checks: Vec<Check>,
}

impl Report {
    /// The most serious result's exit code.
    fn exit_code(&self) -> u8 {
        self.checks
            .iter()
            .map(|c| c.status)
            .max_by_key(|s| s.weight())
            .map_or(0, Status::exit_code)
    }

    /// One section per check: its result and name, then a line per finding and the fix.
    fn text(&self) -> String {
        let mut lines: Vec<String> = self
            .checks
            .iter()
            .flat_map(|check| {
                std::iter::once(format!("{:<9}{}", check.status.label(), check.name))
                    .chain(check.findings.iter().map(|f| format!("         {f}")))
                    .chain(check.fix.iter().map(|f| format!("         fix: {f}")))
            })
            .collect();
        lines.push(String::new());
        lines.join("\n")
    }
}

/// Runs the checks and prints the report in `format`. Its exit code is the report's; a cluster
/// that cannot be reached is a failure.
pub(crate) async fn run(args: &DoctorArgs, format: Format) -> Result<ExitCode, Failure> {
    let cluster = UserClient::from_kubeconfig(args.context.as_deref())
        .await
        .map_err(|error| Failure::cannot_check(format!("cannot use the kubeconfig: {error}")))?;
    let api = InProcess::with_client(cluster.clone(), zeabur_api::Settings::default());
    let report = examine(&api, &cluster, &kubectl(args.context.as_deref()))
        .await
        .map_err(|problem| examine_failure(&problem))?;
    match format {
        Format::Text => output::report(&report.text()),
        Format::Json => {
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| Failure::failed(error.to_string()))?;
            output::report(&format!("{json}\n"));
        }
    }
    Ok(ExitCode::from(report.exit_code()))
}

/// `kubectl` for the cluster of `context`, in single quotes for a shell. Without a context it is
/// the current one, as for this command.
fn kubectl(context: Option<&str>) -> String {
    context.map_or_else(
        || "kubectl".to_owned(),
        |context| format!("kubectl --context '{}'", context.replace('\'', r"'\''")),
    )
}

/// Every check; `Err` with the API's problem when the cluster does not even say who the person
/// is. The commands of a fix start with `kubectl`.
async fn examine(
    api: &InProcess,
    cluster: &dyn Cluster,
    kubectl: &str,
) -> Result<Report, Box<Problem>> {
    let whoami: WhoAmI = api.get("/api/v1/whoami").await?;
    let zeabur_identity_kinds = format!(
        "/api/v1/projects/{ZEABUR_IDENTITY_NAMESPACE}/objects?kinds={ZEABUR_IDENTITY_GROUP}/oauthclients"
    );
    let zeabur_identity_namespace =
        format!("/api/v1/projects/{ZEABUR_IDENTITY_NAMESPACE}/namespace");
    let (upgrades, capabilities, gaps, kinds, namespace, dashboard, setup, rules) = tokio::join!(
        api.get::<Upgrades>("/api/v1/cluster/upgrades"),
        api.get::<CapabilityList>("/api/v1/cluster/capabilities"),
        api.get::<GapList>("/api/v1/cluster/gaps"),
        api.get::<ObjectList>(&zeabur_identity_kinds),
        api.get::<ProjectNamespace>(&zeabur_identity_namespace),
        zeabur_dashboard(api),
        setup_rights(cluster, kubectl),
        project_rules::project_rules(cluster),
    );
    let client_kind = kinds.as_ref().ok().and_then(|list| {
        list.items
            .iter()
            .find(|k| k.group == ZEABUR_IDENTITY_GROUP && k.resource == "oauthclients")
    });
    let client = match client_kind {
        Some(kind) => Some(
            api.get::<ObjectDocument>(&format!(
                "/api/v1/projects/{ZEABUR_IDENTITY_NAMESPACE}/objects/{ZEABUR_IDENTITY_GROUP}/{}/oauthclients/{ZEABUR_CLIENT}",
                kind.version
            ))
            .await,
        ),
        None => None,
    };
    let mut checks = vec![
        cluster_version(&upgrades),
        components(api, &capabilities).await,
        cluster_gaps(&gaps),
        setup,
        rules,
    ];
    if dashboard == Some(false) {
        checks.extend(
            [
                "zeabur-identity-installed",
                "zeabur-identity-client",
                "zeabur-identity-user",
                "zeabur-identity-issuer-trust",
            ]
            .map(without_zeabur_dashboard),
        );
    } else {
        let installed = zeabur_identity_installed(&kinds, &namespace);
        let identity = zeabur_identity_user(&whoami, installed.status == Status::Ok);
        checks.extend([
            installed,
            zeabur_identity_client(client.as_ref(), kubectl),
            identity,
            zeabur_identity_issuer_trust(),
        ]);
    }
    Ok(Report { checks })
}

/// Whether the Zeabur dashboard runs in a project the person can see; `None` when a project or
/// its Deployments cannot be read and none of the others has it.
async fn zeabur_dashboard(api: &InProcess) -> Option<bool> {
    let projects: ProjectList = api.get("/api/v1/projects").await.ok()?;
    let mut reads = futures_util::stream::iter(projects.items)
        .map(|project| async move {
            let answer = api
                .get::<ObjectList>(&format!(
                    "/api/v1/projects/{}/objects?kinds=apps/deployments&label={ZEABUR_DASHBOARD_LABEL}",
                    project.name
                ))
                .await;
            has_zeabur_dashboard(&answer)
        })
        .buffer_unordered(PROJECT_READS);
    let mut seen = Some(false);
    while let Some(found) = reads.next().await {
        match found {
            Some(true) => return Some(true),
            None => seen = None,
            Some(false) => {}
        }
    }
    seen
}

/// A project's Deployments with the Zeabur dashboard's label, from `GET /projects/{p}/objects`.
fn has_zeabur_dashboard(answer: &Result<ObjectList, Box<Problem>>) -> Option<bool> {
    let deployments = answer
        .as_ref()
        .ok()?
        .items
        .iter()
        .find(|k| k.group == "apps" && k.resource == "deployments")?;
    deployments.listed.then_some(!deployments.items.is_empty())
}

fn without_zeabur_dashboard(name: &'static str) -> Check {
    let mut check = Check::new(name);
    check.status = Status::Skipped;
    check.findings.push(
        "skipped: Zeabur Identity is only for the Zeabur dashboard, which no project you can see \
         runs"
            .to_owned(),
    );
    check
}

/// The version's badge and states, from `GET /cluster/upgrades`.
fn cluster_version(answer: &Result<Upgrades, Box<Problem>>) -> Check {
    const NAME: &str = "cluster-version";
    let upgrades = match answer {
        Ok(upgrades) => upgrades,
        Err(problem) => return Check::from_problem(NAME, problem),
    };
    let mut check = Check::new(NAME);
    let minor = upgrades.minor.as_deref().unwrap_or_default();
    let end_of_life = upgrades
        .release
        .as_ref()
        .map_or_else(String::new, |release| release.end_of_life_on.to_string());
    let version = &upgrades.kubernetes_version;
    check.findings.push(if end_of_life.is_empty() {
        format!("kube-apiserver {version}")
    } else {
        format!("kube-apiserver {version} ({minor}, end of life {end_of_life})")
    });
    check.status = match upgrades.badge.map(|b| b.health) {
        Some(Health::Fail) => Status::Critical,
        Some(Health::Warn) => Status::Warning,
        _ => Status::Ok,
    };
    let patch = upgrades.patch.as_deref().unwrap_or_default();
    let next_minor = upgrades.next_minor.as_deref().unwrap_or_default();
    let newer = Some(next_minor)
        .filter(|v| !v.is_empty())
        .or_else(|| Some(patch).filter(|v| !v.is_empty()));
    for state in &upgrades.states {
        match state {
            UpgradeState::EndOfLife => {
                check
                    .findings
                    .push(format!("{minor} gets no fixes any more"));
                check.add_fix(&newer.map_or_else(
                    || "upgrade one minor at a time (https://kubernetes.io/releases/)".to_owned(),
                    |v| format!("upgrade to {v}, one minor at a time"),
                ));
            }
            UpgradeState::Maintenance => {
                check.findings.push(format!(
                    "{minor} gets critical fixes only, until {end_of_life}"
                ));
                check.add_fix(&newer.map_or_else(
                    || format!("upgrade before {end_of_life}, one minor at a time"),
                    |v| format!("upgrade to {v} before {end_of_life}"),
                ));
            }
            UpgradeState::SkewUnsupported => {
                check
                    .findings
                    .extend(upgrades.skew.iter().filter(|n| n.unsupported).map(|n| {
                        format!(
                            "node {}: kubelet {} is outside the supported version skew",
                            n.node, n.kubelet_version
                        )
                    }));
                check.add_fix(&format!(
                    "keep every kubelet at kube-apiserver's minor or up to three older \
                     ({VERSION_SKEW_POLICY})"
                ));
            }
            UpgradeState::SkewMixed => {
                let nodes: Vec<String> = upgrades
                    .skew
                    .iter()
                    .map(|n| format!("{} ({})", n.node, n.kubelet_version))
                    .collect();
                check
                    .findings
                    .push(format!("nodes run other minors: {}", nodes.join(", ")));
            }
            UpgradeState::Upgrading => check.findings.push(format!(
                "upgrading nodes: {}",
                upgrades.upgrading.join(", ")
            )),
            UpgradeState::PatchAvailable => check.findings.push(format!("{patch} is available")),
            UpgradeState::MinorAvailable => {
                check.findings.push(format!("{next_minor} is available"));
            }
            UpgradeState::NewerThanData => check.findings.push(format!(
                "{minor} is newer than Zeabur's release table ({})",
                upgrades.data_copied_on
            )),
        }
    }
    unreadable(&mut check, &upgrades.errors);
    check
}

/// Installed components behind the tested version, from `GET /cluster/capabilities`.
async fn components(api: &InProcess, answer: &Result<CapabilityList, Box<Problem>>) -> Check {
    const NAME: &str = "components";
    let capabilities = match answer {
        Ok(capabilities) => capabilities,
        Err(problem) => return Check::from_problem(NAME, problem),
    };
    let mut check = Check::new(NAME);
    for id in &capabilities.unfinished {
        use zeabur_api::cluster::components::ComponentAction;
        use zeabur_api::cluster::components::progress::Verdict;
        match crate::components::read(api, id, ComponentAction::Install).await {
            Ok(p) if p.verdict == Verdict::Done => (),
            Ok(p) => {
                check.raise(
                    if matches!(p.verdict, Verdict::Failed | Verdict::FailedAndTryingAgain) {
                        Status::Critical
                    } else {
                        Status::Warning
                    },
                );
                check.findings.push(crate::components::finding(&p));
            }
            Err(failure) => {
                check.raise(Status::Error);
                check.findings.push(failure.detail);
            }
        }
    }
    for capability in &capabilities.items {
        check.findings.extend(
            capability
                .installations
                .iter()
                .filter(|installation| {
                    matches!(
                        installation.upgrade,
                        Some(
                            ComponentUpgrade::BehindPatch
                                | ComponentUpgrade::BehindMinor
                                | ComponentUpgrade::BehindMajor
                        )
                    )
                })
                .map(|installation| {
                    format!(
                        "{} {} is behind the tested {}",
                        installation.display_name,
                        installation.version.as_deref().unwrap_or_default(),
                        installation.tested.as_deref().unwrap_or_default()
                    )
                }),
        );
    }
    check
}

/// What a gap found, as one line: `<rule>: <kind> <name> (<params>)`.
pub(crate) fn gap_finding(gap: &Gap) -> String {
    let finding = format!("{}: {} {}", gap.rule, gap.subject.kind, gap.subject.name);
    with_params(finding, &gap.message.params)
}

/// `text`, then the parameters in parentheses when there are any.
pub(crate) fn with_params(text: String, params: &BTreeMap<String, String>) -> String {
    if params.is_empty() {
        return text;
    }
    let params: Vec<String> = params.iter().map(|(k, v)| format!("{k} {v}")).collect();
    format!("{text} ({})", params.join(", "))
}

/// How a gap is closed, with the first source it rests on.
pub(crate) fn gap_fix(gap: &Gap) -> String {
    let how = match &gap.fix {
        Fix::EnforceNetworkPolicies => {
            "ask the cluster administrator to enable NetworkPolicy enforcement".to_owned()
        }
        Fix::InstallComponent { component } => format!("install {component}"),
        Fix::ReviewSetting {
            component,
            input,
            value,
        } => {
            format!("review {component} {input} = {value} in `zeaburctl ui`")
        }
        Fix::LimitConnections => {
            "choose who can connect in the project's settings in `zeaburctl ui`".to_owned()
        }
        Fix::AllowBuilds => {
            "allow builds under Suggestions on the cluster page in `zeaburctl ui`".to_owned()
        }
        Fix::FenceStore { store } => {
            format!("create the NetworkPolicy {store} in `zeaburctl ui`")
        }
        Fix::AllowConnection { .. }
        | Fix::WarnRestricted
        | Fix::BackUpDatabase { .. }
        | Fix::BackUpVolume { .. }
        | Fix::BackUpCluster
        | Fix::SeeVolumeHealth { .. }
        | Fix::EditRoute { .. }
        | Fix::Manual => "see the suggestion in `zeaburctl ui`".to_owned(),
    };
    match gap.citations.first() {
        Some(citation) => format!("{how} ({})", citation.url),
        None => how,
    }
}

/// What the cluster itself is missing, from `GET /cluster/gaps`.
fn cluster_gaps(answer: &Result<GapList, Box<Problem>>) -> Check {
    const NAME: &str = "cluster-gaps";
    let gaps = match answer {
        Ok(gaps) => gaps,
        Err(problem) => return Check::from_problem(NAME, problem),
    };
    let mut check = Check::new(NAME);
    for ListedGap { gap, .. } in &gaps.items {
        if gap.severity == zeabur_model::Severity::Warning {
            check.raise(Status::Warning);
        }
        check.findings.push(gap_finding(gap));
        check.add_fix(&gap_fix(gap));
    }
    if gaps.items.is_empty() && !gaps.errors.is_empty() {
        check.status = Status::Skipped;
    }
    unreadable(&mut check, &gaps.errors);
    check
}

/// A `ClusterRoleBinding`, read to find the one of the chart's set-up Job.
#[expect(
    clippy::disallowed_types,
    reason = "the check reports a binding that is left; it decides no right from it"
)]
type SetupBinding = zeabur_kube::k8s_openapi::api::rbac::v1::ClusterRoleBinding;

/// The rights of the chart's set-up Job are gone once it no longer runs.
///
/// The Job deletes its `ClusterRoleBinding` as its last step. The binding stays when the Job
/// fails, and Zeabur has no right to delete it, so the person does.
async fn setup_rights(cluster: &dyn Cluster, kubectl: &str) -> Check {
    const NAME: &str = "setup-rights";
    let bindings = match cluster.list::<SetupBinding>(None).await {
        Ok(bindings) => bindings,
        Err(error) => {
            let read = ResourceRef::of::<SetupBinding>().listed_in(None);
            return unread(NAME, error, "the ClusterRoleBindings", read);
        }
    };
    let mut check = Check::new(NAME);
    for (name, namespace) in bindings.iter().filter_map(setup_job) {
        let job = match cluster.find::<Job>(Some(namespace), name).await {
            Ok(job) => job,
            Err(error) => {
                let read = ResourceRef::of::<Job>().got(Some(namespace), name);
                let unread = unread(NAME, error, &format!("Job {namespace}/{name}"), read);
                if unread.status.weight() >= check.status.weight() {
                    check.status = unread.status;
                }
                check.findings.extend(unread.findings);
                continue;
            }
        };
        if let Some(ended) = ended(job.as_ref()) {
            check.raise(Status::Warning);
            check.findings.push(format!(
                "ClusterRoleBinding {name} is left over from the installation: Job \
                 {namespace}/{name} {ended}"
            ));
            check.add_fix(&format!("{kubectl} delete clusterrolebinding {name}"));
        } else {
            check.findings.push(format!(
                "the installation is not done yet: Job {namespace}/{name} is still running"
            ));
        }
    }
    check
}

/// The name and namespace of the set-up Job that `binding` gives its rights; `None` for any other
/// binding. The Job, its service account and the binding share one name.
fn setup_job(binding: &SetupBinding) -> Option<(&str, &str)> {
    let labels = binding.metadata.labels.as_ref()?;
    if labels.get("app.kubernetes.io/name")? != "zeabur" {
        return None;
    }
    let name = binding.metadata.name.as_deref()?;
    // The suffix is cut from a long name. Argo CD can put its application's name in the label.
    let named = name.ends_with("-components")
        || labels
            .get("app.kubernetes.io/instance")
            .is_some_and(|release| name == setup_name(release));
    let account = binding
        .subjects
        .iter()
        .flatten()
        .find(|subject| subject.kind == "ServiceAccount")?;
    named.then_some((name, account.namespace.as_deref()?))
}

/// `<fullname>-components` of `release`, as the chart's templates cut it.
fn setup_name(release: &str) -> String {
    let cut = |name: String| -> String {
        let name: String = name.chars().take(CHART_NAME_MAX).collect();
        name.strip_suffix('-').map(str::to_owned).unwrap_or(name)
    };
    let fullname = cut(if release.contains("zeabur") {
        release.to_owned()
    } else {
        format!("{release}-zeabur")
    });
    cut(format!("{fullname}-components"))
}

/// How the set-up Job ended; `None` while it runs.
fn ended(job: Option<&Job>) -> Option<&'static str> {
    let Some(job) = job else {
        return Some("is gone");
    };
    job.status
        .iter()
        .flat_map(|status| status.conditions.iter().flatten())
        .filter(|condition| condition.status == "True")
        .find_map(|condition| match condition.type_.as_str() {
            "Complete" => Some("finished"),
            "Failed" => Some("failed"),
            _ => None,
        })
}

/// The check `name` when `read`, of `what`, failed with `error`.
fn unread(name: &'static str, error: ClusterError, what: &str, read: Denied) -> Check {
    let mut problem = error.into_problem(what);
    if problem.kind == Kind::Forbidden {
        problem.deny(read);
    }
    Check::from_problem(name, &problem)
}

/// Zeabur Identity's `OAuthClient` kind is served and its namespace exists.
fn zeabur_identity_installed(
    kinds: &Result<ObjectList, Box<Problem>>,
    namespace: &Result<ProjectNamespace, Box<Problem>>,
) -> Check {
    const NAME: &str = "zeabur-identity-installed";
    let kinds = match kinds {
        Ok(kinds) => kinds,
        Err(problem) => return Check::from_problem(NAME, problem),
    };
    let mut check = Check::new(NAME);
    let mut served: Vec<&str> = kinds
        .items
        .iter()
        .filter(|k| k.group == ZEABUR_IDENTITY_GROUP)
        .map(|k| k.kind.as_str())
        .collect();
    served.sort_unstable();
    let has_client = served.contains(&"OAuthClient");
    let has_namespace = match namespace {
        Ok(_) => Some(true),
        Err(problem) if problem.kind == Kind::NotFound => Some(false),
        Err(problem) => {
            // The namespace part only: the kinds still say whether Zeabur Identity is installed.
            let refused = Check::from_problem(NAME, problem);
            check.findings.extend(refused.findings);
            if refused.status == Status::Error {
                check.raise(Status::Error);
            }
            None
        }
    };
    if served.is_empty() {
        check
            .findings
            .push(format!("no {ZEABUR_IDENTITY_GROUP} kinds are served"));
    } else {
        check.findings.push(format!(
            "{ZEABUR_IDENTITY_GROUP} serves {}",
            served.join(", ")
        ));
    }
    match has_namespace {
        Some(true) => check
            .findings
            .push(format!("namespace {ZEABUR_IDENTITY_NAMESPACE} exists")),
        Some(false) => check.findings.push(format!(
            "namespace {ZEABUR_IDENTITY_NAMESPACE} does not exist"
        )),
        None => {}
    }
    match (has_client, has_namespace) {
        (true, Some(true) | None) => {}
        (true, Some(false)) => {
            check.raise(Status::Warning);
            check.findings.push(format!(
                "Zeabur Identity's kinds are served, but this check looks for Zeabur Identity only in \
                 {ZEABUR_IDENTITY_NAMESPACE}"
            ));
        }
        (false, Some(true)) => {
            check.raise(Status::Critical);
            check.add_fix(&format!(
                "{ZEABUR_IDENTITY_NAMESPACE} exists without Zeabur Identity's OAuthClient kind: install Zeabur Identity's \
                 CustomResourceDefinitions ({ZEABUR_IDENTITY_GET_STARTED})"
            ));
        }
        (false, Some(false) | None) => {
            check.raise(Status::Warning);
            check.findings.push(
                "Zeabur Identity is not installed; Zeabur's in-cluster server signs people in through it"
                    .to_owned(),
            );
            check.add_fix(&format!(
                "install Zeabur Identity: {ZEABUR_IDENTITY_GET_STARTED}"
            ));
        }
    }
    check
}

/// The `OAuthClient` `zeabur` exists and gets tokens for kube-apiserver.
fn zeabur_identity_client(
    answer: Option<&Result<ObjectDocument, Box<Problem>>>,
    kubectl: &str,
) -> Check {
    const NAME: &str = "zeabur-identity-client";
    let mut check = Check::new(NAME);
    let document = match answer {
        None => {
            check.status = Status::Skipped;
            check
                .findings
                .push("skipped: Zeabur Identity's OAuthClient kind is not served".to_owned());
            return check;
        }
        Some(Err(problem)) if problem.kind == Kind::NotFound => {
            check.status = Status::Warning;
            check.findings.push(format!(
                "no OAuthClient {ZEABUR_CLIENT} in {ZEABUR_IDENTITY_NAMESPACE}"
            ));
            check.add_fix(&format!(
                "zeabur-identityctl client create {ZEABUR_CLIENT} --type confidential \
                 --audience {KUBERNETES_AUDIENCE} --redirect-uri https://<Zeabur's host>/auth/callback \
                 | {kubectl} apply -f -"
            ));
            return check;
        }
        Some(Err(problem)) => return Check::from_problem(NAME, problem),
        Some(Ok(document)) => document,
    };
    let object: OAuthClient = match serde_saphyr::from_str(&document.yaml) {
        Ok(object) => object,
        Err(error) => {
            check.status = Status::Error;
            check
                .findings
                .push(format!("cannot read OAuthClient {ZEABUR_CLIENT}: {error}"));
            return check;
        }
    };
    let where_ = format!("OAuthClient {ZEABUR_IDENTITY_NAMESPACE}/{ZEABUR_CLIENT}");
    if object
        .spec
        .audiences
        .iter()
        .any(|a| a == KUBERNETES_AUDIENCE)
    {
        check
            .findings
            .push(format!("{where_} gets tokens for {KUBERNETES_AUDIENCE}"));
    } else {
        check.raise(Status::Critical);
        check.findings.push(format!(
            "{where_} does not get tokens for {KUBERNETES_AUDIENCE}: kube-apiserver refuses them"
        ));
        check.add_fix(&format!(
            "add {KUBERNETES_AUDIENCE} to spec.audiences of {where_}"
        ));
    }
    check
}

/// Signed in with a Zeabur Identity token: the cluster names the person with Zeabur Identity's
/// prefix. With Zeabur Identity installed, another identity is a warning: Zeabur's in-cluster
/// server signs people in only through Zeabur Identity, so what this kubeconfig may do is not what
/// the browser gets. Without Zeabur Identity, `zeabur-identity-installed` already warns and this
/// check is skipped.
fn zeabur_identity_user(whoami: &WhoAmI, zeabur_identity_installed: bool) -> Check {
    let mut check = Check::new("zeabur-identity-user");
    let username = &whoami.username;
    if username.starts_with(ZEABUR_IDENTITY_USER_PREFIX) {
        check
            .findings
            .push(format!("signed in through Zeabur Identity as {username}"));
    } else if zeabur_identity_installed {
        check.status = Status::Warning;
        check.findings.push(format!(
            "you are \"{username}\", not a Zeabur Identity user"
        ));
        check.add_fix(
            "switch to a context that signs in through Zeabur Identity, then run doctor again",
        );
    } else {
        check.status = Status::Skipped;
        check.findings.push(format!(
            "skipped: you are {username}, not signed in with a Zeabur Identity token"
        ));
    }
    check
}

/// Not checked: kube-apiserver's `AuthenticationConfiguration` is not readable through RBAC.
fn zeabur_identity_issuer_trust() -> Check {
    let mut check = Check::new("zeabur-identity-issuer-trust");
    check.status = Status::Skipped;
    check.findings.push(
        "skipped: whether kube-apiserver trusts Zeabur Identity's issuer is in a file on the control \
         plane that no RBAC rule can read"
            .to_owned(),
    );
    check.add_fix("sign in with a Zeabur Identity context and run `kubectl auth whoami`");
    check
}

/// The reads a response names in `unreadable`, as findings.
fn unreadable(check: &mut Check, refused: &[zeabur_core::problem::Status]) {
    check.findings.extend(
        refused
            .iter()
            .map(|r| format!("partly checked: needs list {}", r.resource())),
    );
}

/// A refused request as the rule that allows it: `get oauthclients.identity.zeabur.com/zeabur
/// in zeabur-identity`.
pub(crate) fn rule(denied: &Denied) -> String {
    let group = Some(denied.group.as_str())
        .filter(|g| !g.is_empty())
        .map_or_else(String::new, |g| format!(".{g}"));
    let name = denied
        .name
        .as_ref()
        .map_or_else(String::new, |n| format!("/{n}"));
    let namespace = denied
        .namespace
        .as_ref()
        .map_or_else(String::new, |n| format!(" in {n}"));
    format!(
        "{} {}{group}{name}{namespace}",
        denied.verb, denied.resource
    )
}

/// The failure of `examine`: `cannot_check` when the cluster forbids the read, `unreachable`
/// otherwise.
pub(crate) fn examine_failure(problem: &Problem) -> Failure {
    if problem.kind == Kind::Forbidden {
        Failure::cannot_check(format!("cannot read the cluster: {}", detail(problem)))
    } else {
        Failure::unreachable(format!("cannot reach the cluster: {}", detail(problem)))
    }
}

/// A problem's `detail`, or its title when it has none.
pub(crate) fn detail(problem: &Problem) -> String {
    if problem.detail.is_empty() {
        problem.title.clone()
    } else {
        problem.detail.clone()
    }
}

/// The part of Zeabur Identity's `OAuthClient` the client check reads.
#[derive(Debug, Deserialize)]
struct OAuthClient {
    #[serde(default)]
    spec: OAuthClientSpec,
}

#[derive(Debug, Default, Deserialize)]
struct OAuthClientSpec {
    /// The audiences its tokens are for.
    #[serde(default)]
    audiences: Vec<String>,
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::Arc;

    use axum::Router;
    use serde_json::{Value, json};
    use zeabur_api::access::SingleCluster;
    use zeabur_kube::k8s_openapi::api::core::v1::Namespace;
    use zeabur_kube::k8s_openapi::jiff::Timestamp;
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{DynamicObject, Identity, ServedResource};

    use super::*;

    #[test]
    fn a_forbidden_read_cannot_be_checked_and_a_down_cluster_is_unreachable() {
        let forbidden = Problem::new(Kind::Forbidden, "You cannot.");
        let failure = examine_failure(&forbidden);
        assert_eq!(failure.kind, crate::failure::Kind::CannotCheck);
        let down = Problem::new(Kind::Unavailable, "down");
        assert_eq!(
            examine_failure(&down).kind,
            crate::failure::Kind::Unreachable
        );
    }

    fn today() -> Timestamp {
        "2026-10-16T00:00:00Z".parse().unwrap()
    }

    fn api(cluster: &MemoryCluster) -> InProcess {
        InProcess::new(zeabur_api::router_with(
            Arc::new(SingleCluster(Arc::new(cluster.clone()))),
            zeabur_api::Options {
                clock: today,
                catalog: Some(Arc::new(zeabur_api::cluster::catalog::Fixture::default())),
                ..zeabur_api::Options::default()
            },
        ))
    }

    fn object(value: Value) -> DynamicObject {
        serde_json::from_value(value).unwrap()
    }

    fn zeabur_client(spec: &Value) -> DynamicObject {
        object(json!({
            "apiVersion": "identity.zeabur.com/v1alpha1", "kind": "OAuthClient",
            "metadata": {"name": "zeabur", "namespace": "zeabur-identity"},
            "spec": spec,
        }))
    }

    /// A cluster at `version`, with the Zeabur dashboard in `zeabur`, Zeabur Identity installed
    /// and Zeabur registered at it, as `zeabur:alice`.
    fn cluster(version: &str) -> MemoryCluster {
        let namespace = |name: &str| -> Namespace {
            serde_json::from_value(json!({"metadata": {"name": name}})).unwrap()
        };
        let dashboard = serde_json::from_value(json!({
            "metadata": {"name": "zeabur", "namespace": "zeabur", "labels": {
                "app.kubernetes.io/name": "zeabur", "app.kubernetes.io/instance": "zeabur",
            }},
        }))
        .unwrap();
        let identity_resource = |resource: &str, kind: &str| {
            ServedResource::readable(ZEABUR_IDENTITY_GROUP, "v1alpha1", resource, kind, true)
        };
        MemoryCluster::new(State {
            identity: Identity {
                username: "zeabur:alice".to_owned(),
                groups: vec!["zeabur:admins".to_owned()],
                ..Identity::default()
            },
            namespaces: vec![namespace("zeabur-identity"), namespace("zeabur")],
            objects: [(
                "zeabur".to_owned(),
                zeabur_kube::NamespaceObjects {
                    namespace: "zeabur".to_owned(),
                    deployments: vec![dashboard],
                    ..zeabur_kube::NamespaceObjects::default()
                },
            )]
            .into(),
            served: vec![
                identity_resource("oauthclients", "OAuthClient"),
                identity_resource("users", "User"),
            ],
            dynamic: vec![zeabur_client(&json!({
                "type": "Confidential",
                "redirectUris": ["https://zeabur.example.com/auth/callback"],
                "audiences": ["kubernetes"],
                "secretHash": format!("sha256:{}", "0".repeat(64)),
            }))],
            version: version.to_owned(),
            ..State::default()
        })
    }

    async fn report(cluster: &MemoryCluster) -> Report {
        examine(&api(cluster), cluster, "kubectl").await.unwrap()
    }

    fn check<'a>(report: &'a Report, name: &str) -> &'a Check {
        report.checks.iter().find(|c| c.name == name).unwrap()
    }

    fn status(report: &Report, name: &str) -> Status {
        check(report, name).status
    }

    /// Zeabur Identity's objects gone: its kinds, the `OAuthClient` and its namespace.
    fn without_zeabur_identity(s: &mut State) {
        s.served.clear();
        s.dynamic.clear();
        s.namespaces
            .retain(|n| n.metadata.name.as_deref() != Some(ZEABUR_IDENTITY_NAMESPACE));
    }

    fn refuse_capabilities(cluster: &MemoryCluster) {
        cluster.update(|s| {
            s.served.push(ServedResource::readable(
                "apiextensions.k8s.io",
                "v1",
                "customresourcedefinitions",
                "CustomResourceDefinition",
                false,
            ));
            s.forbidden_resources
                .insert("customresourcedefinitions.apiextensions.k8s.io".to_owned());
        });
    }

    #[tokio::test]
    async fn a_supported_version_and_zeabur_registered_at_zeabur_identity_are_ok() {
        let report = report(&cluster("v1.36.5+k3s1")).await;
        for name in [
            "cluster-version",
            "cluster-gaps",
            "zeabur-identity-installed",
            "zeabur-identity-client",
            "zeabur-identity-user",
        ] {
            assert_eq!(status(&report, name), Status::Ok, "{name}: {report:#?}");
        }
        assert_eq!(
            check(&report, "cluster-version").findings,
            ["kube-apiserver v1.36.5+k3s1 (1.36, end of life 2027-06-28)"]
        );
        assert_eq!(
            check(&report, "zeabur-identity-user").findings,
            ["signed in through Zeabur Identity as zeabur:alice"]
        );
        // Not readable through RBAC: said, never guessed.
        assert_eq!(
            status(&report, "zeabur-identity-issuer-trust"),
            Status::Skipped
        );
    }

    #[tokio::test]
    async fn the_versions_status_is_the_apis_badge() {
        let report = report(&cluster("v1.34.3+k3s1")).await;
        let version = check(&report, "cluster-version");
        assert_eq!(version.status, Status::Warning);
        assert_eq!(
            version.findings.get(1).map(String::as_str),
            Some("1.34 gets critical fixes only, until 2026-10-27")
        );
        assert!(version.fix.is_some());

        let cluster = cluster("v1.33.9+k3s1");
        refuse_capabilities(&cluster);
        let report = examine(&api(&cluster), &cluster, "kubectl").await.unwrap();
        assert_eq!(status(&report, "cluster-version"), Status::Critical);
        assert_eq!(report.exit_code(), 2);
    }

    #[tokio::test]
    async fn an_unfinished_installation_raises_the_component_check() {
        use axum::routing::post;
        use axum::{Json, Router};
        use zeabur_api::cluster::components::progress::ComponentProgress;
        let cases: BTreeMap<String, ComponentProgress> =
            serde_json::from_str(include_str!("../../../fixtures/component-progress.json"))
                .unwrap();
        for (case, status, advice) in [
            ("completedJob", Status::Critical, "Check the settings"),
            (
                "interrupted",
                Status::Warning,
                "Review the remaining changes",
            ),
            ("abort", Status::Critical, "Update K3s"),
        ] {
            let plan = serde_json::json!({"progress":cases[case]});
            let api = InProcess::new(Router::new().route(
                "/api/v1/cluster/components/cert-manager/plan",
                post(async move || Json(plan)),
            ));
            let list = CapabilityList {
                catalogue_commit: String::new(),
                items: vec![],
                unfinished: ["cert-manager".to_owned()].into(),
            };
            let check = components(&api, &Ok(list)).await;
            assert_eq!(check.status, status);
            assert!(check.findings.iter().any(|f| {
                f.contains("zeaburctl components status cert-manager")
                    && f.contains(advice)
                    && !f.contains("v1.36.3")
                    && !f.contains("cert-manager/")
                    && !f.contains('\n')
            }));
        }
    }

    #[tokio::test]
    async fn missing_components_are_not_a_finding() {
        let report = report(&cluster("v1.36.5+k3s1")).await;
        let components = check(&report, "components");
        assert_eq!(components.status, Status::Ok, "{components:#?}");
        assert!(components.findings.is_empty(), "{components:#?}");
    }

    #[tokio::test]
    async fn a_cluster_without_the_zeabur_dashboard_skips_zeabur_identity() {
        let cluster = cluster("v1.36.5+k3s1");
        refuse_capabilities(&cluster);
        cluster.update(|s| {
            without_zeabur_identity(s);
            s.objects.clear();
            s.identity.username = "kubernetes-admin".to_owned();
        });
        let report = report(&cluster).await;
        for name in [
            "zeabur-identity-installed",
            "zeabur-identity-client",
            "zeabur-identity-user",
            "zeabur-identity-issuer-trust",
        ] {
            let check = check(&report, name);
            assert_eq!(check.status, Status::Skipped, "{name}");
            assert_eq!(
                check.findings,
                [
                    "skipped: Zeabur Identity is only for the Zeabur dashboard, which no project \
                     you can see runs"
                ],
                "{name}"
            );
        }
        assert_eq!(report.exit_code(), 0);
    }

    /// Whoever cannot read every project cannot tell the dashboard is absent: the checks run as
    /// on a cluster that has it.
    #[tokio::test]
    async fn zeabur_identity_is_checked_when_the_zeabur_dashboard_cannot_be_looked_for() {
        let cluster = cluster("v1.36.5+k3s1");
        cluster.update(|s| {
            without_zeabur_identity(s);
            s.objects.clear();
            s.forbidden_in_namespaces
                .insert("deployments.apps".to_owned());
        });
        assert_eq!(
            status(&report(&cluster).await, "zeabur-identity-installed"),
            Status::Warning
        );

        cluster.update(|s| {
            s.forbidden_in_namespaces.clear();
            s.forbidden_namespaces.insert("zeabur".to_owned());
        });
        assert_eq!(
            status(&report(&cluster).await, "zeabur-identity-installed"),
            Status::Warning
        );
    }

    #[tokio::test]
    async fn a_policy_ignored_by_the_network_needs_an_administrator() {
        for (version, namespace, warns) in [
            ("v1.35.7+kubesolo-v1.2.3", "other", true),
            ("v1.36.5+k3s1", "kube-system", true),
            ("v1.36.5+k3s1", "other", false),
        ] {
            let cluster = cluster(version);
            cluster.update(|s| {
                s.namespaces.push(serde_json::from_value(json!({"metadata":{
                    "name":"shop","labels":{"zeabur.com/project":"shop"}
                }})).unwrap());
                s.namespaces.push(serde_json::from_value(json!({"metadata":{
                    "name":namespace,"annotations":{"zeabur.com/network-policy-enforcement":"disabled"}
                }})).unwrap());
                s.served.push(ServedResource::readable(
                    "networking.k8s.io", "v1", "networkpolicies", "NetworkPolicy", true,
                ));
                s.dynamic.push(object(json!({
                    "apiVersion":"networking.k8s.io/v1","kind":"NetworkPolicy",
                    "metadata":{"name":"zeabur-project","namespace":"shop"}
                })));
            });
            let result = report(&cluster).await;
            let gaps = check(&result, "cluster-gaps");
            assert_eq!(
                gaps.findings
                    .iter()
                    .any(|f| f.starts_with("network-policy-not-enforced: Namespace shop")),
                warns,
                "{gaps:#?}"
            );
            if warns {
                assert_eq!(gaps.status, Status::Warning);
                assert!(
                    gaps.fix
                        .as_deref()
                        .unwrap()
                        .contains("enable NetworkPolicy enforcement")
                );
            }
        }
    }

    #[tokio::test]
    async fn a_project_without_build_permissions_names_the_fix() {
        let cluster = cluster("v1.36.5+k3s1");
        cluster.update(|s| {
            s.namespaces.push(serde_json::from_value(json!({
                "metadata": {"name": "shop", "labels": {"zeabur.com/project": "true"}}
            })).unwrap());
            s.dynamic.push(object(json!({
                "apiVersion": "rbac.authorization.k8s.io/v1", "kind": "ClusterRole",
                "metadata": {"name": "custom", "labels": {"builder.zeabur.com/controller-namespace": "ci"}}
            })));
        });
        let report = report(&cluster).await;
        let gaps = check(&report, "cluster-gaps");
        assert_eq!(gaps.status, Status::Warning);
        assert!(
            gaps.findings
                .iter()
                .any(|f| f.contains("builds-permission") && f.contains("shop"))
        );
        assert!(gaps.fix.as_deref().unwrap().contains("allow builds"));
    }

    #[tokio::test]
    async fn a_retired_ingress_controller_is_a_cluster_gap_with_its_fix() {
        let cluster = cluster("v1.36.5+k3s1");
        cluster.update(|s| {
            s.served.push(ServedResource::readable(
                "networking.k8s.io",
                "v1",
                "ingressclasses",
                "IngressClass",
                false,
            ));
            s.dynamic.push(object(json!({
                "apiVersion": "networking.k8s.io/v1", "kind": "IngressClass",
                "metadata": {"name": "nginx"},
                "spec": {"controller": "k8s.io/ingress-nginx"},
            })));
        });
        let report = report(&cluster).await;
        let gaps = check(&report, "cluster-gaps");
        assert_eq!(gaps.status, Status::Warning);
        assert_eq!(
            gaps.findings,
            [
                "retired-ingress-controller: IngressClass nginx (class nginx, controller \
                 k8s.io/ingress-nginx)"
            ]
        );
        assert!(
            gaps.fix
                .as_deref()
                .is_some_and(|f| f.starts_with("install traefik (https://")),
            "{gaps:#?}"
        );
    }

    #[tokio::test]
    async fn refused_reads_are_skipped_with_the_rule_the_api_names() {
        let cluster = cluster("v1.36.5+k3s1");
        refuse_capabilities(&cluster);
        cluster.update(|s| {
            s.forbidden_in_namespaces
                .insert("oauthclients.identity.zeabur.com".to_owned());
            s.forbidden_resources.insert("namespaces".to_owned());
        });
        let report = report(&cluster).await;
        let components = check(&report, "components");
        assert_eq!(components.status, Status::Skipped);
        assert_eq!(
            components.findings,
            [
                "skipped: needs get customresourcedefinitions.apiextensions.k8s.io/helmchartconfigs.helm.cattle.io"
            ]
        );
        let client = check(&report, "zeabur-identity-client");
        assert_eq!(client.status, Status::Skipped);
        assert_eq!(
            client.findings,
            ["skipped: needs get oauthclients.identity.zeabur.com/zeabur in zeabur-identity"]
        );
        assert!(client.fix.is_some(), "{client:#?}");
        let installed = check(&report, "zeabur-identity-installed");
        assert_eq!(installed.status, Status::Ok);
        assert!(
            installed
                .findings
                .contains(&"skipped: needs get namespaces/zeabur-identity".to_owned()),
            "{installed:#?}"
        );
        // Nothing left to fix: refusals are not failures.
        assert_eq!(report.exit_code(), 0);
    }

    #[tokio::test]
    async fn a_missing_or_misconfigured_zeabur_identity_is_named() {
        let absent = cluster("v1.36.5+k3s1");
        absent.update(without_zeabur_identity);
        let without = report(&absent).await;
        assert_eq!(
            status(&without, "zeabur-identity-installed"),
            Status::Warning
        );
        assert_eq!(status(&without, "zeabur-identity-client"), Status::Skipped);

        // The namespace without the kinds: half installed.
        let half = cluster("v1.36.5+k3s1");
        half.update(|s| {
            s.served.clear();
            s.dynamic.clear();
        });
        assert_eq!(
            status(&report(&half).await, "zeabur-identity-installed"),
            Status::Critical
        );

        let unregistered = cluster("v1.36.5+k3s1");
        unregistered.update(|s| s.dynamic.clear());
        let found = report(&unregistered).await;
        let client = check(&found, "zeabur-identity-client");
        assert_eq!(client.status, Status::Warning);
        assert!(
            client
                .fix
                .as_deref()
                .is_some_and(|f| f.starts_with("zeabur-identityctl client create zeabur ")),
            "{client:#?}"
        );

        let misconfigured = cluster("v1.36.5+k3s1");
        misconfigured.update(|s| {
            s.dynamic = vec![zeabur_client(&json!({
                "type": "Public",
                "redirectUris": ["https://zeabur.example.com/auth/callback"],
                "audiences": ["zeabur"],
            }))];
        });
        let found = report(&misconfigured).await;
        let client = check(&found, "zeabur-identity-client");
        assert_eq!(client.status, Status::Critical);
        assert_eq!(
            client.findings,
            [
                "OAuthClient zeabur-identity/zeabur does not get tokens for kubernetes: \
                 kube-apiserver refuses them",
            ]
        );
    }

    #[tokio::test]
    async fn an_identity_without_zeabur_identity_prefix_is_a_warning_when_zeabur_identity_is_installed()
     {
        let cluster = cluster("v1.36.5+k3s1");
        cluster.update(|s| s.identity.username = "kubernetes-admin".to_owned());
        let report = report(&cluster).await;
        assert_eq!(status(&report, "zeabur-identity-installed"), Status::Ok);
        let identity = check(&report, "zeabur-identity-user");
        assert_eq!(identity.status, Status::Warning);
        assert_eq!(
            identity.findings,
            [r#"you are "kubernetes-admin", not a Zeabur Identity user"#]
        );
        assert_eq!(
            identity.fix.as_deref(),
            Some(
                "switch to a context that signs in through Zeabur Identity, then run doctor again"
            )
        );
        assert_eq!(report.exit_code(), 1);
    }

    /// Without Zeabur Identity, `zeabur-identity-installed` already warns: the identity is not a
    /// second warning.
    #[tokio::test]
    async fn an_identity_without_zeabur_identity_prefix_is_skipped_without_zeabur_identity() {
        let cluster = cluster("v1.36.5+k3s1");
        cluster.update(|s| {
            s.identity.username = "kubernetes-admin".to_owned();
            without_zeabur_identity(s);
        });
        let report = report(&cluster).await;
        assert_eq!(
            status(&report, "zeabur-identity-installed"),
            Status::Warning
        );
        let identity = check(&report, "zeabur-identity-user");
        assert_eq!(identity.status, Status::Skipped);
        assert_eq!(
            identity.findings,
            ["skipped: you are kubernetes-admin, not signed in with a Zeabur Identity token"]
        );
        assert_eq!(identity.fix, None);
    }

    /// The binding that the chart of `release` gives the set-up Job `name` in `apps`.
    fn setup_binding(release: &str, name: &str) -> DynamicObject {
        object(json!({
            "apiVersion": "rbac.authorization.k8s.io/v1", "kind": "ClusterRoleBinding",
            "metadata": {"name": name, "labels": {
                "app.kubernetes.io/name": "zeabur", "app.kubernetes.io/instance": release,
            }},
            "roleRef": {"apiGroup": "rbac.authorization.k8s.io", "kind": "ClusterRole",
                        "name": "cluster-admin"},
            "subjects": [{"kind": "ServiceAccount", "name": name, "namespace": "apps"}],
        }))
    }

    /// The set-up Job `zeabur-components` in `apps`, with a condition of each of `conditions`.
    fn setup_job(conditions: &[&str]) -> DynamicObject {
        let conditions: Vec<_> = conditions
            .iter()
            .map(|type_| json!({"type": type_, "status": "True"}))
            .collect();
        object(json!({
            "apiVersion": "batch/v1", "kind": "Job",
            "metadata": {"name": "zeabur-components", "namespace": "apps"},
            "status": {"conditions": conditions},
        }))
    }

    /// [`cluster`] with `objects`, where the person may read bindings and Jobs.
    fn installed(objects: Vec<DynamicObject>) -> MemoryCluster {
        let cluster = cluster("v1.36.5+k3s1");
        cluster.update(|s| {
            s.served.extend([
                ServedResource::readable(
                    "rbac.authorization.k8s.io",
                    "v1",
                    "clusterrolebindings",
                    "ClusterRoleBinding",
                    false,
                ),
                ServedResource::readable("batch", "v1", "jobs", "Job", true),
            ]);
            s.dynamic.extend(objects);
        });
        cluster
    }

    async fn setup_check(cluster: &MemoryCluster) -> Check {
        check(&report(cluster).await, "setup-rights").clone()
    }

    #[tokio::test]
    async fn rights_left_after_the_set_up_job_are_a_warning_with_the_command_that_removes_them() {
        let binding = || setup_binding("zeabur", "zeabur-components");
        for (objects, ended) in [
            (vec![binding()], "is gone"),
            (vec![binding(), setup_job(&["Failed"])], "failed"),
            (
                vec![binding(), setup_job(&["SuccessCriteriaMet", "Complete"])],
                "finished",
            ),
        ] {
            let check = setup_check(&installed(objects)).await;
            assert_eq!(check.status, Status::Warning, "{check:#?}");
            assert_eq!(
                check.findings,
                [format!(
                    "ClusterRoleBinding zeabur-components is left over from the installation: \
                     Job apps/zeabur-components {ended}"
                )]
            );
            assert_eq!(
                check.fix.as_deref(),
                Some("kubectl delete clusterrolebinding zeabur-components")
            );
        }
    }

    #[tokio::test]
    async fn the_command_of_a_fix_names_the_context_that_was_examined() {
        let cluster = installed(vec![setup_binding("zeabur", "zeabur-components")]);
        let report = examine(&api(&cluster), &cluster, &kubectl(Some("it's production")))
            .await
            .unwrap();
        assert_eq!(
            check(&report, "setup-rights").fix.as_deref(),
            Some(
                r"kubectl --context 'it'\''s production' delete clusterrolebinding zeabur-components"
            )
        );
    }

    #[tokio::test]
    async fn a_set_up_job_that_runs_keeps_its_rights() {
        let cluster = installed(vec![
            setup_binding("zeabur", "zeabur-components"),
            setup_job(&[]),
        ]);
        let check = setup_check(&cluster).await;
        assert_eq!(check.status, Status::Ok, "{check:#?}");
        assert_eq!(
            check.findings,
            ["the installation is not done yet: Job apps/zeabur-components is still running"]
        );
        assert_eq!(check.fix, None);
    }

    #[tokio::test]
    async fn rights_that_cannot_be_read_are_never_ok() {
        let cluster = installed(vec![setup_binding("zeabur", "zeabur-components")]);
        cluster.update(|s| {
            s.forbidden_in_namespaces.insert("jobs.batch".to_owned());
        });
        let check = setup_check(&cluster).await;
        assert_eq!(check.status, Status::Skipped, "{check:#?}");
        assert_eq!(
            check.findings,
            ["skipped: needs get jobs.batch/zeabur-components in apps"]
        );

        cluster.update(|s| {
            s.forbidden_resources
                .insert("clusterrolebindings.rbac.authorization.k8s.io".to_owned());
        });
        let check = setup_check(&cluster).await;
        assert_eq!(check.status, Status::Skipped, "{check:#?}");
        assert_eq!(
            check.findings,
            ["skipped: needs list clusterrolebindings.rbac.authorization.k8s.io"]
        );
    }

    /// The chart cuts names at 63 characters. A binding of another name is not the Job's.
    #[tokio::test]
    async fn only_the_set_up_jobs_binding_is_looked_for_under_any_release_name() {
        let release = "a-release-name-as-long-as-helm-lets-a-person-choose-1";
        let cut = "a-release-name-as-long-as-helm-lets-a-person-choose-1-zeabur-co";
        for (release, name, warns) in [
            ("shop", "shop-zeabur-components", true),
            (release, cut, true),
            ("argo-application", "zeabur-components", true),
            ("zeabur", "zeabur-administrators", false),
        ] {
            let check = setup_check(&installed(vec![setup_binding(release, name)])).await;
            assert_eq!(check.status == Status::Warning, warns, "{name}: {check:#?}");
        }
    }

    #[tokio::test]
    async fn checks_that_cannot_run_are_errors_and_exit_3() {
        let cluster = cluster("v1.36.5+k3s1");
        cluster.update(|s| s.busy = Some(1));
        let report = report(&cluster).await;
        assert_eq!(status(&report, "cluster-version"), Status::Error);
        assert_eq!(status(&report, "components"), Status::Error);
        assert_eq!(report.exit_code(), 3);

        // No answer to who the person is: the cluster cannot be reached.
        assert!(
            examine(&InProcess::new(Router::new()), &cluster, "kubectl")
                .await
                .is_err()
        );
    }

    #[test]
    fn the_most_serious_result_sets_the_exit_code() {
        let run = |statuses: &[Status]| {
            Report {
                checks: statuses
                    .iter()
                    .map(|&status| Check {
                        status,
                        ..Check::new("check")
                    })
                    .collect(),
            }
            .exit_code()
        };
        assert_eq!(run(&[]), 0);
        assert_eq!(run(&[Status::Ok, Status::Skipped]), 0);
        assert_eq!(run(&[Status::Ok, Status::Warning]), 1);
        assert_eq!(run(&[Status::Error, Status::Warning]), 1);
        assert_eq!(run(&[Status::Warning, Status::Critical, Status::Error]), 2);
        assert_eq!(run(&[Status::Ok, Status::Error]), 3);
    }

    /// The JSON and the text of one run, against `tests/golden/` (regenerate with
    /// `ZEABUR_UPDATE_GOLDEN=1`). Components are refused so the run does not follow the
    /// catalogue.
    #[tokio::test]
    async fn the_output_matches_its_golden_files() {
        let cluster = cluster("v1.34.3+k3s1");
        refuse_capabilities(&cluster);
        let report = report(&cluster).await;
        let outputs = [
            (
                "doctor.json",
                format!("{}\n", serde_json::to_string_pretty(&report).unwrap()),
            ),
            ("doctor.txt", report.text()),
        ];
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden");
        let update = std::env::var_os("ZEABUR_UPDATE_GOLDEN").is_some();
        let mut stale = Vec::new();
        for (file, text) in outputs {
            let path = dir.join(file);
            if update {
                std::fs::create_dir_all(&dir).unwrap();
                std::fs::write(&path, &text).unwrap();
            } else if std::fs::read_to_string(&path).ok().as_deref() != Some(&text) {
                stale.push(file);
            }
        }
        assert!(
            stale.is_empty(),
            "stale golden files (regenerate with ZEABUR_UPDATE_GOLDEN=1): {stale:?}"
        );
    }
}
