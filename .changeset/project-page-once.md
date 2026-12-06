---
default: patch
---

# The project page shows each problem once

Needs attention lists every problem of the project, failing backups included, and the other parts of the page no longer repeat them. Activity shows changes only. Alerts, domains, storage, object storage and backups are one Resources summary: each line gives its count and what is wrong, and opens its full list.

A backup tool's schedule and its runs, such as a K8up `Schedule` and the `Backup` and `Prune` it makes, no longer show as services. A backup run's page lists the Job it created. Object stores are listed under Services, with the databases.
