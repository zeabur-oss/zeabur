---
default: patch
---

# Zeabur Identity finishes its requests before it restarts

Zeabur now installs Zeabur Identity v0.3.16. Requests and background tasks get 20 seconds to finish when Identity shuts down. If a worker that sign-in needs stops, Identity exits so that Kubernetes restarts it. Run `helm upgrade` to move Zeabur Identity to it.
