//! Where Velero works: the namespace of its server's Deployment.
//!
//! Kubernetes does not record where an operator works, and Velero publishes nothing about it.
//! The chart sets `VELERO_NAMESPACE` to the Pod's own namespace [velero-chart], so Zeabur reads
//! the namespace of the Deployment that carries the chart's `app.kubernetes.io/name` label or the
//! `component` label of `velero install` [velero-install]. A server edited by hand to work in
//! another namespace is read where its Deployment is.
//!
//! [velero-chart]: https://github.com/vmware-tanzu/helm-charts/blob/main/charts/velero/templates/deployment.yaml
//! [velero-install]: https://github.com/vmware-tanzu/velero/blob/main/pkg/install/resources.go

/// The labels of Velero's server Deployment, the chart's and `velero install`'s.
pub const LABELS: [(&str, &str); 2] = [
    ("app.kubernetes.io/name", "velero"),
    ("component", "velero"),
];

/// The namespace when no server Deployment was found.
pub const DEFAULT: &str = "velero";
