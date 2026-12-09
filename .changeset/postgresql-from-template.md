---
default: patch
---

# New PostgreSQL databases come from Zeabur Catalog

New → Database and Docker Compose create a PostgreSQL database from Zeabur Catalog's `postgresql` template. Its image follows the image catalog of the CloudNativePG component, so a component update moves it to the new image. The form offers the versions and member counts the template allows.

When a component update changes the image catalog, the plan lists the databases that restart and marks those with one member, which stop for a short time. Existing databases keep their image and do not restart. The size presets of PostgreSQL now set a CPU limit, so the settings page shows the size of an existing database as custom until a preset is picked.

A component installed before the catalog added an inline step, such as CloudNativePG's image catalog, now shows that step as not started. Until its changes are applied, New → Database and Docker Compose do not offer PostgreSQL to people who can read the cluster's components, and say why.
