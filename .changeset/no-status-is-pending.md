---
default: patch
---

# A new K8up backup reads as running, not unknown

A K8up backup that the operator has not reported on yet now reads as running. Before, it read as unknown for its first seconds. A backup whose status does not read still shows why.
