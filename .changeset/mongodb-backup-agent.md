---
default: patch
---

# Restore a MongoDB database reliably

New MongoDB databases use Percona Backup for MongoDB 2.17.1, the version that Percona Operator for MongoDB 1.24 is made for. With the older one, a restore could fail because its agent did not start in time.
