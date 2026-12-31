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

/// The group of `api_version` (`apps/v1`), empty for the core group (`v1`).
#[must_use]
pub fn api_group(api_version: &str) -> &str {
    api_version.split_once('/').map_or("", |(group, _)| group)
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
}
