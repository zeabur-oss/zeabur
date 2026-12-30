---
default: patch
---

# Object storage says who uses it before you delete it

Before you delete object storage or revoke an access key, the review names the services that use it. It also finds services that load the whole Secret, and says what it couldn't read.

A new PostgreSQL database is refused when the Secret of its password would have the name of a Secret that another database, a store or an access key uses.

The object storage page still opens when you can't read some of its objects, and says what is missing.

The API answers with the object storage of a project, and with the services that use each database and store, in `GET /api/v1/projects/{project}`. `GET /api/v1/projects/{project}/object-storage` and `GET /api/v1/projects/{project}/databases/{engine}/{name}/readers` are gone.
