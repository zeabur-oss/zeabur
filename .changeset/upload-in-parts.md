---
default: patch
---

# Large uploads no longer fail after 60 seconds

Files for an object storage and folders for a build now go up in parts, one short request each. A proxy that ends long requests, such as the Traefik of K3s after 60 seconds, or that limits their size no longer stops the upload. If the connection drops, only the part that failed is sent again. Several large uploads at once no longer restart Zeabur OSS.
