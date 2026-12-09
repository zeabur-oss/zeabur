---
default: patch
---

# Export databases with any name and password

Exporting a MySQL or MariaDB database whose name contains a space or a wildcard, or starts with a dash, now works. A password with a double quote or a backslash no longer breaks the export of MySQL, MariaDB and MongoDB databases.
