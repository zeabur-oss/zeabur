---
default: patch
---

# Keep the S3 destinations' namespace out of the projects

`zeabur-s3-destinations` holds the keys of every S3 destination, so it can no longer be added as a project, and no member can get a role in it. If it is a project in your cluster, remove it in the project's settings; nothing in it is deleted.
