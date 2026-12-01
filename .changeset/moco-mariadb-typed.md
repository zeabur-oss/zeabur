---
default: patch
---

# MOCO and mariadb-operator objects are read by their own schemas

Zeabur now reads MOCO MySQL clusters and backup policies, and mariadb-operator servers and backups, with types made from the CRDs of MOCO v0.37.0 and mariadb-operator 26.10.2. An object that does not match its definition, such as a MOCO cluster whose conditions lack a reason or a MariaDB without a condition time, shows only its name, labels and annotations, without the details read from its spec or status.
