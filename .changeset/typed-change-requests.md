---
default: major
---

# The API refuses changes that contradict themselves

**BREAKING:** scripts that send changes to `/api/v1/projects/{project}/plan` and `apply` must be updated. `valueFrom` and `probe` now have the shape Kubernetes uses, a new domain names its Ingress or Gateway in `route`, and a private image names its login in `pull`. [The upgrade notes](https://oss.zeabur.com/docs/zeabur/upgrade/notes#update-scripts-that-call-the-http-api) list each field. The panel and `zeaburctl` work as before.

A variable with no value or with two, a health check of two kinds and an image with two logins used to be accepted, and Zeabur OSS kept only part of what was sent. They now get `400`, with the field that is wrong.
