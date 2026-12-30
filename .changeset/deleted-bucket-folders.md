---
default: patch
---

# A deleted folder in object storage leaves the list at once

After you deleted a folder in a bucket, the empty folder stayed in the list for about two minutes. Now it is gone as soon as the delete is done.
