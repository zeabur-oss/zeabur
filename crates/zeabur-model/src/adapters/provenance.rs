//! Which deployment tool manages an object, from the labels and annotations it writes.

use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;

use crate::adapters::label;

/// The recommended label naming the tool that manages an object, read verbatim.
pub const MANAGED_BY_LABEL: &str = "app.kubernetes.io/managed-by";

/// Argo CD's annotation-based resource tracking.
pub const ARGO_CD_TRACKING_ID_ANNOTATION: &str = "argocd.argoproj.io/tracking-id";
/// Argo CD's label-based resource tracking.
pub const ARGO_CD_INSTANCE_LABEL: &str = "argocd.argoproj.io/instance";
/// Set by Flux's kustomize-controller on the objects a `Kustomization` applies.
pub const FLUX_KUSTOMIZATION_LABEL: &str = "kustomize.toolkit.fluxcd.io/name";
/// Set by Flux's helm-controller on the objects a `HelmRelease` installs.
pub const FLUX_HELM_RELEASE_LABEL: &str = "helm.toolkit.fluxcd.io/name";
/// Set by Helm on every object of a release.
pub const HELM_RELEASE_NAME_ANNOTATION: &str = "meta.helm.sh/release-name";
/// Set by Helm on every object of a release: the release's namespace.
pub const HELM_RELEASE_NAMESPACE_ANNOTATION: &str = "meta.helm.sh/release-namespace";
/// Set by Helm on every object of a release: `<chart>-<version>`.
pub const HELM_CHART_LABEL: &str = "helm.sh/chart";
/// The `type` of the Secrets Helm's default storage driver keeps release records in.
pub const HELM_RELEASE_SECRET_TYPE: &str = "helm.sh/release.v1";

pub use crate::kernel::tool::Tool;

/// The tool managing an object, if its marks are present.
///
/// The GitOps tools are checked before Helm: Flux installs charts with Helm, and Argo CD can
/// render them, so a Helm mark beside theirs means the GitOps tool is the one that reapplies.
#[must_use]
pub fn detect_tool(meta: &ObjectMeta) -> Option<Tool> {
    let labels = meta.labels.as_ref();
    let annotations = meta.annotations.as_ref();
    if label(annotations, ARGO_CD_TRACKING_ID_ANNOTATION).is_some()
        || label(labels, ARGO_CD_INSTANCE_LABEL).is_some()
    {
        Some(Tool::ArgoCd)
    } else if label(labels, FLUX_KUSTOMIZATION_LABEL).is_some()
        || label(labels, FLUX_HELM_RELEASE_LABEL).is_some()
    {
        Some(Tool::Flux)
    } else if label(annotations, HELM_RELEASE_NAME_ANNOTATION).is_some()
        || managed_by(meta).is_some_and(|tool| tool.eq_ignore_ascii_case("Helm"))
    {
        Some(Tool::Helm)
    } else {
        None
    }
}

/// The [`MANAGED_BY_LABEL`], verbatim.
#[must_use]
pub fn managed_by(meta: &ObjectMeta) -> Option<&str> {
    label(meta.labels.as_ref(), MANAGED_BY_LABEL)
}

/// Whether a Secret of this `type` is one of Helm's release records rather than configuration.
#[must_use]
pub fn is_helm_release_secret(secret_type: &str) -> bool {
    secret_type == HELM_RELEASE_SECRET_TYPE
}

/// The chart a release's objects name in [`HELM_CHART_LABEL`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChartLabel {
    /// The chart's name.
    pub name: String,
    /// Its version, as the label has it, without a leading `v`.
    pub version: String,
}

/// Splits `<chart>-<version>` at the first dash that a `MAJOR.MINOR.PATCH` version follows, with
/// an optional `v`: a chart name may hold dashes, and a version may hold a pre-release.
#[must_use]
pub fn parse_chart_label(value: &str) -> Option<ChartLabel> {
    let (name, version) = value
        .match_indices('-')
        .filter(|&(at, _)| at > 0)
        .filter_map(|(at, _)| value.split_at_checked(at))
        .find_map(|(name, rest)| {
            let version = rest.strip_prefix('-')?;
            starts_version(version).then_some((name, version))
        })?;
    Some(ChartLabel {
        name: name.to_owned(),
        version: version.strip_prefix('v').unwrap_or(version).to_owned(),
    })
}

fn starts_version(text: &str) -> bool {
    let text = text.strip_prefix('v').unwrap_or(text);
    let mut parts = text.splitn(3, '.');
    (0..3).all(|_| {
        parts
            .next()
            .is_some_and(|part| part.starts_with(|c: char| c.is_ascii_digit()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn split(value: &str) -> Option<(String, String)> {
        parse_chart_label(value).map(|c| (c.name, c.version))
    }

    #[test]
    fn a_chart_label_splits_at_the_version() {
        assert_eq!(
            split("ingress-nginx-4.10.0"),
            Some(("ingress-nginx".into(), "4.10.0".into()))
        );
        assert_eq!(
            split("cert-manager-v1.19.1"),
            Some(("cert-manager".into(), "1.19.1".into()))
        );
        assert_eq!(
            split("app-1.2.3-rc.1_build"),
            Some(("app".into(), "1.2.3-rc.1_build".into()))
        );
    }

    #[test]
    fn a_label_without_a_version_names_no_chart() {
        assert_eq!(split("traefik"), None);
        assert_eq!(split("-1.2.3"), None);
    }
}
