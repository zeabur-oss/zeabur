---
default: patch
---

# The first S3 destination saves on a cluster without its namespace

Saving the first S3 destination failed with "zeabur-s3-destinations doesn't exist." because Zeabur tested the ConfigMap and Secret before the namespace that the same plan creates. Zeabur now creates the namespace first, then tests and writes the destination.
