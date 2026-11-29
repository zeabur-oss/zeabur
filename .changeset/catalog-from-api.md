---
default: patch
---

# Zeabur reads its components and templates only from Zeabur Catalog's API

Zeabur no longer carries a copy of Zeabur Catalog. The server reads the components, the templates and their measured idle use from the catalog's API together, and keeps what it read in the ConfigMap `zeabur-catalog`, so a restart offers the same templates until the next read. `zeaburctl components export` and `zeaburctl templates export` read the API too. With `templateFetch.enabled=false`, Zeabur offers no templates.
