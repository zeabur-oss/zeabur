---
default: patch
---

# You stay signed in when the sign-in service is busy

When Zeabur Identity is busy or fails, your session goes on, and Zeabur OSS tries again after a few seconds. When you sign out, your session is over at once, also while it is being renewed.

Zeabur Proxy answers each query for logs, requests or usage within 30 seconds in all. It serves a new certificate as soon as the certificate and key files match, without a restart. If you set `proxy.apiServer`, the network policy also allows the API server's port that the chart finds in your cluster.
