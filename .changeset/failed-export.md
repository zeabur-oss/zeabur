---
default: patch
---

# A failed export of MySQL or MariaDB is no longer an almost empty file

When Zeabur OSS couldn't read the names of the databases, for example because the password was wrong, the export succeeded and the file held only `-- No databases`. When it failed after some names, the other databases were missing. Such an export now fails. If you keep exports of MySQL or MariaDB, check that each holds your databases: `gunzip -c <file> | grep '^USE '`.
