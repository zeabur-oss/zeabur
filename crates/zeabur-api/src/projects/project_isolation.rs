//! The changes that isolate a project and let other projects in.
//!
//! The network settings ask for them as `isolateProject`, `allowNamespace` and
//! `disallowNamespace`; the plan opens each into these changes and checks the rights.

use std::collections::BTreeMap;

use zeabur_core::problem::{Kind, Problem};
use zeabur_model::kernel::dns::{is_dns_label, is_dns_subdomain};
use zeabur_model::kernel::isolation::{allow_from, project_policy};
use zeabur_plan::{Change, ResourceRef};

use crate::error::ApiError;

fn refused(detail: String) -> ApiError {
    ApiError::from(Problem::new(Kind::Invalid, detail))
}

fn policies() -> ResourceRef {
    ResourceRef {
        group: "networking.k8s.io".to_owned(),
        version: "v1".to_owned(),
        resource: "networkpolicies".to_owned(),
    }
}

/// The `create` of the policy that stops other projects from reaching the project's pods.
pub(crate) fn isolate(project: &str) -> Change {
    Change::Create {
        object: serde_json::to_value(project_policy(project)).unwrap_or_default(),
        yaml: None,
        generate: BTreeMap::new(),
    }
}

/// The `create` of the policy that lets every pod of the namespace `from` reach every pod of the
/// project.
pub(crate) fn allow(project: &str, from: &str) -> Result<Change, ApiError> {
    if !is_dns_label(from) || from == project {
        return Err(refused(format!(
            "{from:?} is not the name of another namespace."
        )));
    }
    Ok(Change::Create {
        object: serde_json::to_value(allow_from(project, from)).unwrap_or_default(),
        yaml: None,
        generate: BTreeMap::new(),
    })
}

/// The `delete` of the policy that lets a namespace in.
pub(crate) fn disallow(policy: &str) -> Result<Change, ApiError> {
    if !is_dns_subdomain(policy) {
        return Err(refused(format!("{policy:?} is not the name of a policy.")));
    }
    Ok(Change::Delete {
        resource: policies(),
        name: policy.to_owned(),
        resource_version: None,
        owned: false,
        with: None,
    })
}
