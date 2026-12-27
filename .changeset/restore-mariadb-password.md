---
default: patch
---

# A MariaDB database made from a backup accepts its password

The new database refused the password that Zeabur OSS showed for its app user, because a backup of MariaDB holds the passwords of the original. The new database now keeps them, as MySQL and MongoDB already did.
