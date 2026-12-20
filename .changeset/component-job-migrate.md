---
default: patch
---

# Components installed through a HelmChart move to their Job

A component that Zeabur installed through a k3s `HelmChart` shows changes to apply. Applying them runs the component's Job. The Job takes each Helm release over from the k3s Helm controller, keeps its values, and then deletes the `HelmChart`, its `HelmChartConfig` and the `ClusterRoleBinding` the controller made. The values a person set move into the component's values Secret, and other values move into its overrides Secret.
