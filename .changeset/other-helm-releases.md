---
default: patch
---

# Other Helm releases on the components page

The components page now lists the cluster's other Helm releases below the catalog, read-only. Each row shows the release, its namespace, its chart and version, the tool that manages it (Helm, Flux or Argo CD) and its status. A chart installed with `helm install`, Flux or Argo CD shows there, and a component that Zeabur installed does not show twice. Zeabur reads only the labels of the release Secrets and never their contents.
