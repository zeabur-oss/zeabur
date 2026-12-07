---
default: patch
---

# Zeabur Catalog v0.7.2: Velero installs without S3 settings

- Velero installs without a bucket, an S3 URL or a credentials file. Pick a destination on **Cluster** → **Backups** after the install.
- Velero moves to 1.19.
- CrowdSec never bans the shared address space that Tailscale and source NAT use (100.64.0.0/10).
