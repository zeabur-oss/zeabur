---
default: patch
---

# Components install and remove only through their Job, and those on a HelmChart move to it

Zeabur no longer writes a component's objects step by step. Each install and removal writes the component's Job, and a catalog build without a Job image refuses. A component that Zeabur installed through a k3s `HelmChart` shows changes to apply. Applying them runs its Job, which takes each Helm release over from the k3s Helm controller and keeps its values. The Job then deletes the `HelmChart`, its `HelmChartConfig` and the `ClusterRoleBinding` that the controller made. Values a person set move into the component's values Secret, and other values move into its overrides Secret.
