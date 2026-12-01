//! What a person asks an administrator for when kube-apiserver refuses to patch a project's
//! namespace: `GET /projects/{p}/namespace-access?manage=`.
//!
//! The answer holds a `ClusterRole` limited to the namespace by `resourceNames`, with its binding
//! to the person, and the `kubectl label` command that does the change. RBAC cannot narrow a
//! patch to some labels [k8s-rbac-names], so the role also covers the namespace's other labels,
//! unless the chart's admission policy guards them; with `manage`, the role also holds
//! [`MANAGE_VERB`], which lets the person past the policy.
//!
//! [k8s-rbac-names]: https://kubernetes.io/docs/reference/access-authn-authz/rbac/#referring-to-resources

use axum::extract::RawQuery;
use serde::Serialize;
use utoipa::ToSchema;
use zeabur_core::names::{LABEL_PROJECT, MANAGE_VERB};

use crate::error::ApiError;
use crate::extract::{Json, Path};
use crate::handlers::Person;
use crate::role_yaml::{Role, Rule, role_yaml};

/// The role and the commands to ask for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NamespaceAccessRequest {
    /// A `ClusterRole` and its `ClusterRoleBinding` (or `ClusterRoleBinding` to a service account
    /// when you are one), as YAML ready to apply.
    pub role: String,
    /// The command that makes the namespace a project.
    pub adopt: String,
    /// The command that stops showing the namespace as a project.
    pub unadopt: String,
}

/// The query of [`get`] (for the description; parsed by hand like the other queries).
#[expect(
    dead_code,
    reason = "describes the parameter in the OpenAPI document; parsed by hand"
)]
#[derive(Debug, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub(crate) struct AccessQuery {
    /// The change is a label change that the admission policy guards, so the role also holds
    /// `zeabur-manage`.
    manage: Option<bool>,
}

/// The role that patches `namespace` only, bound to `username`.
pub(crate) fn patch_role(namespace: &str, username: &str, manage: bool) -> String {
    let verbs: &[&str] = if manage {
        &["get", "patch", MANAGE_VERB]
    } else {
        &["get", "patch"]
    };
    role_yaml(&Role {
        name: &format!("zeabur-project-{namespace}"),
        namespace: None,
        rules: &[Rule {
            group: "",
            resources: &["namespaces"],
            resource_names: &[namespace],
            verbs,
        }],
        username,
        warning: None,
    })
}

/// The `kubectl label` commands that adopt a namespace and release it.
fn commands(namespace: &str) -> (String, String) {
    (
        format!("kubectl label namespace {namespace} {LABEL_PROJECT}=true"),
        format!("kubectl label namespace {namespace} {LABEL_PROJECT}-"),
    )
}

/// The role to ask an administrator for, so you may adopt or release the namespace and change its
/// details, and the `kubectl` commands that do the same. Nothing is written.
#[utoipa::path(get, path = "/api/v1/projects/{project}/namespace-access", tag = "projects",
    operation_id = "getNamespaceAccessRequest",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace"),
           AccessQuery),
    responses((status = 200, body = NamespaceAccessRequest)))]
pub(crate) async fn get(
    Person(cluster): Person,
    Path(project): Path<String>,
    RawQuery(query): RawQuery,
) -> Result<Json<NamespaceAccessRequest>, ApiError> {
    let manage = form_urlencoded::parse(query.unwrap_or_default().as_bytes())
        .any(|(name, value)| name == "manage" && value == "true");
    let identity = cluster
        .whoami()
        .await
        .map_err(|e| ApiError::from(e.into_problem("your identity")))?;
    let (adopt, unadopt) = commands(&project);
    Ok(Json(NamespaceAccessRequest {
        role: patch_role(&project, &identity.username, manage),
        adopt,
        unadopt,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_commands_add_and_remove_the_one_label() {
        assert_eq!(
            commands("shop"),
            (
                "kubectl label namespace shop zeabur.com/project=true".to_owned(),
                "kubectl label namespace shop zeabur.com/project-".to_owned()
            )
        );
    }

    #[test]
    fn the_role_patches_this_namespace_only_and_manage_adds_its_verb() {
        assert!(
            patch_role("shop", "alice", true)
                .contains(r#"verbs: ["get", "patch", "zeabur-manage"]"#)
        );
        let yaml = patch_role("shop", "system:serviceaccount:shop:alice", false);
        assert!(yaml.contains("kind: ClusterRole\n"));
        assert!(yaml.contains("resourceNames: [\"shop\"]\n    verbs: [\"get\", \"patch\"]"));
        assert!(yaml.contains("kind: ClusterRoleBinding"));
        assert!(
            yaml.contains("kind: ServiceAccount\n    name: \"alice\"\n    namespace: \"shop\"")
        );
        assert!(yaml.contains("name: zeabur-project-shop-system-serviceaccount-shop-alice\n"));
    }

    #[test]
    fn a_user_is_bound_by_name() {
        let yaml = patch_role("shop", "zeabur:ada", false);
        assert!(yaml.contains(
            "kind: User\n    apiGroup: rbac.authorization.k8s.io\n    name: \"zeabur:ada\""
        ));
    }
}
