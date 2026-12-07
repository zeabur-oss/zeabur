---
default: patch
---

# The catalog is read when Zeabur OSS starts

The in-cluster server reads the Zeabur Catalog as soon as it starts, so the first page after an upgrade no longer waits for the whole catalog to download.
