---
default: patch
---

# Keep the original file until the store confirms a move or rename

If the store does not answer when a large upload ends, Zeabur asks again. If it still gets no answer, the upload fails and Zeabur removes the parts it sent.

Restoring to the current disk is available only when its StatefulSet has zero replicas. If the disk or StatefulSet changes, the disk is in use, or Zeabur cannot check them, Zeabur asks you to review the restore again before writing anything.
