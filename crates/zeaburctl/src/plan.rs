//! `zeaburctl plan` and `zeaburctl apply`: the web interface's review path on the command line.
//! `plan` asks `POST /api/v1/projects/{project}/plan` for the writes of a change and saves them in
//! a file; `apply` sends that file's changes and writes back to `/apply` unchanged, as the web
//! interface does. The writes keep their preconditions, so the server refuses a plan that no
//! longer matches the cluster.

use std::collections::BTreeMap;
use std::io::IsTerminal as _;
use std::path::PathBuf;
use std::process::ExitCode;

use serde::{Deserialize, Serialize};
use zeabur_api::projects::writes::risk::{RiskLevel, RiskReason};
use zeabur_api::projects::writes::{ApplyRequest, ApplyResponse, PlanResponse, ReviewedWrite};
use zeabur_core::problem::Problem;
use zeabur_plan::{Change, PlanRequest, TemplateChange, Write};

use crate::in_process::InProcess;
use crate::output;

/// How a command prints its result.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub(crate) enum Output {
    /// Lines for a person.
    Text,
    /// The API's answer, as JSON.
    Json,
}

#[derive(Debug, clap::Args)]
#[command(group = clap::ArgGroup::new("change").required(true).multiple(false))]
pub(crate) struct PlanArgs {
    /// The project: its namespace.
    #[arg(long)]
    project: String,
    /// Deploy this Zeabur Catalog template, by id, such as `miniflux`.
    #[arg(long, group = "change")]
    template: Option<String>,
    /// Create the objects of this YAML file (`-` reads standard input), one per document.
    #[arg(short = 'f', long = "filename", group = "change")]
    file: Option<PathBuf>,
    /// Plan this request: a JSON `PlanRequest` (`{"changes": [...]}`), as the API documents it.
    #[arg(long, group = "change")]
    request: Option<PathBuf>,
    /// The template's domain, for a template that routes one.
    #[arg(long, requires = "template")]
    domain: Option<String>,
    /// The cert-manager `ClusterIssuer` Zeabur uses (the chart's `domains.clusterIssuer`), for a
    /// template that asks for certificates.
    #[arg(long, requires = "template")]
    cluster_issuer: Option<String>,
    /// A template input, as `<name>=<value>`; repeat it for each input.
    #[arg(long = "set", value_parser = input, requires = "template")]
    inputs: Vec<(String, String)>,
    /// Where to save the plan, for `zeaburctl apply`. It holds the values you gave; keep it
    /// private.
    #[arg(short, long, default_value = "plan.json")]
    out: PathBuf,
    /// How to print the plan.
    #[arg(long, value_enum, default_value_t = Output::Text)]
    output: Output,
    /// The kubeconfig context to use (default: the current one).
    #[arg(long)]
    context: Option<String>,
}

#[derive(Debug, clap::Args)]
pub(crate) struct ApplyArgs {
    /// The plan file `zeaburctl plan` saved.
    plan: PathBuf,
    /// Apply without asking. Without a terminal, apply asks for this.
    #[arg(long)]
    yes: bool,
    /// How to print what was written.
    #[arg(long, value_enum, default_value_t = Output::Text)]
    output: Output,
    /// The kubeconfig context to use (default: the current one).
    #[arg(long)]
    context: Option<String>,
}

fn input(text: &str) -> Result<(String, String), String> {
    text.split_once('=')
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .ok_or_else(|| format!("{text} is not <name>=<value>"))
}

/// The part of `GET /api/v1/cluster/templates/{id}` a template change names.
#[derive(Debug, Deserialize)]
struct Revision {
    revision: String,
}

/// What `plan` saves and `apply` reads.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlanFile {
    project: String,
    changes: Vec<Change>,
    plan: PlanResponse,
}

impl PlanFile {
    fn apply_request(&self) -> ApplyRequest {
        ApplyRequest {
            changes: self.changes.clone(),
            writes: self
                .plan
                .plan
                .objects
                .iter()
                .map(|o| ReviewedWrite {
                    target: o.target.clone(),
                    write: o.write.clone(),
                    fill: o.fill.clone(),
                    change: o.change,
                })
                .collect(),
            via: None,
        }
    }
}

pub(crate) async fn plan(args: &PlanArgs) -> ExitCode {
    finish(run_plan(args).await)
}

pub(crate) async fn apply(args: &ApplyArgs) -> ExitCode {
    finish(run_apply(args).await)
}

fn finish(result: Result<(), String>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            output::error(&message);
            ExitCode::FAILURE
        }
    }
}

async fn run_plan(args: &PlanArgs) -> Result<(), String> {
    let mut settings = zeabur_api::Settings::default();
    settings
        .domains
        .cluster_issuer
        .clone_from(&args.cluster_issuer);
    let api = InProcess::from_kubeconfig(args.context.as_deref(), settings).await?;
    let changes = changes(args, &api).await?;
    let file = make_plan(&api, &args.project, changes)
        .await
        .map_err(|problem| said(&problem))?;
    let json = serde_json::to_vec_pretty(&file).map_err(|e| e.to_string())?;
    save(&args.out, &json)
        .map_err(|e| format!("cannot save the plan to {}: {e}", args.out.display()))?;
    match args.output {
        Output::Json => output::report(&json_line(&file.plan)?),
        Output::Text => {
            output::report(&summary(&file));
            output::info(&format!(
                "Saved to {0}. Apply it with: zeaburctl apply {0}",
                args.out.display()
            ));
        }
    }
    Ok(())
}

async fn run_apply(args: &ApplyArgs) -> Result<(), String> {
    let text = std::fs::read(&args.plan)
        .map_err(|e| format!("cannot read {}: {e}", args.plan.display()))?;
    let file: PlanFile = serde_json::from_slice(&text)
        .map_err(|e| format!("{} is not a plan zeaburctl saved: {e}", args.plan.display()))?;
    if !args.yes {
        if !std::io::stdin().is_terminal() {
            return Err(
                "apply asks before it writes; add --yes to apply without asking".to_owned(),
            );
        }
        output::info(&summary(&file));
        let answer = output::ask("Apply this plan? [y/N] ").unwrap_or_default();
        if !matches!(answer.trim(), "y" | "Y" | "yes") {
            return Err("nothing was written".to_owned());
        }
    }
    let api = InProcess::from_kubeconfig(args.context.as_deref(), zeabur_api::Settings::default())
        .await?;
    let applied = send_apply(&api, &file)
        .await
        .map_err(|problem| said(&problem))?;
    match args.output {
        Output::Json => output::report(&json_line(&applied)?),
        Output::Text => output::report(&format!(
            "Applied {} writes to {}.\n",
            applied.applied.len(),
            file.project
        )),
    }
    Ok(())
}

/// Writes `bytes` to `path` readable by its owner only: a plan holds the values it was given.
fn save(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write as _;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(path)?;
    // `mode` applies only when the file is new; an older plan keeps its mode otherwise.
    #[cfg(unix)]
    file.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
    file.write_all(bytes)
}

/// The changes `args` asks for.
async fn changes(args: &PlanArgs, api: &InProcess) -> Result<Vec<Change>, String> {
    if let Some(id) = &args.template {
        let view: Revision = api
            .get(&format!("/api/v1/cluster/templates/{id}"))
            .await
            .map_err(|problem| said(&problem))?;
        return Ok(vec![Change::Template(TemplateChange {
            template: id.clone(),
            revision: view.revision,
            domain: args.domain.clone(),
            inputs: args.inputs.iter().cloned().collect(),
        })]);
    }
    if let Some(path) = &args.file {
        return Ok(creates(&read(path)?));
    }
    if let Some(path) = &args.request {
        let request: PlanRequest = serde_json::from_str(&read(path)?)
            .map_err(|e| format!("{} is not a PlanRequest: {e}", path.display()))?;
        return Ok(request.changes);
    }
    Err("say what to plan: --template, -f or --request".to_owned())
}

fn read(path: &PathBuf) -> Result<String, String> {
    if path.as_os_str() == "-" {
        std::io::read_to_string(std::io::stdin()).map_err(|e| e.to_string())
    } else {
        std::fs::read_to_string(path).map_err(|e| format!("cannot read {}: {e}", path.display()))
    }
}

/// One `create` change per YAML document of `text` that holds something, in written order, as
/// the web interface's Create from YAML sends them.
fn creates(text: &str) -> Vec<Change> {
    let is_separator = |line: &str| {
        ["---", "..."].iter().any(|mark| {
            line.strip_prefix(mark)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with(char::is_whitespace))
        })
    };
    let mut documents = vec![Vec::new()];
    for line in text.lines() {
        if is_separator(line) {
            documents.push(Vec::new());
        } else if let Some(document) = documents.last_mut() {
            document.push(line);
        }
    }
    documents
        .into_iter()
        .filter(|lines| {
            lines.iter().any(|l| {
                let l = l.trim_start();
                !l.is_empty() && !l.starts_with('#')
            })
        })
        .map(|lines| Change::Create {
            object: serde_json::Value::Null,
            yaml: Some(lines.join("\n")),
            generate: BTreeMap::new(),
        })
        .collect()
}

async fn make_plan(
    api: &InProcess,
    project: &str,
    changes: Vec<Change>,
) -> Result<PlanFile, Box<Problem>> {
    let request = PlanRequest { changes };
    let plan = api
        .post(&format!("/api/v1/projects/{project}/plan"), &request)
        .await?;
    Ok(PlanFile {
        project: project.to_owned(),
        changes: request.changes,
        plan,
    })
}

async fn send_apply(api: &InProcess, file: &PlanFile) -> Result<ApplyResponse, Box<Problem>> {
    api.post(
        &format!("/api/v1/projects/{}/apply", file.project),
        &file.apply_request(),
    )
    .await
}

/// A problem as the API said it, with its fix.
fn said(problem: &Problem) -> String {
    if problem.fix.is_empty() {
        problem.detail.clone()
    } else {
        format!("{}\n{}", problem.detail, problem.fix)
    }
}

fn json_line<T: Serialize>(value: &T) -> Result<String, String> {
    serde_json::to_string(value)
        .map(|text| text + "\n")
        .map_err(|e| e.to_string())
}

/// The plan in lines: its risk, each write with the fields a tool writes back, and the warnings.
fn summary(file: &PlanFile) -> String {
    let response = &file.plan;
    let mut lines = vec![format!(
        "Plan for project {}: {} writes, {} risk.",
        file.project,
        response.plan.objects.len(),
        level(response.risk.level)
    )];
    lines.extend(
        response
            .risk
            .reasons
            .iter()
            .map(|cause| format!("  ! {}", reason(cause.reason))),
    );
    for object in &response.plan.objects {
        let target = &object.target;
        lines.push(format!(
            "  {:<6} {} {} {}",
            verb(&object.write),
            target.api_version,
            target.kind,
            target.name
        ));
        lines.extend(
            object
                .owners
                .iter()
                .filter(|owner| !owner.reappliers.is_empty())
                .map(|owner| {
                    let tools: Vec<String> = owner
                        .reappliers
                        .iter()
                        .map(|tool| {
                            serde_json::to_value(tool)
                                .ok()
                                .and_then(|v| v.as_str().map(str::to_owned))
                                .unwrap_or_default()
                        })
                        .collect();
                    format!(
                        "         {} is also written by {}, which writes it back",
                        owner.path,
                        tools.join(", ")
                    )
                }),
        );
        lines.extend(object.warnings.iter().map(|w| format!("         {w}")));
    }
    lines.extend(response.plan.warnings.iter().map(|warning| {
        format!(
            "  warning: {}",
            serde_json::to_string(warning).unwrap_or_default()
        )
    }));
    lines.join("\n") + "\n"
}

const fn verb(write: &Write) -> &'static str {
    match write {
        Write::Create { .. } => "create",
        Write::Apply { .. } => "apply",
        Write::Patch { .. } | Write::MergePatch { .. } | Write::EphemeralContainers { .. } => {
            "patch"
        }
        Write::Delete { .. } => "delete",
    }
}

const fn level(level: RiskLevel) -> &'static str {
    match level {
        RiskLevel::Low => "low",
        RiskLevel::Normal => "normal",
        RiskLevel::High => "high",
    }
}

const fn reason(reason: RiskReason) -> &'static str {
    match reason {
        RiskReason::FewPods => {
            "A restart with fewer than two ready pods stops serving for a moment."
        }
        RiskReason::ScaleToZero => "Scaling to zero stops the workload.",
        RiskReason::DeletesKeys => "It removes ConfigMap or Secret keys.",
        RiskReason::Rollback => "It rolls a workload back.",
        RiskReason::Storage => {
            "A storage change: a claim cannot shrink, and a mount replaces the pods."
        }
        RiskReason::YamlEdit => "It writes YAML as typed.",
        RiskReason::RemovesDomain => "It removes a domain.",
        RiskReason::Isolates => "A NetworkPolicy or egress limit shuts pods off.",
        RiskReason::OpensPort => "It opens a port to the internet.",
        RiskReason::Deletes => "It deletes, which cannot be taken back.",
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use serde_json::json;
    use zeabur_api::access::SingleCluster;
    use zeabur_kube::Identity;
    use zeabur_kube::k8s_openapi::api::core::v1::Namespace;
    use zeabur_kube::memory::{MemoryCluster, State};

    use super::*;

    const SERVICE: &str = "apiVersion: v1
kind: Service
metadata:
  name: api
spec:
  selector: {app: api}
  ports:
    - port: 80
";

    fn api() -> InProcess {
        let shop: Namespace = serde_json::from_value(
            json!({"metadata": {"name": "shop", "labels": {"zeabur.com/project": "true"}}}),
        )
        .unwrap();
        let cluster = MemoryCluster::new(State {
            identity: Identity {
                username: "alice".to_owned(),
                groups: Vec::new(),
            },
            namespaces: vec![shop],
            ..State::default()
        });
        InProcess::new(zeabur_api::router_with(
            Arc::new(SingleCluster(Arc::new(cluster))),
            zeabur_api::Options::default(),
        ))
    }

    /// The saved file is what apply reads: once applied, the same file is refused, because its
    /// writes no longer match the cluster.
    #[tokio::test]
    async fn a_saved_plan_applies_once_and_is_refused_after() {
        let api = api();
        let planned = make_plan(&api, "shop", creates(SERVICE)).await.unwrap();
        assert!(
            summary(&planned).contains("create v1 Service api"),
            "{}",
            summary(&planned)
        );
        let saved: PlanFile =
            serde_json::from_slice(&serde_json::to_vec(&planned).unwrap()).unwrap();
        let applied = send_apply(&api, &saved).await.unwrap();
        assert_eq!(applied.applied.len(), 1);
        assert!(send_apply(&api, &saved).await.is_err());
    }

    fn yaml_of(change: &Change) -> &str {
        let Change::Create {
            yaml: Some(yaml), ..
        } = change
        else {
            panic!("not a create: {change:?}")
        };
        yaml
    }

    #[test]
    fn each_document_with_content_is_one_create_in_written_order() {
        let changes = creates(
            "# a comment only\n---\napiVersion: v1\nkind: ConfigMap\n--- # next\n\n...\nkind: Secret\n",
        );
        assert_eq!(changes.len(), 2, "{changes:?}");
        assert_eq!(yaml_of(&changes[0]), "apiVersion: v1\nkind: ConfigMap");
        assert_eq!(yaml_of(&changes[1]), "kind: Secret");
        assert_eq!(creates("key: ---value\n").len(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn a_saved_plan_is_readable_by_its_owner_only_even_over_an_older_file() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().expect("a temporary directory");
        let path = dir.path().join("plan.json");
        std::fs::write(&path, "old").expect("an older plan");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).expect("mode");
        save(&path, b"new").expect("the plan is saved");
        let mode = std::fs::metadata(&path)
            .expect("metadata")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
        assert_eq!(std::fs::read_to_string(&path).expect("the plan"), "new");
    }
}
