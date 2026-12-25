//! `zeaburctl lint`: what a namespace and the cluster are missing, and why services fail, as the
//! person whose kubeconfig this is may see them.
//!
//! The findings are the API's, read in this process ([`InProcess`]): gaps from
//! `GET /projects/{project}/gaps` and `GET /cluster/gaps`, diagnoses from the services of
//! `GET /projects/{project}`. The API reads any namespace, whether or not it is a project. A read
//! the cluster refuses is listed in `skipped`; it is not a finding.
//!
//! # Exit codes
//!
//! As `zeaburctl doctor`: 0 for advice at most, 1 for a warning, 2 when a service fails, 3 when a
//! read failed. The most serious one wins, in the order 2, 1, 3. A refused read does not count.

use std::process::ExitCode;

use futures_util::StreamExt as _;
use serde::Serialize;
use zeabur_api::gaps::{GapList, ListedGap};
use zeabur_api::views::{ProjectDocument, ProjectList};
use zeabur_core::dns::is_dns_label;
use zeabur_core::problem::{Kind, Problem, Status};
use zeabur_model::{Diagnosis, DiagnosisSeverity, Gap, Severity};

use crate::doctor::{detail, examine_failure, gap_finding, gap_fix, rule, with_params};
use crate::failure::Failure;
use crate::in_process::InProcess;
use crate::output::{self, Format};

/// Namespaces read at once.
const NAMESPACE_READS: usize = 4;
/// The most findings printed. The most serious come first, so a cut drops advice.
const MAX_FINDINGS: usize = 500;
/// How a finding about no namespace is named.
const CLUSTER: &str = "cluster";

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
    Diagnosis(Diagnosis),
}

/// One finding.
#[derive(Debug, Clone, PartialEq, Serialize)]
struct Finding {
    level: Level,
    /// Its namespace; absent for the cluster's.
    #[serde(skip_serializing_if = "Option::is_none")]
    namespace: Option<String>,
    /// The service it is about, by id, when it is about one.
    #[serde(skip_serializing_if = "Option::is_none")]
    service: Option<String>,
    #[serde(flatten)]
    found: Found,
}

/// A read that gave nothing, so findings that need it are missing.
#[derive(Debug, Clone, PartialEq, Serialize)]
struct Skipped {
    /// The namespace; absent for the cluster's reads.
    #[serde(skip_serializing_if = "Option::is_none")]
    namespace: Option<String>,
    /// What was not read and why.
    reason: String,
    /// The cluster refused it. `false`: the read failed, and trying again may work.
    refused: bool,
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
                    .extend(list.items.into_iter().filter(|listed| !listed.skipped).map(
                        |ListedGap { gap, .. }| Finding {
                            level: match gap.severity {
                                Severity::Warning => Level::Warning,
                                Severity::Advice => Level::Advice,
                            },
                            namespace: namespace.map(str::to_owned),
                            service: gap.service.clone(),
                            found: Found::Gap(gap),
                        },
                    ));
                self.unread(namespace, &list.errors);
            }
            Err(problem) => self.skip(namespace, &problem),
        }
    }

    fn diagnoses(&mut self, namespace: &str, answer: Result<ProjectDocument, Box<Problem>>) {
        match answer {
            Ok(document) => {
                for service in document.project.services {
                    let id = service.id;
                    self.findings
                        .extend(service.diagnoses.into_iter().map(|diagnosis| Finding {
                            level: match diagnosis.severity {
                                DiagnosisSeverity::Fail => Level::Fail,
                                DiagnosisSeverity::Warn => Level::Warning,
                            },
                            namespace: Some(namespace.to_owned()),
                            service: Some(id.clone()),
                            found: Found::Diagnosis(diagnosis),
                        }));
                }
                self.unread(Some(namespace), &document.errors);
            }
            Err(problem) => self.skip(Some(namespace), &problem),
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

    /// The gaps and the document of a namespace read the same kinds, so a refusal comes twice.
    fn push_skipped(&mut self, skipped: Skipped) {
        if !self.skipped.contains(&skipped) {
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
            Some(Level::Advice) | None => {
                if self.skipped.iter().any(|s| !s.refused) {
                    3
                } else {
                    0
                }
            }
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
            Found::Gap(gap) => (gap_finding(gap), gap_fix(gap)),
            Found::Diagnosis(diagnosis) => {
                let service = self
                    .service
                    .as_deref()
                    .and_then(|id| id.rsplit('/').next())
                    .unwrap_or_default();
                let cause = with_params(diagnosis.cause.key.clone(), &diagnosis.cause.params);
                (
                    format!("{service}: {cause}"),
                    with_params(diagnosis.fix.key.clone(), &diagnosis.fix.params),
                )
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
    report.gaps(None, api.get("/api/v1/cluster/gaps").await);
    let mut each = futures_util::stream::iter(namespaces)
        .map(async |name| {
            let (document, gaps) = (
                format!("/api/v1/projects/{name}"),
                format!("/api/v1/projects/{name}/gaps"),
            );
            let read = tokio::join!(api.get(&document), api.get(&gaps));
            (name, read)
        })
        .buffered(NAMESPACE_READS);
    // Each document is dropped before the next ones are read: a cluster can have many large ones.
    while let Some((name, (document, gaps))) = each.next().await {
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
            if document.is_err() {
                return Err(examine_failure(problem));
            }
        }
        report.diagnoses(&name, document);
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
    use zeabur_kube::memory::{MemoryCluster, State};
    use zeabur_kube::{NamespaceObjects, ServedResource};
    use zeabur_model::GapRule;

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
                Found::Diagnosis(_) => None,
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
            .find(
                |f| matches!(&f.found, Found::Gap(g) if g.rule == GapRule::DatabaseWithoutOperator),
            )
            .unwrap();
        let json = to_value(found).unwrap();
        assert_eq!(json["level"], "advice");
        assert_eq!(json["namespace"], "shop");
        assert_eq!(json["gap"]["subject"]["name"], "db");
        assert_eq!(json["gap"]["fix"]["component"], "cloudnative-pg");
        assert!(
            report
                .text()
                .contains("advice   shop: database-without-operator: StatefulSet db"),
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
        assert_eq!(json["diagnosis"]["kind"], "imagePull");
        assert_ne!(json["diagnosis"]["evidence"], json!([]));
        assert_eq!(report.exit_code(), 2);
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
    fn a_cut_keeps_the_most_serious_and_a_failed_read_is_not_all_well() {
        let finding = |level| Finding {
            level,
            namespace: None,
            service: None,
            found: Found::Gap(Gap {
                rule: GapRule::ResourceLimits,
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
        assert_eq!(unread(false).exit_code(), 3);
        assert_eq!(unread(true).exit_code(), 0);
    }
}
