---
default: minor
---

# Update MySQL and MariaDB from database settings

**New → Database** uses the MySQL and MariaDB templates from the catalog. New MariaDB databases use the catalog version. The current catalog offers 12.3 and no longer offers 11.8 for new databases.

When the catalog has a newer patch for your database's version line, choose **Update to** in **Settings** to review the image change. Your database keeps its current image until you apply the plan. A single member stops serving requests while it restarts.
