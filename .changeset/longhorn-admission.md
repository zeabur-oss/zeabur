---
default: patch
---

# Component installs wait for admission webhooks to start

When a chart registers a webhook before its service has an endpoint, Zeabur retries the affected apply up to 30 times. This lets Longhorn finish creating its local storage class without a second click on Install.
