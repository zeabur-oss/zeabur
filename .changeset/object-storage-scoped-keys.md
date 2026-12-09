---
default: patch
---

# Access keys limited to some buckets

An object storage's **Overview** has an **Access keys** section. **New access key** makes a key that can only read, or read and write, the buckets you choose, for a CDN, a backup tool or another outside service. The key is the SeaweedFS Operator's own user, key and S3 policy, so the S3 gateway refuses the key on other buckets, and refuses uploads and deletes from a read-only key. Each key shows its buckets and access and its credentials, and revoking it stops it at once.
