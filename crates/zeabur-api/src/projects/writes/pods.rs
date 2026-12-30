//! The pods a plan starts, tried before the plan is sealed.
//!
//! A `ResourceQuota` on `pods`, `requests.cpu` or `requests.memory` applies to Pods, not to the
//! Deployment that makes them [k8s-quota], so the dry runs of a plan's own objects pass a scale
//! past it. For each Deployment or StatefulSet that the plan starts, scales up or gives other
//! requests or limits, one Pod built from its template is sent as a dry run, as the person.
//! kube-apiserver refuses it for a quota, a `LimitRange` maximum or a Pod Security level, and
//! answers it with the `LimitRange`'s default requests and limits filled in [k8s-limitrange]. Such
//! a default can make the Pod invalid: a limit below the request it came without. Defaults come
//! first, then the validation, then the maximums and the quota (`Store.create`, [k8s-store]).
//!
//! The plan as a whole is then held against each quota's `status.hard` and `status.used`: the pods
//! it adds, less the running pods it removes or replaces. A quota refuses a Pod only for a
//! resource the Pod asks for (`CheckRequest`, [k8s-quota-admission]), so the refusal is at a
//! workload that grows, whatever the order of the changes. The dry run of one Pod does not know
//! what the plan removes, so when the plan removes pods, this sum decides in place of its refusal
//! by a quota that the sum covers.
//!
//! That sum needs what the refused Pod takes, with the amounts that its template leaves to the
//! `LimitRange`. They are read from a running pod of the workload; without one, the refusal stands.
//!
//! Not counted: the extra pods of a rolling update, DaemonSets (one pod per node) and quotas
//! with scopes. When the person may not create Pods, or the quotas cannot be read, nothing is
//! known and the plan goes on: the rollout shows the reason after apply.
//!
//! [k8s-pod-defaults]: https://github.com/kubernetes/kubernetes/blob/v1.34.0/pkg/apis/core/v1/defaults.go
//! [k8s-quota]: https://kubernetes.io/docs/concepts/policy/resource-quotas/
//! [k8s-limitrange]: https://kubernetes.io/docs/concepts/policy/limit-range/
//! [k8s-store]: https://github.com/kubernetes/kubernetes/blob/v1.34.0/staging/src/k8s.io/apiserver/pkg/registry/generic/registry/store.go
//! [k8s-quota-admission]: https://github.com/kubernetes/kubernetes/blob/v1.34.0/staging/src/k8s.io/apiserver/pkg/admission/plugin/resourcequota/controller.go

use serde::de::DeserializeOwned;
#[expect(
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
use serde_json::Value;
use zeabur_apply::refusals::refused;
use zeabur_core::message::Message;
use zeabur_core::origin::ObjectReference;
use zeabur_core::problem::{Kind, Problem, ProblemAt};
use zeabur_kube::k8s_openapi::api::apps::v1::{Deployment, StatefulSet};
use zeabur_kube::k8s_openapi::api::core::v1::{
    PersistentVolumeClaim, PersistentVolumeClaimVolumeSource, Pod, PodTemplateSpec, ResourceQuota,
    ResourceRequirements, Volume,
};
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_kube::{Cluster, ClusterExt as _, ClusterPod, ContainerResources, WriteRequest};
use zeabur_plan::{Change, Plan, PlanRequest, PlannedObject, Target, Write};

use super::creations::secret_values;
use crate::cluster::capacity::{Amount, bytes, millicores, pod_amounts};
use crate::error::ApiError;

/// A workload whose pods the plan adds, removes or replaces.
struct Resized<'p> {
    object: &'p PlannedObject,
    /// Its index in the plan.
    index: usize,
    /// The replicas before the plan.
    before: u64,
    /// The replicas after it.
    after: u64,
    /// What starts its new pods; `None` when the plan only removes pods.
    starts: Option<Starts>,
    /// The index of the change that does it, in the request.
    change: Option<usize>,
}

impl Resized<'_> {
    /// Whether pods that run now go.
    fn removes(&self) -> bool {
        self.after < self.before
            || (self.before > 0 && self.starts.as_ref().is_some_and(|s| !s.same_resources))
    }
}

/// What a workload makes its new pods from.
struct Starts {
    template: PodTemplateSpec,
    /// A StatefulSet's `volumeClaimTemplates`.
    claims: Vec<PersistentVolumeClaim>,
    /// Its containers ask for what they asked for before.
    same_resources: bool,
}

/// What pods take of a quota together.
#[derive(Clone, Copy, Default)]
struct Need {
    pods: u64,
    requests: Amount,
    limits: Amount,
}

impl Need {
    fn of(pod: &ClusterPod) -> Self {
        let (requests, limits) = pod_amounts(pod);
        Self {
            pods: 1,
            requests,
            limits,
        }
    }

    const fn times(self, count: u64) -> Self {
        Self {
            pods: self.pods.saturating_mul(count),
            requests: self.requests.times(count),
            limits: self.limits.times(count),
        }
    }

    /// The amount of a quota's `resource`; `None` for one that a plan's pods do not change.
    fn amount(mut self, resource: &str) -> Option<u64> {
        self.amount_mut(resource).copied()
    }

    fn amount_mut(&mut self, resource: &str) -> Option<&mut u64> {
        Some(match resource {
            "pods" | "count/pods" => &mut self.pods,
            "cpu" | "requests.cpu" => &mut self.requests.cpu,
            "memory" | "requests.memory" => &mut self.requests.memory,
            "limits.cpu" => &mut self.limits.cpu,
            "limits.memory" => &mut self.limits.memory,
            _ => return None,
        })
    }
}

/// A quantity of a quota's `resource`, in the unit of [`Need::amount`].
fn quantity(resource: &str, text: &str) -> Option<u64> {
    if resource.ends_with("cpu") {
        millicores(text)
    } else {
        bytes(text)
    }
}

impl std::iter::Sum for Need {
    fn sum<I: Iterator<Item = Self>>(needs: I) -> Self {
        needs.fold(Self::default(), |mut sum, need| {
            sum.pods = sum.pods.saturating_add(need.pods);
            sum.requests.add(need.requests);
            sum.limits.add(need.limits);
            sum
        })
    }
}

/// What a workload's pods take now and after the plan.
struct Step<'r, 'p> {
    workload: &'r Resized<'p>,
    now: Need,
    after: Need,
}

impl Step<'_, '_> {
    /// How much more of `resource` it takes after the plan.
    fn growth(&self, resource: &str) -> u64 {
        less(&self.after, &self.now, resource)
    }

    /// How much of `resource` it gives back.
    fn freed(&self, resource: &str) -> u64 {
        less(&self.now, &self.after, resource)
    }
}

/// The amount of `resource` in `all` without that in `part`.
fn less(all: &Need, part: &Need, resource: &str) -> u64 {
    let of = |need: &Need| need.amount(resource).unwrap_or_default();
    of(all).saturating_sub(of(part))
}

/// A Deployment's or StatefulSet's replicas, pod template and claim templates.
struct Workload {
    replicas: u64,
    template: Option<PodTemplateSpec>,
    claims: Vec<PersistentVolumeClaim>,
}

impl Workload {
    /// `object` read as `kind`; `None` for a kind that starts no pods this way.
    #[expect(
        clippy::disallowed_types,
        reason = "a plan write carries the raw object of any kind"
    )]
    fn read(kind: &str, object: &Value) -> Option<Result<Self, ApiError>> {
        let replicas = |r: Option<i32>| u64::try_from(r.unwrap_or(1)).unwrap_or(0);
        match kind {
            "Deployment" => Some(parse::<Deployment>(kind, object).map(|d| {
                let spec = d.spec.unwrap_or_default();
                Self {
                    replicas: replicas(spec.replicas),
                    template: Some(spec.template),
                    claims: Vec::new(),
                }
            })),
            "StatefulSet" => Some(parse::<StatefulSet>(kind, object).map(|s| {
                let spec = s.spec.unwrap_or_default();
                Self {
                    replicas: replicas(spec.replicas),
                    template: Some(spec.template),
                    claims: spec.volume_claim_templates.unwrap_or_default(),
                }
            })),
            _ => None,
        }
    }
}

/// `object` as a `K`. The plan holds objects of any kind as JSON; one that does not parse as
/// the kind it names is a fault in Zeabur.
#[expect(
    clippy::disallowed_types,
    reason = "a plan write carries the raw object of any kind"
)]
fn parse<K: DeserializeOwned>(kind: &str, object: &Value) -> Result<K, ApiError> {
    serde_json::from_value(object.clone()).map_err(|error| {
        ApiError::from(Problem::new(
            Kind::Internal,
            format!("A planned {kind} is not a {kind}: {error}"),
        ))
    })
}

/// The Deployments and StatefulSets whose pods `plan` adds, removes or replaces with pods of
/// another size.
fn resized<'p>(request: &PlanRequest, plan: &'p Plan) -> Result<Vec<Resized<'p>>, ApiError> {
    let mut resized = Vec::new();
    for (index, object) in plan.objects.iter().enumerate() {
        if object.target.api_version != "apps/v1" {
            continue;
        }
        let read = |value| Workload::read(&object.target.kind, value).transpose();
        let before = object.before.as_ref().map(read).transpose()?.flatten();
        let after = match (&object.write, &object.after) {
            (Write::Delete { .. }, _) | (_, None) => None,
            (_, Some(value)) => read(value)?,
        };
        let had = before.as_ref().map_or(0, |w| w.replicas);
        let has = after.as_ref().map_or(0, |w| w.replicas);
        let same_resources = resources(before.as_ref()) == resources(after.as_ref());
        let starts = after
            .filter(|_| has > had || (has > 0 && !same_resources))
            .and_then(|w| {
                Some(Starts {
                    template: w.template?,
                    claims: w.claims,
                    same_resources,
                })
            });
        if starts.is_some() || has < had {
            resized.push(Resized {
                object,
                index,
                before: had,
                after: has,
                starts,
                change: object.change.or_else(|| resized_by(request, object)),
            });
        }
    }
    Ok(resized)
}

/// What each container of `workload` asks for, and its pods as a whole.
fn resources(workload: Option<&Workload>) -> Vec<Option<&ResourceRequirements>> {
    workload
        .and_then(|w| w.template.as_ref()?.spec.as_ref())
        .into_iter()
        .flat_map(|spec| {
            spec.containers
                .iter()
                .chain(spec.init_containers.iter().flatten())
                .map(|c| c.resources.as_ref())
                .chain([spec.resources.as_ref()])
        })
        .collect()
}

/// The change of `request` that scales `object` or changes its requests or limits.
fn resized_by(request: &PlanRequest, object: &PlannedObject) -> Option<usize> {
    let target = &object.target;
    request.changes.iter().position(|change| {
        matches!(change, Change::Scale { workload, .. } | Change::Resources { workload, .. }
            if workload.kind.as_str() == target.kind && workload.name == target.name)
    })
}

/// Refuses `plan` when a Pod it starts would be refused, or when it would go over a quota as a
/// whole, at the change of the workload that crosses it. Returns what kube-apiserver warned about
/// each workload's Pod, by the workload's index in `plan`.
pub(super) async fn dry_run(
    cluster: &dyn Cluster,
    project: &str,
    request: &PlanRequest,
    plan: &Plan,
) -> Result<Vec<(usize, Vec<String>)>, ApiError> {
    let resized = resized(request, plan)?;
    let mut warned = Vec::new();
    if resized.iter().all(|w| w.starts.is_none()) {
        return Ok(warned);
    }
    let quotas = cluster
        .list::<ResourceQuota>(Some(project))
        .await
        .unwrap_or_default();
    let running = if quotas.is_empty() {
        None
    } else {
        running(cluster, project).await
    };
    let removes = resized.iter().any(Resized::removes);
    let mut steps = Vec::new();
    for workload in &resized {
        let pods: Option<Vec<Need>> = running.as_ref().map(|pods| {
            let own = pods.iter().filter(|pod| runs_for(pod, workload.object));
            own.map(Need::of).collect()
        });
        let Some(starts) = &workload.starts else {
            let pods = pods.unwrap_or_default();
            let stay = usize::try_from(workload.after).unwrap_or(usize::MAX);
            steps.push(Step {
                workload,
                now: pods.iter().copied().sum(),
                after: pods.iter().copied().take(stay).sum(),
            });
            continue;
        };
        let one = match admitted(cluster, project, plan, workload, starts).await? {
            Tried::Unknown => continue,
            Tried::Admitted { need, warnings } => {
                if !warnings.is_empty() {
                    warned.push((workload.index, warnings));
                }
                need
            }
            Tried::NoRoom { problem, sent } => {
                let running = pods.iter().flatten().next();
                match effective(&sent, running, &quotas) {
                    Some(need) if removes && judged(&problem, &quotas) => need,
                    _ => return Err(ApiError::from(*problem)),
                }
            }
        };
        steps.push(Step {
            workload,
            now: pods.map_or_else(|| one.times(workload.before), |pods| pods.into_iter().sum()),
            after: one.times(workload.after),
        });
    }
    (0..steps.len())
        .find_map(|at| {
            quotas
                .iter()
                .find_map(|quota| over(project, quota, &steps, at))
        })
        .map_or(Ok(warned), |problem| Err(ApiError::from(problem)))
}

/// The pods of `project` that count toward a quota: one that ended does not (`QuotaV1Pod`,
/// [k8s-quota-pods]). `None` when they cannot be read.
///
/// [k8s-quota-pods]: https://github.com/kubernetes/kubernetes/blob/v1.34.0/pkg/quota/v1/evaluator/core/pods.go
async fn running(cluster: &dyn Cluster, project: &str) -> Option<Vec<ClusterPod>> {
    let pods = cluster.list::<Pod>(Some(project)).await.ok()?;
    let mut pods: Vec<ClusterPod> = pods
        .iter()
        .map(ClusterPod::of)
        .collect::<Result<_, _>>()
        .ok()?;
    pods.retain(|pod| !matches!(pod.phase.as_deref(), Some("Succeeded" | "Failed")));
    Some(pods)
}

fn runs_for(pod: &ClusterPod, object: &PlannedObject) -> bool {
    pod.workload
        .as_ref()
        .is_some_and(|w| w.kind == object.target.kind && w.name == object.target.name)
}

/// What kube-apiserver answered to one Pod of a workload.
enum Tried {
    /// It admits the Pod.
    Admitted {
        /// What the Pod takes, with the defaults filled in.
        need: Need,
        /// What kube-apiserver warned about.
        warnings: Vec<String>,
    },
    /// A quota has no room for the Pod now.
    NoRoom {
        /// The refusal.
        problem: Box<Problem>,
        /// The Pod as it was sent, without a `LimitRange`'s defaults.
        sent: Box<ClusterPod>,
    },
    /// It did not say, as when the person may not create Pods.
    Unknown,
}

/// Sends one Pod of `workload` as a dry run.
///
/// # Errors
///
/// Admission refuses it for another reason than a quota, or it is invalid once the `LimitRange`'s
/// defaults are filled in.
async fn admitted(
    cluster: &dyn Cluster,
    project: &str,
    plan: &Plan,
    workload: &Resized<'_>,
    starts: &Starts,
) -> Result<Tried, ApiError> {
    // Generated, so a Pod already named like it can't answer 409 in place of admission.
    let name = format!("{}-dry-run-", workload.object.target.name);
    let target = Target::of::<Pod>(&name);
    let unreadable = |error: serde_json::Error| {
        ApiError::from(Problem::new(
            Kind::Internal,
            format!("The dry-run Pod does not read: {error}"),
        ))
    };
    let body = serde_json::to_value(pod(&workload.object.target.name, starts, &name, plan))
        .map_err(unreadable)?;
    let write = WriteRequest {
        dry_run: true,
        ..super::write_request(project, &target, &Write::Create { body: body.clone() })
    };
    let error = match cluster.write(&write).await {
        Ok(written) => {
            let Some(object) = written.object else {
                return Ok(Tried::Unknown);
            };
            let pod = ClusterPod::from_object(object).map_err(unreadable)?;
            return Ok(Tried::Admitted {
                need: Need::of(&pod),
                warnings: written.warnings,
            });
        }
        Err(error) => error,
    };
    let what = super::shown(&target);
    let mut problem = refused(cluster, &what, &write, error, &secret_values(plan)).await;
    problem.at = at(workload);
    if problem.kind == Kind::QuotaExceeded {
        let sent = ClusterPod::from_object(body).map_err(unreadable)?;
        return Ok(Tried::NoRoom {
            problem: Box::new(problem),
            sent: Box::new(sent),
        });
    }
    if matches!(problem.kind, Kind::PolicyDenied | Kind::Invalid) {
        return Err(ApiError::from(problem));
    }
    Ok(Tried::Unknown)
}

/// A Pod of the template of the workload `owner`, whose name kube-apiserver generates from `name`.
/// A StatefulSet's claim templates become the claims of its first replica, so both `volumeMounts`
/// and `volumeDevices` resolve (a block device takes only a claim); each replaces a template
/// volume of its name, as the controller's `updateStorage` does. A dry run doesn't read the claim.
/// A ServiceAccount that `plan` creates does not exist yet, and the ServiceAccount admission plugin
/// refuses a Pod that names a missing one, so the Pod runs as `default` instead: quotas, limit
/// ranges and Pod Security do not read it.
fn pod(owner: &str, starts: &Starts, name: &str, plan: &Plan) -> Pod {
    let mut spec = starts.template.spec.clone().unwrap_or_default();
    let account = spec
        .service_account_name
        .as_deref()
        .or(spec.service_account.as_deref());
    if account.is_some_and(|account| creates_account(plan, account)) {
        spec.service_account_name = None;
        spec.service_account = None;
    }
    let claims: Vec<Volume> = starts
        .claims
        .iter()
        .filter_map(|claim| claim.metadata.name.as_deref())
        .map(|claim| Volume {
            name: claim.to_owned(),
            persistent_volume_claim: Some(PersistentVolumeClaimVolumeSource {
                claim_name: format!("{claim}-{owner}-0"),
                read_only: None,
            }),
            ..Volume::default()
        })
        .collect();
    if !claims.is_empty() {
        let volumes = spec.volumes.get_or_insert_default();
        volumes.retain(|v| !claims.iter().any(|c| c.name == v.name));
        volumes.extend(claims);
    }
    Pod {
        metadata: ObjectMeta {
            name: None,
            generate_name: Some(name.to_owned()),
            ..starts.template.metadata.clone().unwrap_or_default()
        },
        spec: Some(spec),
        status: None,
    }
}

fn creates_account(plan: &Plan, account: &str) -> bool {
    plan.objects.iter().any(|o| {
        o.target.api_version == "v1"
            && o.target.kind == "ServiceAccount"
            && o.target.name == account
            && matches!(o.write, Write::Create { .. })
    })
}

fn at(workload: &Resized<'_>) -> Option<ProblemAt> {
    workload.change.map(|change| ProblemAt {
        change,
        line: None,
        field: None,
    })
}

/// The problem when the workload of the step `at` takes the plan over `quota`: what all steps give
/// back does not make room for what the steps up to it add.
fn over(
    project: &str,
    quota: &ResourceQuota,
    steps: &[Step<'_, '_>],
    at: usize,
) -> Option<Problem> {
    let (resource, hard, used) = exceeded(quota, steps, at)?;
    let quota = quota.metadata.name.as_deref()?;
    let workload = steps.get(at)?.workload;
    let name = workload.object.target.name.as_str();
    let field = |part: &str| {
        ObjectReference::complete("v1", "ResourceQuota", Some(project), quota)
            .with_field(format!("status.{part}.{resource}"))
    };
    let mut problem = Problem::new(
        Kind::QuotaExceeded,
        format!("The change to {name} would take the project over its limit {quota}."),
    );
    problem.summary = problem.summary.with("name", name);
    problem.why = Some(
        Message::new("problem.why.quota-exceeded")
            .with("quota", quota)
            .with("resource", resource)
            .with("hard", hard.as_str())
            .with("used", used.as_str()),
    );
    problem.evidence = vec![
        field("hard").with_value(&hard),
        field("used").with_value(&used),
    ];
    problem.fix_for_occasion(
        format!(
            "Run fewer replicas of {name}, reserve less for each, or ask a cluster administrator \
             to raise the limit {quota}."
        ),
        Message::new("problem.quotaExceeded.fix.scale")
            .with("quota", quota)
            .with("object", name),
    );
    problem.at = self::at(workload);
    Some(problem)
}

/// What a Pod that a quota refused takes once it is admitted. An amount that `sent` leaves out
/// comes from the `LimitRange`, so it is what the `running` pod of the workload has. `None` when a
/// quota limits an amount that neither states.
fn effective(sent: &ClusterPod, running: Option<&Need>, quotas: &[ResourceQuota]) -> Option<Need> {
    let mut sent = sent.clone();
    // As `SetDefaults_Pod` does [k8s-pod-defaults].
    for container in sent.containers.iter_mut().chain(&mut sent.init_containers) {
        for (resource, limit) in &container.limits {
            let request = container.requests.entry(resource.clone());
            request.or_insert_with(|| limit.clone());
        }
    }
    let mut need = Need::of(&sent);
    let limited = quotas
        .iter()
        .filter_map(|quota| quota.status.as_ref()?.hard.as_ref())
        .flat_map(|hard| hard.keys());
    for resource in limited.filter(|resource| leaves_out(&sent, resource)) {
        let known = running.and_then(|running| running.amount(resource));
        let known = known.filter(|amount| *amount > 0)?;
        if let Some(amount) = need.amount_mut(resource) {
            *amount = known.max(*amount);
        }
    }
    Some(need)
}

/// Whether a container of `pod` does not state its part of a quota's `resource`.
fn leaves_out(pod: &ClusterPod, resource: &str) -> bool {
    let (list, name) = resource.split_once('.').unwrap_or(("requests", resource));
    if !matches!(name, "cpu" | "memory") {
        return false;
    }
    let states = |of: &ContainerResources| {
        let amounts = if list == "limits" {
            &of.limits
        } else {
            &of.requests
        };
        amounts.contains_key(name)
    };
    !pod.pod_resources.as_ref().is_some_and(states)
        && pod
            .containers
            .iter()
            .chain(&pod.init_containers)
            .any(|container| !states(container))
}

/// Whether [`over`] can decide about the quota and the resource that `refusal` names.
fn judged(refusal: &Problem, quotas: &[ResourceQuota]) -> bool {
    let named = |name: &str| refusal.why.as_ref()?.params.get(name);
    let known = named("resource").is_some_and(|r| Need::default().amount(r).is_some());
    known
        && quotas
            .iter()
            .any(|quota| quota.metadata.name.as_ref() == named("quota") && !is_scoped(quota))
}

/// Whether `quota` counts only some of the project's pods.
fn is_scoped(quota: &ResourceQuota) -> bool {
    quota.spec.as_ref().is_some_and(|s| {
        s.scopes.as_ref().is_some_and(|v| !v.is_empty()) || s.scope_selector.is_some()
    })
}

/// The first resource of an unscoped `quota` that the step `at` takes past `status.hard`, with the
/// quota's hard and used amounts.
fn exceeded<'q>(
    quota: &'q ResourceQuota,
    steps: &[Step<'_, '_>],
    at: usize,
) -> Option<(&'q str, String, String)> {
    if is_scoped(quota) {
        return None;
    }
    let step = steps.get(at)?;
    let status = quota.status.as_ref()?;
    let used = status.used.as_ref();
    status.hard.as_ref()?.iter().find_map(|(resource, hard)| {
        if step.growth(resource) == 0 {
            return None;
        }
        let used = used
            .and_then(|u| u.get(resource))
            .map_or_else(|| "0".to_owned(), |q| q.0.clone());
        let grown = steps.iter().take(at.saturating_add(1));
        let needs = grown
            .map(|s| s.growth(resource))
            .fold(quantity(resource, &used)?, u64::saturating_add);
        let room = steps
            .iter()
            .map(|s| s.freed(resource))
            .fold(quantity(resource, &hard.0)?, u64::saturating_add);
        (needs > room).then(|| (resource.as_str(), hard.0.clone(), used))
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use zeabur_kube::k8s_openapi::api::core::v1::{
        ConfigMapVolumeSource, EmptyDirVolumeSource, PodSpec,
    };

    use super::*;

    fn planned(kind: &str, name: &str) -> Value {
        json!({
            "target": {"apiVersion": if kind == "ServiceAccount" { "v1" } else { "apps/v1" },
                       "kind": kind, "plural": format!("{}s", kind.to_lowercase()), "name": name},
            "changes": [], "owners": [], "write": {"type": "create", "body": {}}
        })
    }

    fn plan(objects: &[Value]) -> Plan {
        serde_json::from_value(json!({"objects": objects, "impact": [], "warnings": []})).unwrap()
    }

    fn account_of(plan: &Plan) -> Option<String> {
        let starts = Starts {
            template: PodTemplateSpec {
                metadata: None,
                spec: Some(PodSpec {
                    service_account_name: Some("worker".to_owned()),
                    ..PodSpec::default()
                }),
            },
            claims: Vec::new(),
            same_resources: true,
        };
        pod("web", &starts, "web-dry-run-", plan)
            .spec?
            .service_account_name
    }

    #[test]
    fn a_service_account_the_plan_creates_is_left_out_of_the_dry_run() {
        let with = plan(&[
            planned("Deployment", "web"),
            planned("ServiceAccount", "worker"),
        ]);
        assert_eq!(account_of(&with), None);
        let without = plan(&[planned("Deployment", "web")]);
        assert_eq!(account_of(&without).as_deref(), Some("worker"));
    }

    #[test]
    fn a_claim_template_becomes_a_claim_volume_in_place_of_the_template_volume_of_its_name() {
        let plan = plan(&[planned("StatefulSet", "db")]);
        let volume = |name: &str| Volume {
            name: name.to_owned(),
            ..Volume::default()
        };
        let starts = Starts {
            template: PodTemplateSpec {
                metadata: None,
                spec: Some(PodSpec {
                    volumes: Some(vec![
                        Volume {
                            config_map: Some(ConfigMapVolumeSource {
                                name: "seed".to_owned(),
                                ..ConfigMapVolumeSource::default()
                            }),
                            ..volume("data")
                        },
                        Volume {
                            empty_dir: Some(EmptyDirVolumeSource::default()),
                            ..volume("tmp")
                        },
                    ]),
                    ..PodSpec::default()
                }),
            },
            claims: vec![PersistentVolumeClaim {
                metadata: ObjectMeta {
                    name: Some("data".to_owned()),
                    ..ObjectMeta::default()
                },
                ..PersistentVolumeClaim::default()
            }],
            same_resources: true,
        };
        let pod = pod("db", &starts, "db-dry-run-", &plan);
        assert_eq!(pod.metadata.generate_name.as_deref(), Some("db-dry-run-"));
        assert_eq!(
            pod.spec.and_then(|s| s.volumes),
            Some(vec![
                Volume {
                    empty_dir: Some(EmptyDirVolumeSource::default()),
                    ..volume("tmp")
                },
                Volume {
                    persistent_volume_claim: Some(PersistentVolumeClaimVolumeSource {
                        claim_name: "data-db-0".to_owned(),
                        read_only: None,
                    }),
                    ..volume("data")
                },
            ])
        );
    }

    #[test]
    fn a_planned_workload_that_is_not_its_kind_is_a_fault() {
        let mut plan = plan(&[planned("Deployment", "web")]);
        plan.objects[0].after = Some(json!({"spec": {"replicas": "three"}}));
        let request: PlanRequest = serde_json::from_value(json!({"changes": []})).unwrap();
        let Err(ApiError(problem)) = resized(&request, &plan) else {
            panic!("a Deployment with text replicas parsed");
        };
        assert_eq!(problem.kind, Kind::Internal);
    }
}
