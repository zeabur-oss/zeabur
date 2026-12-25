---
default: patch
---

# A failed export of MySQL or MariaDB is no longer an empty file, and stopping backups keeps settings that others use

- **Export:** when Zeabur OSS couldn't read the names of the databases, for example because the password was wrong, the export succeeded and the file held only `-- No databases`. It now fails with the reason. If you keep exports of MySQL or MariaDB, check that they are not almost empty.
- **Stop backups of a disk:** this also deleted the K8up `PodConfig` that the schedule names, even one you made or one that another schedule uses, whose backups then ran without those settings, such as the user they run as. Now only the one Zeabur OSS made goes, and only when no other schedule uses it.
