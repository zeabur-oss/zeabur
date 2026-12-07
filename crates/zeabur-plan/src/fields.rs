//! Who reapplies the fields they own; the ownership itself is read with
//! [`zeabur_graph::fields`].

use serde::{Deserialize, Serialize};
pub use zeabur_graph::fields::{Step, owners};
use zeabur_model::adapters::provenance::Tool;

/// A tool that writes a field again from its own source, so a change by hand comes back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub enum Reapplier {
    /// Helm.
    Helm,
    /// Argo CD.
    #[serde(rename = "Argo CD")]
    ArgoCd,
    /// Flux.
    Flux,
    /// `kubectl apply`, run again by hand or by a script.
    #[serde(rename = "kubectl")]
    Kubectl,
}

/// The tool behind a manager that writes what it owns again.
///
/// - Helm 3 writes as `helm` [helm-manager]; Flux's helm-controller and kustomize-controller as
///   `helm-controller` and `kustomize-controller` [flux-ssa]; Argo CD as `argocd-controller`
///   (server-side apply) or `argocd-application-controller` [argocd-ssa].
/// - `kubectl apply` writes as `kubectl-client-side-apply`, or as `kubectl` with `--server-side`
///   [kubectl-ssa].
///
/// [helm-manager]: https://github.com/helm/helm/blob/main/pkg/kube/client.go
/// [flux-ssa]: https://fluxcd.io/flux/components/kustomize/kustomizations/#server-side-apply
/// [argocd-ssa]: https://argo-cd.readthedocs.io/en/stable/user-guide/sync-options/#server-side-apply
/// [kubectl-ssa]: https://kubernetes.io/docs/reference/using-api/server-side-apply/#managers
#[must_use]
pub fn reapplier(manager: &str) -> Option<Reapplier> {
    match manager {
        "helm" => Some(Reapplier::Helm),
        "kustomize-controller" | "helm-controller" => Some(Reapplier::Flux),
        "kubectl" | "kubectl-client-side-apply" => Some(Reapplier::Kubectl),
        _ if manager.starts_with("argocd") => Some(Reapplier::ArgoCd),
        _ => None,
    }
}

/// The deployment tool behind a manager that reapplies what it owns on its next sync or upgrade.
///
/// Zeabur never takes one of its fields over. `kubectl apply` is no such tool: it runs again only
/// when someone runs it.
#[must_use]
pub fn reapplying_tool(manager: &str) -> Option<Tool> {
    match reapplier(manager)? {
        Reapplier::Helm => Some(Tool::Helm),
        Reapplier::ArgoCd => Some(Tool::ArgoCd),
        Reapplier::Flux => Some(Tool::Flux),
        Reapplier::Kubectl => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tools_that_reapply_are_known_by_their_manager() {
        assert_eq!(reapplying_tool("argocd-controller"), Some(Tool::ArgoCd));
        assert_eq!(reapplying_tool("kubectl-client-side-apply"), None);
        assert_eq!(
            reapplier("kubectl-client-side-apply"),
            Some(Reapplier::Kubectl)
        );
        assert_eq!(reapplier("kubectl-edit"), None);
    }
}
