---
default: patch
---

# The API says where each object of a project belongs

`GET /api/v1/projects/{project}/placement` puts each object under a service, database or volume and on its Backups, Domains, Scaling, Variables or Runs tab, or in Other resources. Objects of a catalog component's CRDs go where the component declares, such as a mariadb-operator Backup on its MariaDB's Backups tab and a K8up Schedule on each volume it backs up. Only the newest run of a schedule counts toward the state, so an old failed backup no longer keeps a database red.
