---
default: patch
---

# Keep the original file until the store confirms a move or rename

If the store does not confirm a multipart upload, Zeabur keeps any pending parts and shows the upload ID so you can check the result.

Restoring to the current disk is available only when its StatefulSet has zero replicas. If the disk or StatefulSet changes, the disk is in use, or Zeabur cannot check them, Zeabur asks you to review the restore again before writing anything.
