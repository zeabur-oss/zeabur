---
default: patch
---

# A Compose file keeps the database number and options of its addresses

When Zeabur OSS creates the databases of a Compose file:

- `redis://cache:6379/1` keeps the database number, so a queue and a cache no longer share one database. PostgreSQL, MySQL, MariaDB and Redis addresses keep their options, such as `?schema=shop`.
- An empty `REDIS_PASSWORD` in the file no longer replaces the generated password.
- `postgres:16-alpine` gets PostgreSQL 16, not the default version.
