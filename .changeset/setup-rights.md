---
default: patch
---

# The installation gives its administrator rights back, or tells you that it didn't

The `zeabur-components` Job installs cert-manager as a cluster administrator. When it couldn't delete its ClusterRoleBinding afterwards, it still succeeded, and the rights stayed until the next `helm upgrade`. The Job now tries again, and fails if the ClusterRoleBinding is still there.

`zeaburctl doctor` has a new check, `setup-rights`. It warns when the Job is no longer running and its ClusterRoleBinding is still there, and shows the `kubectl delete clusterrolebinding` command that removes it. In Argo CD, a failed Job no longer leaves the ClusterRoleBinding behind: Argo CD deletes it.
