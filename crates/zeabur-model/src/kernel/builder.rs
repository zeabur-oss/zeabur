//! The namespace rights of Zeabur Builder.

use k8s_openapi::Resource as _;
use k8s_openapi::api::rbac::v1::{RoleRef, Subject};
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;

/// The grant Zeabur plans in a project.
#[expect(
    clippy::disallowed_types,
    reason = "compare the grant as an object, not the person's rights"
)]
pub type RoleBinding = k8s_openapi::api::rbac::v1::RoleBinding;

/// A grant to Builder across the cluster.
#[expect(
    clippy::disallowed_types,
    reason = "compare the grant as an object, not the person's rights"
)]
pub type ClusterRoleBinding = k8s_openapi::api::rbac::v1::ClusterRoleBinding;

/// The controller namespace on the chart's namespace ClusterRole.
pub const CONTROLLER_NAMESPACE: &str = "builder.zeabur.com/controller-namespace";
/// The controller's ServiceAccount.
pub const ACCOUNT: &str = "zeabur-builder";
/// The RoleBinding Zeabur writes in a project.
pub const BINDING: &str = "zeabur-builder";

/// What the person's read of ClusterRoles established.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BuilderRole {
    /// No labelled role.
    Absent,
    /// One labelled role.
    Known(Controller),
    /// The read failed or the role is ambiguous.
    Unknown,
}

/// The chart's namespace ClusterRole and its controller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Controller {
    /// The ClusterRole name.
    pub role: String,
    /// The namespace of the ServiceAccount.
    pub namespace: String,
}

impl BuilderRole {
    /// Read the role from its label, irrespective of the release name.
    #[must_use]
    pub fn discover<'a>(roles: impl Iterator<Item = &'a ObjectMeta>) -> Self {
        let mut labelled = roles.filter_map(|meta| {
            Some((
                meta.name.as_ref(),
                meta.labels.as_ref()?.get(CONTROLLER_NAMESPACE)?,
            ))
        });
        match (labelled.next(), labelled.next()) {
            (None, _) => Self::Absent,
            (Some((Some(role), namespace)), None) if !namespace.is_empty() && !role.is_empty() => {
                Self::Known(Controller {
                    role: role.clone(),
                    namespace: namespace.clone(),
                })
            }
            _ => Self::Unknown,
        }
    }
}

impl Controller {
    /// The binding for one project.
    #[must_use]
    pub fn binding(&self, project: &str) -> RoleBinding {
        RoleBinding {
            metadata: ObjectMeta {
                name: Some(BINDING.to_owned()),
                namespace: Some(project.to_owned()),
                ..ObjectMeta::default()
            },
            role_ref: RoleRef {
                api_group: RoleBinding::GROUP.to_owned(),
                kind: "ClusterRole".to_owned(),
                name: self.role.clone(),
            },
            subjects: Some(vec![Subject {
                kind: "ServiceAccount".to_owned(),
                name: ACCOUNT.to_owned(),
                namespace: Some(self.namespace.clone()),
                ..Subject::default()
            }]),
        }
    }

    fn grants(
        &self,
        role: &RoleRef,
        subjects: Option<&[Subject]>,
        namespace: Option<&str>,
    ) -> bool {
        role.kind == "ClusterRole"
            && role.name == self.role
            && subjects.into_iter().flatten().any(|s| {
                s.kind == "ServiceAccount"
                    && s.name == ACCOUNT
                    && s.namespace.as_deref().or(namespace) == Some(self.namespace.as_str())
            })
    }

    /// A ServiceAccount without a namespace belongs to the binding's namespace.
    #[must_use]
    pub fn allowed_by(&self, binding: &RoleBinding) -> bool {
        self.grants(
            &binding.role_ref,
            binding.subjects.as_deref(),
            binding.metadata.namespace.as_deref(),
        )
    }

    /// Whether the controller has the role in every namespace.
    #[must_use]
    pub fn allowed_everywhere_by(&self, binding: &ClusterRoleBinding) -> bool {
        self.grants(&binding.role_ref, binding.subjects.as_deref(), None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_subject_defaults_to_the_binding_namespace_only() {
        let controller = Controller {
            role: "custom".into(),
            namespace: "ci".into(),
        };
        let mut binding = controller.binding("shop");
        binding.metadata.name = Some("manual".into());
        assert!(controller.allowed_by(&binding));
        binding.subjects.as_mut().unwrap()[0].namespace = None;
        assert!(!controller.allowed_by(&binding));
        binding.metadata.namespace = Some("ci".into());
        assert!(controller.allowed_by(&binding));
        binding.role_ref.kind = "Role".into();
        assert!(!controller.allowed_by(&binding));
    }
}
