---
default: patch
---

# Restore a MongoDB database reliably

A restore could fail because the backup agent did not start in time. New MongoDB databases now use Percona Backup for MongoDB 2.17.1, the version that Percona Operator for MongoDB 1.24 is made for.
