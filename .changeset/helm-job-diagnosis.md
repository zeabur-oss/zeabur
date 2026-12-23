---
default: patch
---

# Failed component installs explain what went wrong in the Helm Job

A failed chart step shows the cause when the installer Pod still has evidence, with commands to inspect the Job and its Pods. The Helm release and its workloads stay visible even when the installer log cannot be read.
