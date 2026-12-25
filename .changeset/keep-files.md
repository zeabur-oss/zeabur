---
default: patch
---

# Copying, moving or uploading a file no longer loses one

When you replace a file or folder in a container, the old one stays in place until the new one is complete. If the copy takes too long, Zeabur OSS tells you where the new one is. In a bucket, an upload, copy or move doesn't replace an object that someone else wrote in the meantime, unless you chose to replace it. A move keeps the original if it changed while it was being copied. Deleting several files again after one failed no longer stops at a file that is already gone.

The API's `PUT …/buckets/{bucket}/object` now answers `409` for a key that exists. To replace the object, add `replace=true`.
