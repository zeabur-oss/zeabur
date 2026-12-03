---
default: patch
---

# One SeaweedFS store that does not read no longer fails a project's object storage

Zeabur now reads the SeaweedFS Operator's stores, buckets, access keys and IAM objects through small types that are checked against the operator CRDs. A store that does not read shows as one row that says why, and the other stores still show. A bucket, access key or IAM object that does not read is named, and what depends on it is left out. Before, one such object made the whole answer fail.

A store with no status yet, or with no `Ready` condition yet, shows as starting, not unknown. A bucket whose reclaim policy is a value Zeabur does not know no longer shows as keeping its contents; whether deleting it deletes them is shown as unknown.
