---
default: patch
---

# A component step whose Helm install failed shows the release and its workloads apart

When helm-controller's install job for a component fails, the step stays failed and now also shows when the job failed, the latest Helm release revision with its status and time, and how many of the release's workloads are ready. When the release was deployed again outside Zeabur after the job failed, the step says so and notes that helm-controller's next install job may change it.
