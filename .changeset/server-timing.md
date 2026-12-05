---
default: patch
---

# API answers say where their time went

Every API answer now carries a `Server-Timing` header: `kube` is the time Zeabur waited on kube-apiserver, with the number of requests it sent, and `total` is the whole answer. The browser's network panel shows them, which makes a slow page easy to explain.
