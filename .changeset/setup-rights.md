---
default: patch
---

# The installation gives its administrator rights back, or tells you that it didn't

The `zeabur-components` Job installs cert-manager as a cluster administrator and gives the rights back at the end, by deleting its ClusterRoleBinding. If that doesn't work, the Job tries again, and fails while the ClusterRoleBinding is still there.

`zeaburctl doctor` has a new check, `setup-rights`. It warns when the Job is no longer running and its ClusterRoleBinding is still there, and shows the `kubectl delete clusterrolebinding` command that removes it. In Argo CD, the ClusterRoleBinding also goes when the Job failed.
