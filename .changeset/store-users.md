---
default: patch
---

# Object storage says who uses it before you delete it

Before you delete object storage or revoke an access key, the review names the services that use it. It also finds services that load the whole Secret, and says what it couldn't read. If someone adds a bucket or key after you open the review, Zeabur OSS asks you to review again, so nothing is left behind.

A new database or access key is refused when its Secret would have the same name as one that another database or store uses.

The object storage page still opens when you can't read some of its objects, and says what is missing.

The API answers with the object storage of a project, and with the services that use each database and store, in `GET /api/v1/projects/{project}`. `GET /api/v1/projects/{project}/object-storage` and `GET /api/v1/projects/{project}/databases/{engine}/{name}/readers` are gone.
