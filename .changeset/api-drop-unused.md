---
default: patch
---

# The API no longer answers fields nothing used

`GET /api/v1/projects/{project}/services/{kind}/{name}` and the fields that neither the web interface, `zeaburctl` nor the server read are gone. The pages look the same.
