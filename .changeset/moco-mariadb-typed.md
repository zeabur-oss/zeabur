---
default: patch
---

# MOCO and mariadb-operator objects read through the fields Zeabur uses

Zeabur now reads MOCO MySQL clusters and backup policies, and mariadb-operator servers and backups, through the fields it uses. A newer operator that adds a field or a value of an enum no longer makes the object unreadable. A field of another shape than its CRD gives it leaves out only what needs it, such as the state or the connection, and the database page names the field.
