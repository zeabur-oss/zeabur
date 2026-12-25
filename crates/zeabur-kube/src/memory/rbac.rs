//! What RBAC objects allow, for [`super::MemoryCluster`]'s `SubjectAccessReview`.
//!
//! It reads a rule's groups, resources and verbs with `*`, not `resourceNames`: a rule with names
//! allows nothing here. <https://kubernetes.io/docs/reference/access-authn-authz/rbac/>

use k8s_openapi::api::rbac::v1::{
    ClusterRole, ClusterRoleBinding, PolicyRule, Role, RoleBinding, RoleRef, Subject,
};
#[expect(
    clippy::disallowed_types,
    reason = "the memory cluster keeps objects of any kind"
)]
use kube::api::DynamicObject;
use serde::de::DeserializeOwned;
use zeabur_core::problem::Denied;

use crate::port::Identity;

/// Whether a binding among `objects` gives `who` a role that allows `request`.
#[expect(
    clippy::disallowed_types,
    reason = "the memory cluster keeps objects of any kind"
)]
pub(super) fn allows(objects: &[DynamicObject], who: &Identity, request: &Denied) -> bool {
    let cluster_wide = of_kind::<ClusterRoleBinding>(objects, "ClusterRoleBinding")
        .filter(|b| names(b.subjects.as_deref(), None, who))
        .flat_map(|b| rules(objects, &b.role_ref, None));
    let in_namespace = of_kind::<RoleBinding>(objects, "RoleBinding")
        .filter(|b| request.namespace.is_some() && b.metadata.namespace == request.namespace)
        .filter(|b| names(b.subjects.as_deref(), b.metadata.namespace.as_deref(), who))
        .flat_map(|b| rules(objects, &b.role_ref, b.metadata.namespace.as_deref()));
    cluster_wide
        .chain(in_namespace)
        .any(|rule| covers(&rule, request))
}

#[expect(
    clippy::disallowed_types,
    reason = "the memory cluster keeps objects of any kind"
)]
fn of_kind<'a, K>(objects: &'a [DynamicObject], kind: &'static str) -> impl Iterator<Item = K> + 'a
where
    K: kube::Resource + DeserializeOwned + 'a,
{
    objects
        .iter()
        .filter(move |o| o.types.as_ref().is_some_and(|t| t.kind == kind))
        .filter_map(|o| o.clone().try_parse().ok())
}

fn names(subjects: Option<&[Subject]>, namespace: Option<&str>, who: &Identity) -> bool {
    subjects
        .unwrap_or_default()
        .iter()
        .any(|s| match s.kind.as_str() {
            "User" => s.name == who.username,
            "Group" => who.groups.contains(&s.name),
            "ServiceAccount" => {
                let namespace = s.namespace.as_deref().or(namespace).unwrap_or_default();
                who.username == format!("system:serviceaccount:{namespace}:{}", s.name)
            }
            _ => false,
        })
}

#[expect(
    clippy::disallowed_types,
    reason = "the memory cluster keeps objects of any kind"
)]
fn rules(objects: &[DynamicObject], role: &RoleRef, namespace: Option<&str>) -> Vec<PolicyRule> {
    let found = if role.kind == "ClusterRole" {
        of_kind::<ClusterRole>(objects, "ClusterRole")
            .find(|r| r.metadata.name.as_deref() == Some(&role.name))
            .and_then(|r| r.rules)
    } else {
        of_kind::<Role>(objects, "Role")
            .find(|r| {
                r.metadata.name.as_deref() == Some(&role.name)
                    && r.metadata.namespace.as_deref() == namespace
            })
            .and_then(|r| r.rules)
    };
    found.unwrap_or_default()
}

fn covers(rule: &PolicyRule, request: &Denied) -> bool {
    let has = |values: Option<&Vec<String>>, wanted: &str| {
        values.is_some_and(|v| v.iter().any(|v| v == "*" || v == wanted))
    };
    rule.resource_names.is_none()
        && has(Some(&rule.verbs), &request.verb)
        && has(rule.api_groups.as_ref(), &request.group)
        && has(rule.resources.as_ref(), &request.resource)
}
