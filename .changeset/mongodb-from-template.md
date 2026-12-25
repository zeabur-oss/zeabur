---
default: minor
---

# MongoDB comes from Zeabur Catalog and can update by itself

A new MongoDB is made from the `mongodb` template of Zeabur Catalog, with the image pinned by digest, a restricted security context and a service account of its own. The form offers MongoDB 8.0, and no longer 7.0. Existing databases stay as they are.

**Automatic updates** is in the form, on by default, and on the **Settings** tab of every MongoDB that the Percona Operator runs. When it is on, the operator asks Percona every day for the recommended patch release and moves the database to it. The page says what the operator sends. When it is off, **Update to** offers the newer patch release of the catalog.
