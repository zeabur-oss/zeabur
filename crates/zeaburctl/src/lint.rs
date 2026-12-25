//! `zeaburctl lint`: what a namespace and the cluster are missing, and why services fail, as the
//! person whose kubeconfig this is may see them.
//!
//! The findings are the API's, read in this process ([`InProcess`]) and not judged again: gaps
//! from `GET /projects/{project}/gaps` and `GET /cluster/gaps`, problems from
//! `GET /projects/{project}/problems` and, for every namespace, `GET /cluster/problems`. The API
//! reads any namespace, whether or not it is a project. A read that gave nothing is listed in
//! `skipped`; it is not a finding.
//!
//! # Exit codes
//!
//! 0 for advice at most, 1 for a warning, 2 when a service fails, 3 when nothing could be read, 5
//! when a part was not read. The most serious one wins, in the order 2, 1, 5.

use std::process::ExitCode;

use futures_util::StreamExt as _;
use serde::Serialize;
use zeabur_api::gaps::GapList;
use zeabur_api::problems::ProblemList;
use zeabur_api::views::ProjectList;
use zeabur_core::dns::is_dns_label;
use zeabur_core::problem::{Kind, Problem, Status};
use zeabur_model::{DiagnosisSeverity, Gap, ListedProblem, Severity};

use crate::doctor::{detail, examine_failure, gap_fix, rule};
use crate::failure::Failure;
use crate::in_process::InProcess;
use crate::output::{self, Format};
use crate::sentences::sentence;

/// Namespaces read at once.
const NAMESPACE_READS: usize = 4;
/// The most findings printed. The most serious come first, so a cut drops advice.
const MAX_FINDINGS: usize = 500;
/// How a finding about no namespace is named.
const CLUSTER: &str = "cluster";
/// The exit code when a part was not read and nothing worse was found.
const NOT_ALL_CHECKED: u8 = 5;

/// Options of `zeaburctl lint`.
#[derive(Debug, clap::Args)]
pub(crate) struct LintArgs {
    /// The namespace to read (default: every namespace you can read, without those of
    /// system components).
    #[arg(short, long)]
    namespace: Option<String>,
    /// The kubeconfig context to use (default: the current one).
    #[arg(long)]
    context: Option<String>,
}

/// How serious a finding is, the most serious first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
enum Level {
    /// A service does not do its job.
    Fail,
    /// Likely to cause an outage or data loss, or a service that fails in part.
    Warning,
    /// Worth doing; nothing breaks without it.
    Advice,
}

/// What was found, as the API gives it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
enum Found {
    /// Something is missing.
    Gap(Gap),
    /// Something fails.
    Problem(ListedProblem),
}

/// One finding.
#[derive(Debug, Clone, PartialEq, Serialize)]
struct Finding {
    level: Level,
    /// Its namespace; absent for the cluster's.
    #[serde(skip_serializing_if = "Option::is_none")]
    namespace: Option<String>,
    /// The service it is about, by id, when it is about exactly one.
    #[serde(skip_serializing_if = "Option::is_none")]
    service: Option<String>,
    #[serde(flatten)]
    found: Found,
}

/// A read that gave nothing, so findings that need it are missing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct Skipped {
    /// The namespace; absent for the cluster's reads.
    #[serde(skip_serializing_if = "Option::is_none")]
    namespace: Option<String>,
    /// What was not read and why.
    reason: String,
    /// The cluster refused it. `false`: the read failed, and trying again may work.
    refused: bool,
}

impl Finding {
    /// Adds the services and domains that the same problem reaches in another project.
    fn reaches(&mut self, same: ListedProblem) {
        let Found::Problem(problem) = &mut self.found else {
            return;
        };
        problem.services.extend(same.services);
        problem.services.sort_by(|a, b| a.id.cmp(&b.id));
        problem.services.dedup_by(|a, b| a.id == b.id);
        problem.domains.extend(same.domains);
        problem.domains.sort();
        problem.domains.dedup();
        self.service = only_service(problem);
    }
}

/// The id of the service that `problem` reaches, when it is one.
fn only_service(problem: &ListedProblem) -> Option<String> {
    match problem.services.as_slice() {
        [one] => Some(one.id.clone()),
        _ => None,
    }
}

/// Every finding of one run.
#[derive(Debug, Default, Clone, PartialEq, Serialize)]
struct Report {
    findings: Vec<Finding>,
    /// Findings left out over the limit.
    omitted: usize,
    skipped: Vec<Skipped>,
}

impl Report {
    fn gaps(&mut self, namespace: Option<&str>, answer: Result<GapList, Box<Problem>>) {
        match answer {
            Ok(list) => {
                self.findings
                    .extend(list.items.into_iter().map(|gap| Finding {
                        level: match gap.severity {
                            Severity::Warning => Level::Warning,
                            Severity::Advice => Level::Advice,
                        },
                        namespace: namespace.map(str::to_owned),
                        service: gap.service.clone(),
                        found: Found::Gap(gap),
                    }));
                self.unread(namespace, &list.errors);
            }
            Err(problem) => self.skip(namespace, &problem),
        }
    }

    /// Adds the problems of `namespace`, or of the cluster and all its projects without one. A
    /// problem of the cluster comes with every project it reaches: it is added once, with what it
    /// reaches in each.
    fn problems(&mut self, namespace: Option<&str>, answer: Result<ProblemList, Box<Problem>>) {
        let list = match answer {
            Ok(list) => list,
            Err(problem) => return self.skip(namespace, &problem),
        };
        for problem in list.items {
            let told = self
                .findings
                .iter_mut()
                .find(|f| matches!(&f.found, Found::Problem(p) if p.id == problem.id));
            if let Some(told) = told {
                told.reaches(problem);
                continue;
            }
            self.findings.push(Finding {
                level: match problem.diagnosis.severity {
                    DiagnosisSeverity::Fail => Level::Fail,
                    DiagnosisSeverity::Warn => Level::Warning,
                },
                namespace: problem.project.clone(),
                service: only_service(&problem),
                found: Found::Problem(problem),
            });
        }
        self.unread(namespace, &list.errors);
        for project in list.unchecked {
            let told = |s: &Skipped| s.namespace.as_deref() == Some(project.as_str());
            if !self.skipped.iter().any(told) {
                self.skipped.push(Skipped {
                    namespace: Some(project),
                    reason: "not every read or domain lookup had an answer".to_owned(),
                    refused: false,
                });
            }
        }
    }

    fn unread(&mut self, namespace: Option<&str>, errors: &[Status]) {
        for status in errors {
            self.push_skipped(Skipped {
                namespace: namespace.map(str::to_owned),
                reason: format!("list {}: {}", status.resource(), status.message),
                refused: status.code == 403,
            });
        }
    }

    fn skip(&mut self, namespace: Option<&str>, problem: &Problem) {
        self.push_skipped(Skipped {
            namespace: namespace.map(str::to_owned),
            reason: problem.denied.as_ref().map_or_else(
                || detail(problem),
                |denied| format!("needs {}", rule(denied)),
            ),
            refused: problem.kind == Kind::Forbidden,
        });
    }

    /// The lists of one run read the same kinds, so a refusal comes more than once.
    fn push_skipped(&mut self, skipped: Skipped) {
        if !self.skipped.iter().any(|s| s.reason == skipped.reason) {
            self.skipped.push(skipped);
        }
    }

    /// The most serious findings first, [`MAX_FINDINGS`] at most.
    fn bound(&mut self) {
        self.findings.sort_by_key(|f| f.level);
        self.omitted += self.findings.len().saturating_sub(MAX_FINDINGS);
        self.findings.truncate(MAX_FINDINGS);
    }

    fn exit_code(&self) -> u8 {
        match self.findings.iter().map(|f| f.level).min() {
            Some(Level::Fail) => 2,
            Some(Level::Warning) => 1,
            Some(Level::Advice) | None if !self.skipped.is_empty() => NOT_ALL_CHECKED,
            Some(Level::Advice) | None => 0,
        }
    }

    /// Two lines for each finding, what and how to fix it, then what was not read.
    fn text(&self) -> String {
        let mut lines: Vec<String> = self.findings.iter().map(Finding::text).collect();
        if self.omitted > 0 {
            lines.push(format!(
                "{} more findings; name a namespace with -n",
                self.omitted
            ));
        }
        lines.extend(self.skipped.iter().map(|skipped| {
            let place = skipped.namespace.as_deref().unwrap_or(CLUSTER);
            format!("skipped  {place}: {}", skipped.reason)
        }));
        if lines.is_empty() {
            lines.push("nothing found".to_owned());
        }
        lines.push(String::new());
        lines.join("\n")
    }
}

impl Finding {
    fn text(&self) -> String {
        let level = match self.level {
            Level::Fail => "fail",
            Level::Warning => "warning",
            Level::Advice => "advice",
        };
        let place = self.namespace.as_deref().unwrap_or(CLUSTER);
        let (what, fix) = match &self.found {
            Found::Gap(gap) => {
                let (kind, name) = (&gap.subject.kind, &gap.subject.name);
                (
                    format!("{kind} {name}: {}", sentence(&gap.message)),
                    gap_fix(gap),
                )
            }
            Found::Problem(problem) => {
                let names: Vec<&str> = problem.services.iter().map(|s| s.name.as_str()).collect();
                let cause = sentence(&problem.diagnosis.cause);
                let what = match names.as_slice() {
                    [] => cause,
                    [one] => format!("{one}: {cause}"),
                    [one, ..] if problem.names_one => {
                        format!("{} services, such as {one}: {cause}", names.len())
                    }
                    _ => format!("{}: {cause}", names.join(", ")),
                };
                (what, sentence(&problem.diagnosis.fix))
            }
        };
        format!("{level:<9}{place}: {what}\n         fix: {fix}")
    }
}

/// Reads the findings and prints them in `format`.
pub(crate) async fn run(args: &LintArgs, format: Format) -> Result<ExitCode, Failure> {
    let api = InProcess::from_kubeconfig(args.context.as_deref(), zeabur_api::Settings::default())
        .await
        .map_err(|message| {
            Failure::cannot_check(format!("cannot use the kubeconfig: {message}"))
        })?;
    let report = lint(&api, args.namespace.as_deref()).await?;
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

async fn lint(api: &InProcess, namespace: Option<&str>) -> Result<Report, Failure> {
    let mut report = Report::default();
    let namespaces = if let Some(name) = namespace {
        if !is_dns_label(name) {
            return Err(Failure::failed(format!(
                "{name:?} is not the name of a namespace."
            )));
        }
        vec![name.to_owned()]
    } else {
        readable(api).await?
    };
    if namespace.is_none() {
        report.problems(None, api.get("/api/v1/cluster/problems").await);
    }
    report.gaps(None, api.get("/api/v1/cluster/gaps").await);
    let mut each = futures_util::stream::iter(namespaces)
        .map(async |name| {
            let (problems, gaps) = (
                format!("/api/v1/projects/{name}/problems"),
                format!("/api/v1/projects/{name}/gaps"),
            );
            let read = tokio::join!(api.get(&problems), api.get(&gaps));
            (name, read)
        })
        .buffered(NAMESPACE_READS);
    while let Some((name, (problems, gaps))) = each.next().await {
        // The person named this one, so there is nothing to report without it.
        if namespace.is_some()
            && let Err(problem) = &gaps
        {
            // The lists of a namespace that does not exist are empty; the gaps read it by name.
            if problem.kind == Kind::NotFound {
                return Err(Failure::failed(format!(
                    "The cluster has no namespace {name}."
                )));
            }
            if problems.is_err() {
                return Err(examine_failure(problem));
            }
        }
        report.problems(Some(&name), problems);
        report.gaps(Some(&name), gaps);
        report.bound();
    }
    Ok(report)
}

/// The namespaces to read when the person names none: the projects, and the others that do not
/// hold the cluster's own components.
async fn readable(api: &InProcess) -> Result<Vec<String>, Failure> {
    let list: ProjectList = api.get("/api/v1/projects").await.map_err(|problem| {
        if problem.kind == Kind::Forbidden {
            Failure::needs_input(
                "You may not list the cluster's namespaces. Name one with --namespace.",
            )
        } else {
            examine_failure(&problem)
        }
    })?;
    Ok(list
        .items
        .into_iter()
        .filter(|item| item.adopted || !item.system)
        .map(|item| item.name)
        .collect())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use serde_json::{Value, from_value, json, to_value};
    use zeabur_api::access::SingleCluster;
    use zeabur_kube::k8s_openapi::jiff::Timestamp;
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{NamespaceObjects, ServedResource};
    use zeabur_test_support::scene::Scene;

    use super::*;
    use crate::failure;

    fn api(cluster: &MemoryCluster) -> InProcess {
        InProcess::new(zeabur_api::router_with(
            Arc::new(SingleCluster(Arc::new(cluster.clone()))),
            zeabur_api::Options {
                catalog: Some(Arc::new(zeabur_api::cluster::catalog::Fixture::default())),
                ..zeabur_api::Options::default()
            },
        ))
    }

    /// The namespace `shop`, which has no Zeabur label, with a PostgreSQL StatefulSet on a volume.
    fn cluster() -> MemoryCluster {
        let db = json!({
            "metadata": {"name": "db", "namespace": "shop", "uid": "1"},
            "spec": {"replicas": 1, "serviceName": "db",
                "selector": {"matchLabels": {"app": "db"}},
                "volumeClaimTemplates": [{"metadata": {"name": "data"}}],
                "template": {"metadata": {"labels": {"app": "db"}},
                    "spec": {"containers": [{"name": "db", "image": "postgres:17",
                        "volumeMounts": [{"name": "data",
                            "mountPath": "/var/lib/postgresql/data"}]}]}}},
            "status": {"replicas": 1, "readyReplicas": 1, "availableReplicas": 1},
        });
        let claim = json!({"metadata": {"name": "data-db-0", "namespace": "shop",
                "annotations": {"k8up.io/backup": "true"}},
            "spec": {"accessModes": ["ReadWriteOnce"]}, "status": {"phase": "Bound"}});
        MemoryCluster::new(State {
            namespaces: ["shop", "kube-system"]
                .map(|name| from_value(json!({"metadata": {"name": name}})).unwrap())
                .into(),
            objects: [(
                "shop".to_owned(),
                NamespaceObjects {
                    namespace: "shop".to_owned(),
                    stateful_sets: vec![from_value(db).unwrap()],
                    persistent_volume_claims: vec![from_value(claim).unwrap()],
                    ..NamespaceObjects::default()
                },
            )]
            .into(),
            version: "v1.36.5".to_owned(),
            ..State::default()
        })
    }

    fn rules(report: &Report) -> Vec<&str> {
        report
            .findings
            .iter()
            .filter_map(|f| match &f.found {
                Found::Gap(gap) => Some(gap.rule.as_str()),
                Found::Problem(_) => None,
            })
            .collect()
    }

    #[tokio::test]
    async fn a_namespace_that_is_no_project_gives_its_gaps() {
        let report = lint(&api(&cluster()), None).await.unwrap();
        assert!(
            rules(&report).contains(&"database-without-operator"),
            "{report:#?}"
        );
        let found = report
            .findings
            .iter()
            .find(|f| matches!(&f.found, Found::Gap(g) if g.rule == "database-without-operator"))
            .unwrap();
        let json = to_value(found).unwrap();
        assert_eq!(json["level"], "advice");
        assert_eq!(json["namespace"], "shop");
        assert_eq!(json["gap"]["subject"]["name"], "db");
        assert_eq!(json["gap"]["fix"]["component"], "cloudnative-pg");
        assert!(
            report
                .text()
                .contains("advice   shop: StatefulSet db: db runs postgres without an operator"),
            "{}",
            report.text()
        );
    }

    #[tokio::test]
    async fn the_namespaces_of_components_are_left_out_unless_one_is_a_project() {
        let cluster = cluster();
        let component = |name: &str, project: bool| {
            let mut labels = json!({"zeabur.com/platform": "true"});
            if project {
                labels["zeabur.com/project"] = json!("true");
            }
            from_value(json!({"metadata": {"name": name, "labels": labels}})).unwrap()
        };
        cluster.update(|s| {
            s.namespaces
                .extend([component("observability", false), component("tools", true)]);
        });
        assert_eq!(readable(&api(&cluster)).await.unwrap(), ["tools", "shop"]);
    }

    #[tokio::test]
    async fn a_k8up_schedule_for_the_volume_ends_the_advice() {
        let cluster = cluster();
        cluster.update(|s| {
            for (resource, kind) in [("schedules", "Schedule"), ("backups", "Backup")] {
                s.served.push(ServedResource::readable(
                    "k8up.io", "v1", resource, kind, true,
                ));
            }
            s.dynamic.push(
                from_value(json!({
                    "apiVersion": "k8up.io/v1", "kind": "Schedule",
                    "metadata": {"name": "nightly", "namespace": "shop"},
                    "spec": {"backup": {"schedule": "0 2 * * *"}},
                }))
                .unwrap(),
            );
        });
        let report = lint(&api(&cluster), Some("shop")).await.unwrap();
        assert!(
            !rules(&report).contains(&"database-without-operator"),
            "{report:#?}"
        );
    }

    #[tokio::test]
    async fn a_failing_service_comes_first_with_its_evidence_and_exits_2() {
        let cluster = cluster();
        cluster.update(|s| {
            let shop = s.objects.get_mut("shop").unwrap();
            shop.pods = vec![
                from_value(json!({
                    "metadata": {"name": "db-0", "namespace": "shop", "labels": {"app": "db"},
                        "ownerReferences": [{"apiVersion": "apps/v1", "kind": "StatefulSet",
                            "name": "db", "uid": "1", "controller": true}]},
                    "spec": {"containers": [{"name": "db", "image": "postgres:17"}]},
                    "status": {"phase": "Pending", "containerStatuses": [{"name": "db",
                        "image": "postgres:17", "imageID": "", "ready": false, "restartCount": 0,
                        "state": {"waiting": {"reason": "ImagePullBackOff",
                            "message": "Back-off pulling image"}}}]},
                }))
                .unwrap(),
            ];
            shop.stateful_sets[0].status = None;
        });
        let report = lint(&api(&cluster), Some("shop")).await.unwrap();
        let json: Value = to_value(&report.findings[0]).unwrap();
        assert_eq!(json["level"], "fail", "{report:#?}");
        assert_eq!(json["problem"]["diagnosis"]["kind"], "imagePull");
        assert_ne!(json["problem"]["diagnosis"]["evidence"], json!([]));
        assert_eq!(report.exit_code(), 2);
    }

    /// The projects of the demo, as `zeabur-api`'s example `demo` serves them.
    fn demo() -> MemoryCluster {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../zeabur-api/examples/demo-data");
        let files: Vec<(String, String)> = std::fs::read_dir(dir)
            .unwrap()
            .map(|file| {
                let path = file.unwrap().path();
                let name = path.file_stem().unwrap().to_str().unwrap();
                let namespace = match name {
                    "cluster" => "",
                    "lab-wrong-port" => "lab",
                    other => other,
                };
                (
                    namespace.to_owned(),
                    std::fs::read_to_string(&path).unwrap(),
                )
            })
            .collect();
        let files: Vec<(&str, &str)> = files.iter().map(|(n, s)| (&**n, &**s)).collect();
        let scene = Scene::parse(&files, Timestamp::now()).unwrap();
        let namespace = |of: &NamespaceObjects| {
            from_value(json!({"metadata": {"name": of.namespace,
                "labels": {"zeabur.com/project": "true"}}}))
            .unwrap()
        };
        MemoryCluster::new(State {
            namespaces: scene.objects.iter().map(namespace).collect(),
            objects: scene
                .objects
                .into_iter()
                .map(|of| (of.namespace.clone(), of))
                .collect(),
            events: scene.events,
            replica_sets: scene.replica_sets,
            nodes: scene.nodes,
            version: "v1.36.5".to_owned(),
            ..State::default()
        })
    }

    fn problems(report: &Report) -> Vec<&ListedProblem> {
        report
            .findings
            .iter()
            .filter_map(|f| match &f.found {
                Found::Problem(problem) => Some(problem),
                Found::Gap(_) => None,
            })
            .collect()
    }

    #[tokio::test]
    async fn the_demo_projects_have_the_problems_the_panel_lists_each_in_a_sentence() {
        let api = api(&demo());
        let panel: ProblemList = api.get("/api/v1/cluster/problems").await.unwrap();
        assert_ne!(panel.items, []);
        let report = lint(&api, None).await.unwrap();
        for problem in &panel.items {
            assert!(problems(&report).contains(&problem), "{problem:#?}");
        }
        let projects: ProjectList = api.get("/api/v1/projects").await.unwrap();
        for project in projects.items.iter().filter(|p| p.adopted) {
            let path = format!("/api/v1/projects/{}/problems", project.name);
            let panel: ProblemList = api.get(&path).await.unwrap();
            let report = lint(&api, Some(&project.name)).await.unwrap();
            let listed: Vec<&ListedProblem> = panel.items.iter().collect();
            assert_eq!(problems(&report), listed, "{}", project.name);
        }
        let text = report.text();
        for key in ["diagnosis.", "gap."] {
            assert!(!text.contains(key), "{text}");
        }
    }

    #[test]
    fn a_problem_of_the_cluster_is_told_once_with_all_that_it_reaches() {
        let list = |project: &str| -> Result<ProblemList, Box<Problem>> {
            Ok(from_value(json!({"errors": [], "items": [{
                "id": "problems/component/traefik",
                "diagnosis": {"kind": "componentDown", "severity": "fail", "pods": [],
                    "cause": {"key": "c"}, "why": {"key": "w"}, "fix": {"key": "f"},
                    "evidence": [], "fault": {"layer": "component", "fixer": "clusterAdmin"}, "remedy": "readEvents"},
                "services": [{"id": format!("projects/{project}/services/Deployment/web"),
                    "project": project, "kind": "Deployment", "name": "web",
                    "health": "ok", "restarts": 0}],
                "domains": [format!("{project}.example.com")],
            }]}))
            .unwrap())
        };
        let mut report = Report::default();
        report.problems(None, list("shop"));
        assert!(report.findings[0].service.is_some());
        report.problems(Some("lab"), list("lab"));
        report.problems(Some("shop"), list("shop"));
        let [problem] = problems(&report)[..] else {
            panic!("{report:#?}");
        };
        let projects: Vec<&str> = problem.services.iter().map(|s| &*s.project).collect();
        assert_eq!(projects, ["lab", "shop"]);
        assert_eq!(problem.domains, ["lab.example.com", "shop.example.com"]);
        assert_eq!(report.findings[0].service, None);
    }

    #[tokio::test]
    async fn a_refused_read_asks_for_a_namespace_or_says_it_cannot_check() {
        let cluster = cluster();
        cluster.update(|s| s.forbid_everything = true);
        let failure = lint(&api(&cluster), None).await.unwrap_err();
        assert_eq!(failure.kind, failure::Kind::NeedsInput, "{failure:?}");
        let failure = lint(&api(&cluster), Some("shop")).await.unwrap_err();
        assert_eq!(failure.kind, failure::Kind::CannotCheck, "{failure:?}");
    }

    #[tokio::test]
    async fn a_refused_list_of_claims_keeps_the_other_findings() {
        let cluster = cluster();
        cluster.update(|s| {
            s.forbidden_in_namespaces
                .insert("persistentvolumeclaims".to_owned());
        });
        let report = lint(&api(&cluster), Some("shop")).await.unwrap();
        assert_ne!(rules(&report), [""; 0], "{report:#?}");
        assert!(
            report
                .skipped
                .iter()
                .any(|s| s.refused && s.reason.contains("persistentvolumeclaims")),
            "{report:#?}"
        );
    }

    #[tokio::test]
    async fn a_name_that_no_namespace_can_have_is_refused_before_a_read() {
        let failure = lint(&api(&cluster()), Some("shop?a=b")).await.unwrap_err();
        assert_eq!(failure.kind, failure::Kind::Failed, "{failure:?}");
    }

    #[tokio::test]
    async fn a_namespace_that_does_not_exist_is_not_all_well() {
        let failure = lint(&api(&cluster()), Some("shpo")).await.unwrap_err();
        assert_eq!(failure.kind, failure::Kind::Failed, "{failure:?}");
        assert_eq!(failure.detail, "The cluster has no namespace shpo.");
    }

    #[test]
    fn a_cut_keeps_the_most_serious_and_a_missing_read_is_not_all_well() {
        let finding = |level| Finding {
            level,
            namespace: None,
            service: None,
            found: Found::Gap(Gap {
                rule: String::new(),
                severity: Severity::Advice,
                subject: zeabur_model::ObjectReference::object("Node", "a"),
                service: None,
                message: zeabur_model::Message::new("gap.x"),
                fix: zeabur_model::Fix::Manual,
                citations: Vec::new(),
            }),
        };
        let mut report = Report {
            findings: vec![finding(Level::Advice); MAX_FINDINGS],
            ..Report::default()
        };
        report.findings.push(finding(Level::Warning));
        report.bound();
        assert_eq!(report.findings[0].level, Level::Warning);
        assert_eq!(report.omitted, 1);
        assert_eq!(report.exit_code(), 1);

        let unread = |refused| Report {
            skipped: vec![Skipped {
                namespace: None,
                reason: String::new(),
                refused,
            }],
            ..Report::default()
        };
        assert_eq!(unread(false).exit_code(), 5);
        assert_eq!(unread(true).exit_code(), 5);
        assert_eq!(Report::default().exit_code(), 0);
    }
}
