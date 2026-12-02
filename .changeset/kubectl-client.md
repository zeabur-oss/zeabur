---
default: patch
---

# Sign in with kubectl after a chart install

The chart now registers `kubectl` with Zeabur Identity, next to `zeabur`: a public client for kubelogin on `http://127.0.0.1:8000/`, so signing in with kubectl works right after `helm install` or `helm upgrade`. A `kubectl` client you registered yourself with `zeabur-identityctl` stays as it is. [Sign in with kubectl](https://oss.zeabur.com/docs/zeabur/deploy/from-outside/#sign-in-with-kubectl) now holds the whole kubeconfig for a chart install, where to find the CA certificate on K3s and RKE2, and a prompt that lets a coding agent write it for you.
