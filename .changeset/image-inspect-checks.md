---
default: patch
---

# Image inspection checks deploy rights and keeps redirects on HTTPS

Reading an image's ports in the deploy form now needs the right to create Deployments in the project; without it the answer is `403` and Zeabur does not contact the registry. A registry served over HTTPS can no longer redirect the read to plain HTTP. The install guide now names the link-local ranges that Zeabur never connects to.
