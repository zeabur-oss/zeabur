---
default: patch
---

# Uploads into a container no longer fail after 60 seconds

A file of up to 100 MB can take as long as your connection needs. Before, a proxy that limits the time of a request, such as Traefik in K3s with its 60 seconds, stopped the upload. If the connection drops, the file that was there stays as it was.
