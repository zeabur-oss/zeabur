//! The Pod Security Standards' levels, as a namespace's labels name them and as a pod template
//! meets them [k8s-pss].
//!
//! [k8s-pss]: https://kubernetes.io/docs/concepts/security/pod-security-standards/

use serde::{Deserialize, Serialize};

/// The user and groups a workload's pods run as, and whether the kubelet checks that the user is
/// not root: its first container's security context, else the pod's. An absent user or group is
/// the image's.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct RunAs {
    /// `runAsUser`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<i64>,
    /// `runAsGroup`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<i64>,
    /// The pod's `fsGroup`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fs_group: Option<i64>,
    /// `runAsNonRoot`: the kubelet refuses to start a container whose user is root.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub non_root: Option<bool>,
}

/// A Pod Security Standards level, from the least to the most restrictive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub enum PodSecurityLevel {
    /// No restrictions.
    Privileged,
    /// Prevents known privilege escalations; a container may run as root.
    Baseline,
    /// Current hardening practice: non-root, no privilege escalation, every capability dropped
    /// but `NET_BIND_SERVICE`, a seccomp profile.
    Restricted,
}

impl PodSecurityLevel {
    /// The namespace label whose level Pod Security admission enforces: it refuses pods that
    /// break it [k8s-psa-labels].
    ///
    /// [k8s-psa-labels]: https://kubernetes.io/docs/concepts/security/pod-security-admission/#pod-security-admission-labels-for-namespaces
    pub const ENFORCE: &'static str = "pod-security.kubernetes.io/enforce";
    /// The namespace label whose level is recorded in the audit log.
    pub const AUDIT: &'static str = "pod-security.kubernetes.io/audit";
    /// The namespace label whose level is returned to the client as a warning.
    pub const WARN: &'static str = "pod-security.kubernetes.io/warn";

    /// The label value.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Privileged => "privileged",
            Self::Baseline => "baseline",
            Self::Restricted => "restricted",
        }
    }

    /// The level a label value names; `None` for any other value.
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "privileged" => Some(Self::Privileged),
            "baseline" => Some(Self::Baseline),
            "restricted" => Some(Self::Restricted),
            _ => None,
        }
    }
}

/// A setting of a pod template that a level does not allow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct PodSecuritySetting {
    /// The container that has it; absent for a setting of the pod.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub container: Option<String>,
    /// Its field, as the YAML names it, without `securityContext` (`capabilities.add`).
    pub field: String,
    /// Its value, the volume's name for a volume; absent when the level requires the field and
    /// it is not set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
}

impl std::fmt::Display for PodSecuritySetting {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.field)?;
        self.value
            .iter()
            .try_for_each(|value| write!(f, ": {value}"))
    }
}

#[cfg(test)]
mod tests {
    use super::PodSecurityLevel;

    #[test]
    fn levels_read_their_label_values_and_order_by_strictness() {
        for level in [
            PodSecurityLevel::Privileged,
            PodSecurityLevel::Baseline,
            PodSecurityLevel::Restricted,
        ] {
            assert_eq!(PodSecurityLevel::parse(level.as_str()), Some(level));
        }
        assert_eq!(PodSecurityLevel::parse("Restricted"), None);
        assert!(PodSecurityLevel::Baseline < PodSecurityLevel::Restricted);
    }
}
