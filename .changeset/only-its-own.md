---
default: patch
---

# Deleting one thing keeps everything that only shares its name

- Deleting a MongoDB or an object store deletes the disks its own pods use. A disk that only has a matching name, such as one from an older store, is listed in the review and not ticked.
- **Stop** on a disk's backups shows only for a schedule that backs up that disk alone. The Secret and the PodConfig stay, because a restore needs them.
- Moving a domain to an issuer keeps your own certificate's Secret while another route or pod uses it.
- Removing a storage location keeps a Secret of the same name that isn't part of it.
- Deleting a service removes only the network rule that Zeabur OSS made for it.

If you added your own certificate in v0.3, see the [upgrade notes](https://oss.zeabur.com/docs/zeabur/upgrade/notes) for what stays behind.
