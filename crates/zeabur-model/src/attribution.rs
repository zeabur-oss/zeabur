//! Which workloads a resource belongs to.

use std::collections::BTreeMap;

use k8s_openapi::Resource;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::OwnerReference;
use serde::{Deserialize, Serialize};

use crate::kernel::object::api_group;
use crate::workload::WorkloadKind;

/// How many workloads reference a resource, which decides where a client shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "lowercase")]
pub enum Ownership {
    /// Exactly one workload: the resource is shown inside it.
    Owned,
    /// Several: editing it from one workload affects the others, and a client must say so.
    Shared,
    /// None: the resource is shown among the project's other resources (an unmounted volume
    /// still costs money, so it must stay reachable).
    Orphan,
}

/// A workload, by kind and name.
///
/// The derived order is kind, then name, as strings: [`WorkloadKind`]'s variants are declared
/// in alphabetical order.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct WorkloadRef {
    /// The workload's kind.
    pub kind: WorkloadKind,
    /// The workload's name.
    pub name: String,
}

/// The resolved ownership of one resource.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct Attribution {
    /// Owned, shared or orphan.
    pub ownership: Ownership,
    /// The referencing workloads, sorted by kind then name, without duplicates; always present,
    /// empty for an orphan.
    pub owners: Vec<WorkloadRef>,
}

/// An object of the namespace by API group, kind and name, as Kubernetes'
/// `TypedLocalObjectReference` names one.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct LocalObjectRef {
    /// Its API group, empty for the core group.
    pub group: String,
    /// Its kind.
    pub kind: String,
    /// Its name.
    pub name: String,
}

impl LocalObjectRef {
    /// The object `group`, `kind`, `name`.
    #[must_use]
    pub fn new(group: &str, kind: &str, name: &str) -> Self {
        Self {
            group: group.to_owned(),
            kind: kind.to_owned(),
            name: name.to_owned(),
        }
    }

    /// The object `name` of kind `K`.
    #[must_use]
    pub fn of<K: Resource>(name: &str) -> Self {
        Self::new(K::GROUP, K::KIND, name)
    }

    /// The object `owner` names.
    #[must_use]
    pub fn of_owner(owner: &OwnerReference) -> Self {
        Self::new(api_group(&owner.api_version), &owner.kind, &owner.name)
    }

    /// The object of `workload`.
    #[must_use]
    pub fn of_workload(workload: &WorkloadRef) -> Self {
        let WorkloadRef { kind, name } = workload;
        Self::new(api_group(kind.api_version()), kind.as_str(), name)
    }

    /// The workload it is; `None` for an object of any other kind.
    #[must_use]
    pub fn workload(&self) -> Option<WorkloadRef> {
        Some(WorkloadRef {
            kind: WorkloadKind::of(&self.group, &self.kind)?,
            name: self.name.clone(),
        })
    }
}

/// The attribution of every object in one namespace, and the workloads it was computed from.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NamespaceAttribution {
    /// Every object other than workloads and the kinds controllers generate (ReplicaSets, Pods),
    /// of any kind. Left out: the `kube-root-ca.crt` ConfigMap kube-apiserver adds to every
    /// namespace, and machinery Secrets (service account tokens, Helm release records).
    pub objects: BTreeMap<LocalObjectRef, Attribution>,
    /// The workloads, sorted by kind then name.
    pub workloads: Vec<WorkloadRef>,
}

impl NamespaceAttribution {
    /// The attribution of the object `name` of kind `K`.
    #[must_use]
    pub fn of<K: Resource>(&self, name: &str) -> Option<&Attribution> {
        self.objects.get(&LocalObjectRef::of::<K>(name))
    }
}
