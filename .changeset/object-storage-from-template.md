---
default: minor
---

# Object storage comes from Zeabur Catalog and can update

A new object storage is made from the `seaweedfs` template of Zeabur Catalog, with the image pinned by digest, a service account of its own and an administrator key, so the S3 gateway asks for a key from its first start. Existing object storage stays as it is.

When the catalog has a newer SeaweedFS release, **Update to** on the **Settings** tab moves an object storage to it. Deleting an object storage also deletes the service account and the key that Zeabur made for it.
