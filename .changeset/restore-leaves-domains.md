---
default: patch
---

# Restoring a project into a copy leaves domains and addresses alone

When you restore a project that still exists, **Cluster → Backups** only makes the copy. The original keeps running and keeps its domains. **Move domains** and **Rewrite addresses** are gone from the page.

To send a domain to the copy, remove it from the service in the original project and add it to the service in the copy. To make the copy use its own services, change the addresses in each service's settings.

A deleted project that you restore under its own name can still bring its domains back from the backup.

The API no longer has the `moveDomains` plan. `attachDomains` no longer takes `to`. The plan no longer lists `managed`, nor the services and secrets of the backup.
