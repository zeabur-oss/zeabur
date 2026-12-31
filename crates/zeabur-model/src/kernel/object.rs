//! Which object is meant, and which kind an owner reference names.
//!
//! A kind is its group and its name: Volcano also has a `Job` and Knative a `Certificate`. The
//! version only says how a request reads and writes the object. An owner reference keeps the
//! version its controller wrote, so an owner is compared without it, as controller-runtime does
//! [enqueue-owner].
//!
//! [enqueue-owner]: https://github.com/kubernetes-sigs/controller-runtime/blob/v0.22.4/pkg/handler/enqueue_owner.go#L160-L200

use k8s_openapi::Resource;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::OwnerReference;
use serde::{Deserialize, Serialize};

use crate::kernel::denied::Denied;

/// The group of `api_version` (`apps/v1`), empty for the core group (`v1`).
#[must_use]
pub fn api_group(api_version: &str) -> &str {
    api_version.split_once('/').map_or("", |(group, _)| group)
}

/// Which resource a request is for: group, version, plural and kind.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ResourceRef {
    /// The API group; empty for the core group.
    pub group: String,
    /// The version.
    pub version: String,
    /// The plural resource name.
    pub resource: String,
    /// The kind.
    pub kind: String,
}

impl ResourceRef {
    /// A resource reference.
    #[must_use]
    pub fn new(group: &str, version: &str, resource: &str, kind: &str) -> Self {
        Self {
            group: group.to_owned(),
            version: version.to_owned(),
            resource: resource.to_owned(),
            kind: kind.to_owned(),
        }
    }

    /// The resource of the k8s-openapi type `K`.
    #[must_use]
    pub fn of<K: Resource>() -> Self {
        Self::new(K::GROUP, K::VERSION, K::URL_PATH_SEGMENT, K::KIND)
    }

    /// The resource of the objects with `api_version` and `kind`. [`Self::api_version`] gives back
    /// the same text, also for one that is no `apiVersion`.
    #[must_use]
    pub fn at(api_version: &str, resource: &str, kind: &str) -> Self {
        let (group, version) = api_version
            .split_once('/')
            .filter(|(group, _)| !group.is_empty())
            .unwrap_or(("", api_version));
        Self::new(group, version, resource, kind)
    }

    /// The object `name` of this resource in `namespace`; empty for a cluster-scoped one.
    #[must_use]
    pub fn target(&self, namespace: &str, name: &str) -> ObjectTarget {
        ObjectTarget {
            resource: self.clone(),
            namespace: namespace.to_owned(),
            name: name.to_owned(),
        }
    }

    /// Whether this is `resource` of `group`, at any version.
    #[must_use]
    pub fn is(&self, group: &str, resource: &str) -> bool {
        self.group == group && self.resource == resource
    }

    /// `group/version`, or `version` for the core group (the `apiVersion` of its objects).
    #[must_use]
    pub fn api_version(&self) -> String {
        if self.group.is_empty() {
            self.version.clone()
        } else {
            format!("{}/{}", self.group, self.version)
        }
    }

    /// `resource.group`, or `resource` for the core group, as RBAC and refusals name it.
    #[must_use]
    pub fn key(&self) -> String {
        if self.group.is_empty() {
            self.resource.clone()
        } else {
            format!("{}.{}", self.resource, self.group)
        }
    }

    /// The `list` of this resource in `namespace` or, when that is `None`, across the cluster.
    #[must_use]
    pub fn listed_in(&self, namespace: Option<&str>) -> Denied {
        Denied::new("list", &self.group, &self.resource, namespace, None)
    }

    /// The `get` of the object `name` of this resource; `namespace` is `None` for a
    /// cluster-scoped one.
    #[must_use]
    pub fn got(&self, namespace: Option<&str>, name: &str) -> Denied {
        Denied::new("get", &self.group, &self.resource, namespace, Some(name))
    }

    /// Whether this is the core group's Secrets.
    #[must_use]
    pub fn is_secret(&self) -> bool {
        self.is("", "secrets")
    }
}

/// The object a write addresses. Its JSON is [`TargetJson`].
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(from = "TargetJson", into = "TargetJson")]
pub struct ObjectTarget {
    /// The resource it is of.
    pub resource: ResourceRef,
    /// The namespace; empty for a cluster-scoped object.
    pub namespace: String,
    /// The name.
    pub name: String,
}

impl ObjectTarget {
    /// The namespace to read the object in; `None` for a cluster-scoped object.
    #[must_use]
    pub fn namespace(&self) -> Option<&str> {
        (!self.namespace.is_empty()).then_some(self.namespace.as_str())
    }

    /// What tells the object from every other: its group, plural, namespace and name. Each served
    /// version is the same object.
    #[must_use]
    pub fn key(&self) -> [&str; 4] {
        let ResourceRef {
            group, resource, ..
        } = &self.resource;
        [group, resource, &self.namespace, &self.name]
    }

    /// The object as a problem names it: its kind, name and namespace.
    #[must_use]
    pub fn shown(&self) -> String {
        let kind = &self.resource.kind;
        if self.namespace.is_empty() {
            format!("{kind} {}", self.name)
        } else {
            format!("{kind} {} in {}", self.name, self.namespace)
        }
    }
}

/// The object a cluster write addresses.
#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[cfg_attr(feature = "openapi", schema(as = WriteTarget))]
#[serde(rename_all = "camelCase")]
pub struct TargetJson {
    /// `apiVersion`.
    api_version: String,
    /// The kind.
    kind: String,
    /// The resource (plural).
    plural: String,
    /// The namespace; empty for a cluster-scoped object.
    #[serde(default)]
    namespace: String,
    /// The name.
    name: String,
}

impl From<TargetJson> for ObjectTarget {
    fn from(json: TargetJson) -> Self {
        Self {
            resource: ResourceRef::at(&json.api_version, &json.plural, &json.kind),
            namespace: json.namespace,
            name: json.name,
        }
    }
}

impl From<ObjectTarget> for TargetJson {
    fn from(target: ObjectTarget) -> Self {
        Self {
            api_version: target.resource.api_version(),
            kind: target.resource.kind,
            plural: target.resource.resource,
            namespace: target.namespace,
            name: target.name,
        }
    }
}

/// Whether `owner` is a `K`, at any version.
#[must_use]
pub fn owned_by<K: Resource>(owner: &OwnerReference) -> bool {
    owned_by_kind(owner, K::GROUP, K::KIND)
}

/// [`owned_by`] for a kind that has no k8s-openapi type.
#[must_use]
pub fn owned_by_kind(owner: &OwnerReference, group: &str, kind: &str) -> bool {
    owner.kind == kind && api_group(&owner.api_version) == group
}

#[cfg(test)]
mod tests {
    use k8s_openapi::api::batch::v1::Job;
    use serde_json::{from_value, json};

    use super::*;
    use crate::WorkloadKind;

    #[test]
    fn an_owner_is_matched_by_group_and_kind_at_any_version() {
        let owner = |api_version: &str| OwnerReference {
            api_version: api_version.to_owned(),
            kind: "Job".to_owned(),
            ..OwnerReference::default()
        };
        for (api_version, is_job) in [
            ("batch/v1", true),
            ("batch/v1beta1", true),
            ("batch.volcano.sh/v1alpha1", false),
            ("v1", false),
        ] {
            let owner = owner(api_version);
            assert_eq!(owned_by::<Job>(&owner), is_job, "{api_version}");
            let kind = is_job.then_some(WorkloadKind::Job);
            assert_eq!(WorkloadKind::of_owner(&owner), kind, "{api_version}");
        }
        let volcano = owner("batch.volcano.sh/v1alpha1");
        assert!(owned_by_kind(&volcano, "batch.volcano.sh", "Job"));
    }

    #[test]
    fn a_target_keeps_the_json_of_the_api() {
        for api_version in ["v1", "apps/v1", "apps/v1/x", "/v1", ""] {
            let json = json!({
                "apiVersion": api_version,
                "kind": "Deployment",
                "plural": "deployments",
                "namespace": "shop",
                "name": "web",
            });
            let target: ObjectTarget = from_value(json.clone()).unwrap();
            assert_eq!(serde_json::to_string(&target).unwrap(), json.to_string());
        }
    }

    #[test]
    fn every_served_version_of_an_object_has_the_same_key() {
        let at = |api_version| {
            ResourceRef::at(api_version, "certificates", "Certificate").target("shop", "web")
        };
        let v1 = at("cert-manager.io/v1");
        assert_eq!(v1.key(), at("cert-manager.io/v1beta1").key());
        assert_ne!(v1, at("cert-manager.io/v1beta1"));
        assert_ne!(v1.key(), at("networking.internal.knative.dev/v1").key());
    }
}
