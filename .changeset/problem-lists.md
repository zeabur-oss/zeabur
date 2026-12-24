---
default: patch
---

# Home, project pages and the cluster page show the same list of problems

**Needs attention** now comes from one list that the server keeps, so the three pages agree on what is wrong and how bad it is. Each cause is listed once with the services it affects, and services of one project that fail for the same reason share a row. A service's own problem is no longer hidden behind a node or component that is down, and the cluster page lists components that are down. A project page says when it couldn't read everything.

An outage of cert-manager or metrics-server is now a warning instead of a failure. So is a failed build while the previous version keeps running, also in the service's own status. While **Home** is open, it checks every 30 seconds and picks up new problems by itself.

In the API, `GET /api/v1/projects/{project}/problems` and `GET /api/v1/cluster/problems` replace the two `incidents` endpoints. A diagnosis has `causedBy` in place of `incident`, and no longer has `group`.
