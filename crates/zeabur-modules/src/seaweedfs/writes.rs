//! What Zeabur writes for object storage: buckets, and the size of a `Seaweed`.

use serde::{Deserialize, Serialize};
use zeabur_model::kernel::quantity::bytes;

use super::crd::{
    Bucket, BucketAccess, BucketSpec, CredentialsSpec, IdentityRef, IdentitySpec,
    PolicyBindingSpec, PolicyEffect, PolicyRef, PolicySpec, PolicyStatement, ReclaimPolicy,
    S3Credentials, S3Identity, S3Policy, S3PolicyBinding, SeaweedRef, Subject, SubjectKind,
};
use crate::merge_patch::{Json, Object};

/// `SeaweedFS` writes each bucket to volumes of its own and makes 7 at a time, each up to
/// `volumeSizeLimitMB` (30000 by default and at most). Without a count, a volume server takes as
/// many volumes as fit in the free space of the node's disk, not of its claim: a small store gets
/// one volume and cannot store a bucket.
/// <https://github.com/seaweedfs/seaweedfs/blob/4.48/weed/topology/volume_growth.go>
const VOLUMES: u64 = 100;
const MAX_VOLUME_MB: u64 = 30_000;

/// The IAM user Zeabur makes for the store `store`.
#[must_use]
pub fn user_of(store: &str) -> String {
    format!("{store}-app")
}

fn store_ref(store: &str) -> SeaweedRef {
    SeaweedRef {
        name: store.to_owned(),
        namespace: None,
    }
}

/// The IAM user [`user_of`] a store, which services use: it may do everything in the store.
#[derive(Debug)]
pub struct StoreUser {
    /// The user.
    pub identity: S3Identity,
    /// Its access key, which the operator writes to a Secret of the same name.
    pub credentials: S3Credentials,
    /// What it may do.
    pub policy: S3Policy,
    /// The policy given to the user.
    pub binding: S3PolicyBinding,
}

/// The user of the new store `store`.
#[must_use]
pub fn store_user(store: &str) -> StoreUser {
    let name = user_of(store);
    StoreUser {
        identity: S3Identity::new(
            &name,
            IdentitySpec {
                seaweed_ref: store_ref(store),
                name: None,
                reclaim_policy: None,
                disabled: None,
            },
        ),
        credentials: S3Credentials::new(
            &name,
            CredentialsSpec {
                seaweed_ref: store_ref(store),
                identity_ref: IdentityRef { name: name.clone() },
                secret_ref: None,
                reclaim_policy: None,
            },
        ),
        policy: S3Policy::new(
            &name,
            PolicySpec {
                seaweed_ref: store_ref(store),
                name: None,
                statements: vec![PolicyStatement {
                    effect: PolicyEffect::Allow,
                    actions: vec!["s3:*".to_owned()],
                    resources: vec!["*".to_owned()],
                }],
                policy_document: None,
                reclaim_policy: None,
            },
        ),
        binding: S3PolicyBinding::new(
            &name,
            PolicyBindingSpec {
                seaweed_ref: store_ref(store),
                policy_ref: PolicyRef { name: name.clone() },
                subjects: vec![Subject {
                    kind: SubjectKind::S3Identity,
                    name: name.clone(),
                }],
                reclaim_policy: None,
            },
        ),
    }
}

/// The bucket `bucket` of the store `store`, which the store's user reads and writes. It goes
/// with its contents.
#[must_use]
pub fn bucket(store: &str, bucket: &str) -> Bucket {
    Bucket::new(
        &format!("{store}-{bucket}"),
        BucketSpec {
            seaweed_ref: Some(store_ref(store)),
            cluster_ref: None,
            name: Some(bucket.to_owned()),
            reclaim_policy: Some(ReclaimPolicy::Delete),
            access: vec![BucketAccess {
                user: user_of(store),
                actions: ["Read", "Write", "List", "Tagging"]
                    .map(str::to_owned)
                    .to_vec(),
            }],
        },
    )
}

/// The size of each volume in MB and the number of volumes, so that they fill `storage`; none
/// when it does not parse.
#[must_use]
pub fn volume_limits(storage: &str) -> Option<(u64, u64)> {
    let mib = bytes(storage)? >> 20;
    let size = (mib / VOLUMES).clamp(1, MAX_VOLUME_MB);
    Some((size, (mib / size).max(1)))
}

/// The fields of a `Seaweed`'s spec Zeabur edits; the others stay as they are.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoreEdit {
    /// The image.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    /// The master.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub master: Option<MasterEdit>,
    /// The volume servers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume: Option<VolumeEdit>,
    /// The other fields.
    #[serde(flatten)]
    pub rest: Object,
}

/// The master's fields Zeabur edits.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MasterEdit {
    /// The size of each volume.
    #[serde(
        rename = "volumeSizeLimitMB",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub volume_size_limit_mb: Option<u64>,
    /// The other fields.
    #[serde(flatten)]
    pub rest: Object,
}

/// The volume servers' fields Zeabur edits.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VolumeEdit {
    /// The volumes each server holds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_volume_counts: Option<u64>,
    /// What each server asks for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requests: Option<Object>,
    /// The other fields.
    #[serde(flatten)]
    pub rest: Object,
}

/// The volume servers' disks of `storage`, and the volumes to fill them; the operator grows each
/// claim in place.
pub fn grow(spec: &mut StoreEdit, storage: &str) {
    let limits = volume_limits(storage);
    if let Some((size, _)) = limits {
        spec.master.get_or_insert_default().volume_size_limit_mb = Some(size);
    }
    let volume = spec.volume.get_or_insert_default();
    if let Some((_, count)) = limits {
        volume.max_volume_counts = Some(count);
    }
    volume
        .requests
        .get_or_insert_default()
        .insert("storage".to_owned(), Json::String(storage.to_owned()));
}

#[cfg(test)]
mod tests {
    use serde_json::{from_value, json, to_value};

    use super::*;

    #[test]
    fn volumes_fill_the_disk() {
        assert_eq!(volume_limits("10Gi"), Some((102, 100)));
        assert_eq!(volume_limits("10Ti"), Some((30_000, 349)));
        assert_eq!(volume_limits("50Mi"), Some((1, 50)));
        assert_eq!(volume_limits("big"), None);
    }

    #[test]
    fn growing_keeps_the_other_requests() {
        let mut spec: StoreEdit = from_value(json!({
            "master": {"replicas": 1},
            "volume": {"replicas": 1, "requests": {"cpu": "100m", "storage": "10Gi"}},
        }))
        .unwrap();
        grow(&mut spec, "20Gi");
        assert_eq!(
            to_value(&spec).unwrap(),
            json!({
                "master": {"replicas": 1, "volumeSizeLimitMB": 204},
                "volume": {
                    "replicas": 1,
                    "maxVolumeCounts": 100,
                    "requests": {"cpu": "100m", "storage": "20Gi"},
                },
            })
        );
    }

    #[test]
    fn a_bucket_is_the_stores_users() {
        let bucket = to_value(bucket("files", "photos")).unwrap();
        assert_eq!(bucket["metadata"]["name"], "files-photos");
        assert_eq!(
            bucket["spec"],
            json!({
                "name": "photos",
                "seaweedRef": {"name": "files"},
                "reclaimPolicy": "Delete",
                "access": [{"user": "files-app", "actions": ["Read", "Write", "List", "Tagging"]}],
            })
        );
    }
}
