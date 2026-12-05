---
default: patch
---

# Project pages open faster when Zeabur runs far from the cluster

A project page now waits on fewer kube-apiserver requests one after another: discovery, the controllers of failed Jobs, and the last reads run at the same time.
