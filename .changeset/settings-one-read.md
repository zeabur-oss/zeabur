---
default: patch
---

# Service settings appear with the page

The image, registry login, start command, and health checks no longer wait for the deployments or the YAML, and stay visible when those can't be read. A health check always shows its real command and timing.

For scripts that read a project from the API: `probes` name their handler as Kubernetes does (`httpGet`, `tcpSocket`, `grpc`, `exec`) and add `command`, `periodSeconds`, and `failureThreshold`. A service adds `imagePullSecrets`.
