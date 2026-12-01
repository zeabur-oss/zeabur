//! The fields Zeabur reads of mariadb-operator's `k8s.mariadb.com/v1alpha1` kinds, as of
//! mariadb-operator 26.10.2 (`config/crd/bases` of
//! <https://github.com/mariadb-operator/mariadb-operator/tree/26.10.2>).
//!
//! Each field names its upstream CRD path. A newer operator may add fields and enum values,
//! which the views ignore or read as text; a field of another shape is a gap (see
//! [`zeabur_model::ViewGap`]).

use k8s_openapi::apimachinery::pkg::util::intstr::IntOrString;
use serde::Deserialize;
use serde_json::Value;
use zeabur_model::Field;

/// `MariaDB`.
#[derive(Debug, Default, Deserialize)]
pub(super) struct Server {
    #[serde(default)]
    pub spec: ServerSpec,
    #[serde(default)]
    pub status: Option<ServerStatus>,
}

/// `MariaDB.spec`.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct ServerSpec {
    /// `spec.suspend`.
    pub suspend: Field<bool>,
    /// `spec.replicas`.
    pub replicas: Field<i64>,
    /// `spec.replication`.
    pub replication: Field<Replication>,
    /// `spec.image`.
    pub image: Field<String>,
    /// `spec.port`.
    pub port: Field<i64>,
    /// `spec.database`.
    pub database: Field<String>,
    /// `spec.username`.
    pub username: Field<String>,
    /// `spec.passwordSecretKeyRef`.
    pub password_secret_key_ref: Field<SecretKey>,
    /// `spec.rootPasswordSecretKeyRef`.
    pub root_password_secret_key_ref: Field<SecretKey>,
    /// `spec.storage`.
    pub storage: Field<Storage>,
    /// `spec.resources`, as written.
    pub resources: Option<Value>,
}

#[derive(Debug, Default, Deserialize)]
pub(super) struct Replication {
    pub enabled: Option<bool>,
}

#[derive(Debug, Default, Deserialize)]
pub(super) struct SecretKey {
    pub name: Option<String>,
    pub key: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Storage {
    pub size: Option<IntOrString>,
    pub storage_class_name: Option<String>,
}

/// `MariaDB.status`.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct ServerStatus {
    /// `status.conditions`.
    pub conditions: Field<Vec<StatusCondition>>,
    /// `status.currentPrimary`.
    pub current_primary: Field<String>,
    /// `status.defaultVersion`.
    pub default_version: Field<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub(super) struct StatusCondition {
    pub r#type: Option<String>,
    pub status: Option<String>,
    pub reason: Option<String>,
    pub message: Option<String>,
}

/// `Backup`.
#[derive(Debug, Default, Deserialize)]
pub(super) struct Backup {
    #[serde(default)]
    pub spec: BackupSpec,
}

/// `Backup.spec`.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct BackupSpec {
    /// `spec.mariaDbRef`.
    pub maria_db_ref: Field<Named>,
    /// `spec.schedule`.
    pub schedule: Field<Schedule>,
    /// `spec.maxRetention`.
    pub max_retention: Field<String>,
    /// `spec.storage`.
    pub storage: Field<BackupStorage>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub(super) struct Named {
    pub name: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub(super) struct Schedule {
    pub cron: Option<String>,
    pub suspend: Option<bool>,
}

#[derive(Debug, Default, Deserialize)]
pub(super) struct BackupStorage {
    pub s3: Option<S3>,
}

/// `spec.storage.s3`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct S3 {
    pub bucket: Option<String>,
    pub prefix: Option<String>,
    pub endpoint: Option<String>,
    pub region: Option<String>,
    pub tls: Option<Tls>,
    pub secret_access_key_secret_key_ref: Option<Named>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub(super) struct Tls {
    pub enabled: Option<bool>,
}
