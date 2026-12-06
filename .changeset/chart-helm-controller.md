---
default: patch
---

# The chart can install helm-controller

Clusters other than K3s and RKE2, such as KubeSolo, EKS, GKE, AKS and kind, run no helm-controller, so Zeabur could not install components there. Install the chart with `--set helmController.enabled=true` on such a cluster, and the chart installs helm-controller in its namespace. It watches `kube-system`, as K3s's own does. The install docs say which clusters set the value.
