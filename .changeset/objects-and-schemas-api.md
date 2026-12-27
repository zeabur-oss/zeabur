---
default: patch
---

# The API says what each object of a project belongs to, and describes a kind

`GET /api/v1/projects/{project}/placement` lists every object of the project with the service, database, storage or disk it belongs to, the fields that connect it to other objects, or the reason it belongs to nothing. `GET /api/v1/schemas/{group}/{version}/{kind}` answers the cluster's JSON Schema of a kind. When the cluster refuses one of several edited objects, the refusal names that object and its field, for a field the kind doesn't have too.
