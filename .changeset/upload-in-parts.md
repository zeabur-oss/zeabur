---
default: patch
---

# Uploads to object storage and builds no longer fail after 60 seconds

Object storage files and folders for a build are now sent in parts, one short request each. A proxy that limits the time or the size of a request, such as Traefik in K3s with its 60 seconds, no longer stops the upload. If the connection drops, only the part that failed is sent again. Several large uploads at once no longer restart Zeabur OSS.
