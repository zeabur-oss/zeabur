//! Refusals from admission, told apart from refusals for missing rights.
//!
//! kube-apiserver answers `403 Forbidden` both when its authorizers refuse a request and when an
//! admission plugin refuses it after they allowed it: a `ResourceQuota` [k8s-quota], a `LimitRange`
//! [k8s-limitrange], Pod Security admission, a webhook. Only the first is about the person's
//! rights. So on a `403` to a write, Zeabur asks one `SelfSubjectAccessReview` for the same
//! request, with the same credential ([`zeabur_kube::Cluster::review_access`]): allowed means
//! admission refused it.
//!
//! - **`quota-exceeded`.** The quota plugin names the quota it applied ("exceeded quota: {name},
//!   requested: …, used: …, limited: …" [k8s-quota-admission]); the numbers in `why` are read from
//!   that quota's `status.hard` and `status.used`, not from the message.
//! - **`policy-denied`.** Any other admission refusal, with the policy's own words in `why`. A
//!   webhook that denies without a status code of `400` or more is answered `400` with "admission
//!   webhook "{name}" denied the request: …" [k8s-webhook-errors]; that is a policy's refusal too,
//!   not a malformed request. A `ValidatingAdmissionPolicy` says "`ValidatingAdmissionPolicy`
//!   '{name}' with binding '{binding}' denied request: …" [k8s-vap-errors], with the status its
//!   validation's `reason` gives (the chart's own gives `Forbidden`; without one it is `422
//!   Invalid`, which is no malformed object either).
//!
//! [k8s-quota]: https://kubernetes.io/docs/concepts/policy/resource-quotas/
//! [k8s-limitrange]: https://kubernetes.io/docs/concepts/policy/limit-range/
//! [k8s-quota-admission]: https://github.com/kubernetes/kubernetes/blob/master/staging/src/k8s.io/apiserver/pkg/admission/plugin/resourcequota/controller.go
//! [k8s-webhook-errors]: https://github.com/kubernetes/kubernetes/blob/master/staging/src/k8s.io/apiserver/pkg/admission/plugin/webhook/errors/statuserror.go
//! [k8s-vap-errors]: https://github.com/kubernetes/kubernetes/blob/master/staging/src/k8s.io/apiserver/pkg/admission/plugin/policy/validating/dispatcher.go

use zeabur_core::message::Message;
use zeabur_core::origin::ObjectReference;
use zeabur_core::problem::{Kind, Problem};
use zeabur_kube::k8s_openapi::api::core::v1::ResourceQuota;
use zeabur_kube::{Cluster, ClusterExt as _};

use crate::redact::SecretValues;

/// What the quota admission plugin writes before the quota's name.
const QUOTA_EXCEEDED: &str = "exceeded quota: ";

/// What a webhook's denial starts with, before the webhook's name.
const WEBHOOK_DENIED: &str = "admission webhook \"";

/// What a `ValidatingAdmissionPolicy`'s denial starts with, before the policy's name.
const POLICY_DENIED: &str = "ValidatingAdmissionPolicy '";

/// Whether `message` is the denial of a webhook or of a `ValidatingAdmissionPolicy`, whatever
/// status it came with. Admission runs once a patch is applied, so its `test` operations held.
#[must_use]
pub fn denies(message: &str) -> bool {
    message.starts_with(WEBHOOK_DENIED) || message.contains(POLICY_DENIED)
}

/// `problem`, a refused write of `what` in `namespace`, as `quota-exceeded` or `policy-denied`
/// when admission refused it; otherwise unchanged.
///
/// `message` is what kube-apiserver answered, with the `values` that are hidden in what the problem
/// quotes of it.
pub async fn refine(
    cluster: &dyn Cluster,
    namespace: &str,
    what: &str,
    problem: Problem,
    message: &str,
    values: &SecretValues,
) -> Problem {
    match problem.kind {
        Kind::BadRequest if message.starts_with(WEBHOOK_DENIED) => {
            policy_denied(problem, what, message, values)
        }
        Kind::Invalid if denies(message) => policy_denied(problem, what, message, values),
        Kind::Forbidden => {
            let Some(denied) = &problem.denied else {
                return problem;
            };
            if !matches!(cluster.review_access(denied).await, Ok(true)) {
                return problem;
            }
            match quota_name(message) {
                Some(quota) => {
                    quota_exceeded(cluster, namespace, what, problem, quota, message, values).await
                }
                None => policy_denied(problem, what, message, values),
            }
        }
        Kind::BadRequest
        | Kind::Unauthenticated
        | Kind::SignedOut
        | Kind::QuotaExceeded
        | Kind::PolicyDenied
        | Kind::NotFound
        | Kind::LogUnavailable
        | Kind::Conflict
        | Kind::AlreadyExists
        | Kind::Expired
        | Kind::Changed
        | Kind::Managed
        | Kind::SystemNamespace
        | Kind::Refused
        | Kind::Invalid
        | Kind::TooManyRequests
        | Kind::Unavailable
        | Kind::Internal
        | Kind::ClusterError
        | Kind::Unknown => problem,
    }
}

/// The quota named in a quota admission refusal.
fn quota_name(message: &str) -> Option<&str> {
    let (_, rest) = message.split_once(QUOTA_EXCEEDED)?;
    let name = rest.split(',').next()?.trim();
    (!name.is_empty()).then_some(name)
}

/// The resources a quota admission refusal says were requested (`requests.cpu`), in order.
fn requested(message: &str) -> Vec<&str> {
    message
        .split_once("requested: ")
        .and_then(|(_, rest)| rest.split(", used:").next())
        .into_iter()
        .flat_map(|list| list.split(','))
        .filter_map(|item| item.split('=').next())
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .collect()
}

/// The resource of `quota` a refusal is about: the first one requested that the quota limits,
/// else the first one it limits that is used up.
fn exceeded<'q>(quota: &'q ResourceQuota, message: &str) -> Option<(&'q str, String, String)> {
    let status = quota.status.as_ref()?;
    let hard = status.hard.as_ref()?;
    let used = status.used.as_ref();
    let used_of = |name: &str| used.and_then(|u| u.get(name)).map(|q| q.0.clone());
    let pick = requested(message)
        .into_iter()
        .find_map(|name| hard.get_key_value(name))
        .or_else(|| {
            hard.iter().find(|(name, limit)| {
                // Millicores read every quantity in the same unit: `4`, `3500m`, `8Gi`.
                let milli = zeabur_core::quantity::millicores;
                used_of(name)
                    .and_then(|used| Some(milli(&used)? >= milli(&limit.0)?))
                    .unwrap_or(false)
            })
        })?;
    let (name, limit) = pick;
    Some((
        name.as_str(),
        limit.0.clone(),
        used_of(name).unwrap_or_default(),
    ))
}

async fn quota_exceeded(
    cluster: &dyn Cluster,
    namespace: &str,
    what: &str,
    problem: Problem,
    quota: &str,
    message: &str,
    values: &SecretValues,
) -> Problem {
    let quotas = cluster.list::<ResourceQuota>(Some(namespace)).await;
    let found = quotas
        .iter()
        .flatten()
        .find(|q| q.metadata.name.as_deref() == Some(quota));
    // A name that no quota has is only text of the message.
    let mut quota = quota.to_owned();
    if found.is_none() {
        values.hide(&mut quota);
    }
    let quota = quota.as_str();
    let mut why = Message::new("problem.why.quota-exceeded").with("quota", quota);
    let mut evidence = Vec::new();
    if let Some((resource, hard, used)) = found.and_then(|found| exceeded(found, message)) {
        let field = |part: &str| {
            ObjectReference::complete("v1", "ResourceQuota", Some(namespace), quota)
                .with_field(format!("status.{part}.{resource}"))
        };
        evidence.push(field("hard").with_value(&hard));
        evidence.push(field("used").with_value(&used));
        why = why
            .with("resource", resource)
            .with("hard", hard)
            .with("used", used);
    }
    if evidence.is_empty() {
        evidence
            .push(ObjectReference::complete("v1", "ResourceQuota", Some(namespace), quota).into());
    }
    let name = problem.summary.params.get("name").cloned();
    let mut refined = problem.refined(Kind::QuotaExceeded);
    refined.detail = format!("The change to {what} would take the project over its limit {quota}.");
    refined.why = Some(why);
    let mut key = Message::new("problem.quotaExceeded.fix.scale").with("quota", quota);
    if let Some(name) = name {
        key = key.with("object", name);
    }
    refined.fix_for_occasion(
        format!(
            "Ask for less, free some of what the project uses, or ask a cluster administrator to \
             raise the limit {quota}."
        ),
        key,
    );
    refined.evidence.extend(evidence);
    refined
}

/// The policy's own words: a webhook's or a `ValidatingAdmissionPolicy`'s reason after its name,
/// else the whole message.
fn policy_words(message: &str) -> &str {
    let after = if message.contains(POLICY_DENIED) {
        "denied request: "
    } else {
        "denied the request: "
    };
    message
        .split_once(after)
        .map_or(message, |(_, words)| words)
        .trim()
}

/// The webhook or `ValidatingAdmissionPolicy` a denial names.
fn webhook(message: &str) -> Option<&str> {
    if let Some((_, rest)) = message.split_once(WEBHOOK_DENIED) {
        return rest.split_once('"').map(|(name, _)| name);
    }
    let (_, rest) = message.split_once(POLICY_DENIED)?;
    rest.split_once('\'').map(|(name, _)| name)
}

fn policy_denied(problem: Problem, what: &str, message: &str, values: &SecretValues) -> Problem {
    let hidden = |text: &str| {
        let mut text = text.to_owned();
        values.hide(&mut text);
        text
    };
    let words = hidden(policy_words(message));
    let mut why = Message::new("problem.why.policy-denied").with("message", &words);
    if let Some(name) = webhook(message) {
        why = why.with("policy", hidden(name));
    }
    let mut refined = problem.refined(Kind::PolicyDenied);
    refined.detail = format!("A policy in the cluster refused the change to {what}: {words}");
    refined.why = Some(why);
    refined.fix_for_occasion(
        "Change what the policy names, or ask whoever runs the policy.",
        Message::new("problem.policyDenied.fix.change"),
    );
    refined
}

#[cfg(test)]
mod tests {
    use super::*;

    const QUOTA: &str = "deployments.apps \"web\" is forbidden: exceeded quota: compute, \
                         requested: requests.cpu=1,requests.memory=1Gi, used: requests.cpu=3500m, \
                         limited: requests.cpu=4";

    #[test]
    fn a_quota_refusal_names_its_quota_and_what_was_requested() {
        assert_eq!(quota_name(QUOTA), Some("compute"));
        assert_eq!(requested(QUOTA), ["requests.cpu", "requests.memory"]);
        assert_eq!(
            quota_name("pods \"web\" is forbidden: User cannot create"),
            None
        );
    }

    #[test]
    fn a_webhooks_denial_is_quoted_in_its_own_words() {
        let message = "admission webhook \"deny.example.com\" denied the request: images must \
                       come from registry.example.com";
        assert_eq!(webhook(message), Some("deny.example.com"));
        assert_eq!(
            policy_words(message),
            "images must come from registry.example.com"
        );
        let limit =
            "pods \"web-1\" is forbidden: maximum cpu usage per Container is 1, but limit is 2";
        assert_eq!(webhook(limit), None);
        assert_eq!(policy_words(limit), limit);
    }

    #[test]
    fn a_validating_admission_policys_denial_is_quoted_in_its_own_words() {
        let message = "namespaces \"shop\" is forbidden: ValidatingAdmissionPolicy \
                       'zeabur-project-namespace' with binding 'zeabur-project-namespace' denied \
                       request: Only an admin can change the namespace's labels.";
        assert_eq!(webhook(message), Some("zeabur-project-namespace"));
        assert_eq!(
            policy_words(message),
            "Only an admin can change the namespace's labels."
        );
    }
}
