---
default: patch
---

# Zeabur's own refusals no longer blame the cluster

When Zeabur refuses a change before it reaches the cluster, such as basic auth on an HTTPRoute, the message now says Zeabur refused it and points at the details, instead of saying the cluster rejected it. The API answers these with the problem kind `refused` and the refusal's code, such as `feature_unsupported`.
