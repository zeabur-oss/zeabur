---
default: patch
---

# Databases are listed with the services

The project sidebar now lists databases together with the services, with a database icon, in the group their `zeabur.com/group` or `app.kubernetes.io/part-of` label names. The separate Databases section is gone.

The projects list now counts databases in a project's services and health, so a project with only a database no longer says it has no services. The API gives each database its `group`.
