//! The backups in a location's bucket that Velero cannot read, from its server's log.
//!
//! Each minute, Velero lists the backups in the bucket and creates a `Backup` for each one that
//! the cluster does not have [velero-sync]. When the store refuses one, Velero writes the error to
//! its log and goes on: the location stays `Available`, `status.lastSyncedTime` moves on, and no
//! object or metric names the backup.
//!
//! With a customer key (SSE-C), the AWS plugin sends the current key with each read [velero-aws].
//! A store refuses an object made with another key with `403`, and still lists it.
//!
//! [velero-sync]: https://github.com/vmware-tanzu/velero/blob/v1.18.2/pkg/controller/backup_sync_controller.go
//! [velero-aws]: https://github.com/vmware-tanzu/velero-plugin-for-aws/blob/v1.14.5/velero-plugin-for-aws/object_store.go

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::crd::BackupStorageLocation;

/// What Velero logs for a backup of the bucket that it cannot read.
const MESSAGES: [&str; 2] = [
    "Error checking backup exist from backup store",
    "Error getting backup metadata from backup store",
];

/// A backup in a location's bucket that Velero cannot read, so the cluster does not list it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UnreadBackup {
    /// Its name in the bucket.
    pub name: String,
    /// The location.
    pub location: String,
    /// It was made with another backup key than the location has now.
    pub other_key: bool,
    /// Velero's own words.
    pub reason: String,
}

/// The fields of a log line, as Velero names them with `--log-format json`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Line {
    msg: String,
    backup: String,
    backup_location: String,
    #[serde(rename = "error.message")]
    error: String,
}

impl Line {
    fn read(line: &str) -> Option<Self> {
        if line.starts_with('{') {
            return serde_json::from_str(line).ok();
        }
        Some(Self {
            msg: field(line, "msg")?,
            backup: field(line, "backup")?,
            backup_location: field(line, "backupLocation")?,
            error: field(line, "error")?,
        })
    }
}

/// The value of `key` in a `key=value` line, where a value with spaces is quoted.
fn field(line: &str, key: &str) -> Option<String> {
    let (_, rest) = line.split_once(&format!(" {key}="))?;
    if rest.starts_with('"') {
        return serde_json::Deserializer::from_str(rest)
            .into_iter()
            .next()?
            .ok();
    }
    rest.split_whitespace().next().map(str::to_owned)
}

/// The backups of `location` that `log` says Velero cannot read, by name, without those in
/// `listed`: Velero read them since.
#[must_use]
pub fn unread_backups(
    log: &str,
    location: &BackupStorageLocation,
    listed: &BTreeSet<&str>,
) -> Vec<UnreadBackup> {
    let name = location.metadata.name.clone().unwrap_or_default();
    let place = format!(
        "{}/{name}",
        location.metadata.namespace.as_deref().unwrap_or_default()
    );
    let has_key = location.spec.config.as_ref().is_some_and(|config| {
        ["customerKeyEncryptionSecret", "customerKeyEncryptionFile"]
            .iter()
            .any(|key| config.get(*key).is_some_and(|value| !value.is_empty()))
    });
    log.lines()
        .filter(|line| MESSAGES.iter().any(|message| line.contains(message)))
        .filter_map(Line::read)
        .filter(|line| {
            MESSAGES.contains(&line.msg.as_str())
                && line.backup_location == place
                && !listed.contains(line.backup.as_str())
        })
        // The newest line about a backup is the last one.
        .map(|line| (line.backup, line.error))
        .collect::<BTreeMap<_, _>>()
        .into_iter()
        .map(|(backup, reason)| UnreadBackup {
            name: backup,
            location: name.clone(),
            other_key: has_key && reason.contains("StatusCode: 403"),
            reason,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// From Velero v1.18.2 with its AWS plugin v1.14.5: `zeabur-1` was made with another key, in
    /// `SeaweedFS` 4.59, and `zeabur-2` without a key, in `MinIO` 2025-05-24.
    const TEXT: &str = r#"time="2026-12-29T07:07:18Z" level=error msg="Error checking backup exist from backup store" backup=zeabur-1 backupLocation=velero/default controller=backup-sync error="rpc error: code = Unknown desc = operation error S3: HeadObject, https response error StatusCode: 403, RequestID: 18F5A7650695A5F7F2F0E5E7, HostID: , api error Forbidden: Forbidden" error.file="/go/src/github.com/vmware-tanzu/velero/pkg/controller/backup_sync_controller.go:153" error.function="github.com/vmware-tanzu/velero/pkg/controller.(*backupSyncReconciler).Reconcile" logSource="pkg/controller/backup_sync_controller.go:153"
time="2026-12-29T07:07:18Z" level=error msg="Error checking backup exist from backup store" backup=zeabur-2 backupLocation=velero/default controller=backup-sync error="rpc error: code = Unknown desc = operation error S3: HeadObject, https response error StatusCode: 400, RequestID: 18F5A7B8D8E2A77B, HostID: dd9025bab4ad464b049177c95eb6ebf374d3b3fd1af9251148b658df7ac2e3e8, api error BadRequest: Bad Request" error.file="/go/src/github.com/vmware-tanzu/velero/pkg/controller/backup_sync_controller.go:153" error.function="github.com/vmware-tanzu/velero/pkg/controller.(*backupSyncReconciler).Reconcile" logSource="pkg/controller/backup_sync_controller.go:153"
time="2026-12-29T07:07:18Z" level=error msg="Error checking backup exist from backup store" backup=other-1 backupLocation=velero/other controller=backup-sync error="StatusCode: 403"
"#;
    const JSON: &str = r#"{"backup":"zeabur-1","backupLocation":"velero/default","error.message":"api error StatusCode: 403","level":"error","msg":"Error checking backup exist from backup store","time":"2026-12-29T03:00:01Z"}"#;

    fn location(key: Option<&str>) -> BackupStorageLocation {
        serde_json::from_value(serde_json::json!({
            "metadata": {"name": "default", "namespace": "velero"},
            "spec": {"provider": "aws", "objectStorage": {"bucket": "b"},
                     "config": key.map(|k| BTreeMap::from([("customerKeyEncryptionSecret", k)]))}
        }))
        .unwrap()
    }

    fn found(log: &str, key: Option<&str>, listed: &[&str]) -> Vec<(String, bool)> {
        unread_backups(log, &location(key), &listed.iter().copied().collect())
            .into_iter()
            .map(|b| (b.name, b.other_key))
            .collect()
    }

    #[test]
    fn a_403_with_a_customer_key_means_another_key() {
        let key = Some("velero-backup-key/key");
        assert_eq!(
            found(TEXT, key, &[]),
            [
                ("zeabur-1".to_owned(), true),
                ("zeabur-2".to_owned(), false)
            ]
        );
        assert_eq!(found(JSON, key, &[]), [("zeabur-1".to_owned(), true)]);
        assert_eq!(found(JSON, None, &[]), [("zeabur-1".to_owned(), false)]);
    }

    #[test]
    fn a_backup_that_velero_listed_since_is_left_out() {
        let key = Some("velero-backup-key/key");
        assert_eq!(
            found(TEXT, key, &["zeabur-1"]),
            [("zeabur-2".to_owned(), false)]
        );
    }

    #[test]
    fn the_reason_is_what_velero_wrote() {
        let backups = unread_backups(TEXT, &location(None), &BTreeSet::new());
        assert!(
            backups[0]
                .reason
                .starts_with("rpc error: code = Unknown desc = operation error S3")
        );
        assert!(backups[0].reason.ends_with("Forbidden: Forbidden"));
    }
}
