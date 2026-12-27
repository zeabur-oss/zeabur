//! The reports Trivy Operator writes: `aquasecurity.github.io/v1alpha1` `VulnerabilityReport` and
//! `ExposedSecretReport`, with only the fields Zeabur reads [trivy-types].
//!
//! Neither kind has a `spec`: the findings are in the top-level `report`. The test checks the types
//! against the CRDs the catalogue installs (`fixtures/crds/trivy-operator.yaml`).
//!
//! [trivy-types]: https://github.com/aquasecurity/trivy-operator/tree/v0.37.0/pkg/apis/aquasecurity/v1alpha1

use k8s_openapi::jiff::Timestamp;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// The known vulnerabilities of one container's image.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub struct VulnerabilityReport {
    /// The findings.
    pub report: VulnerabilityReportData,
}

/// What a `VulnerabilityReport` says.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct VulnerabilityReportData {
    /// When the image was scanned.
    #[schemars(with = "String")]
    pub update_timestamp: Timestamp,
    /// The registry of the image.
    #[serde(default)]
    pub registry: Registry,
    /// The image.
    pub artifact: Artifact,
    /// The findings.
    pub vulnerabilities: Vec<ReportedVulnerability>,
}

/// Where a scanned image is.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub struct Registry {
    /// Its host (`index.docker.io`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
}

/// A scanned image.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub struct Artifact {
    /// Its repository (`library/nginx`).
    #[serde(default)]
    pub repository: String,
    /// Its tag, or empty.
    #[serde(default)]
    pub tag: String,
    /// Its digest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub digest: Option<String>,
}

/// A known vulnerability of a package in the image.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ReportedVulnerability {
    /// Its number (`CVE-2026-1234`).
    #[serde(rename = "vulnerabilityID")]
    pub vulnerability_id: String,
    /// The package.
    pub resource: String,
    /// The package's version in the image.
    pub installed_version: String,
    /// The versions that have the fix, or empty.
    pub fixed_version: String,
    /// How serious it is.
    pub severity: Severity,
    /// What it is about.
    pub title: String,
    /// The advisory.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub primary_link: Option<String>,
}

/// The secrets in the files of one container's image.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub struct ExposedSecretReport {
    /// The findings.
    pub report: ExposedSecretReportData,
}

/// What an `ExposedSecretReport` says.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub struct ExposedSecretReportData {
    /// The registry of the image.
    #[serde(default)]
    pub registry: Registry,
    /// The image.
    pub artifact: Artifact,
    /// The findings.
    pub secrets: Vec<ReportedSecret>,
}

/// A password, key or token in a file of the image.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub struct ReportedSecret {
    /// The file.
    pub target: String,
    /// What it is (`AWS Access Key ID`).
    pub title: String,
    /// How serious it is.
    pub severity: Severity,
}

/// How serious a finding is, the least serious first.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize, JsonSchema, ToSchema,
)]
#[serde(rename_all = "UPPERCASE")]
#[schema(as = TrivySeverity)]
pub enum Severity {
    /// The advisory does not say.
    Unknown,
    /// Low.
    Low,
    /// Medium.
    Medium,
    /// High.
    High,
    /// Critical.
    Critical,
}
