---
default: patch
---

# Security keys only writes the setting that Zeabur Identity reads

**Security keys only** in **Cluster** → **Settings** sets `admin-sign-in` in the ConfigMap `zeabur-identity-settings`. The page also shows the values `any` and `passkey` when you set them with kubectl, and keeps them until you turn the switch on.
