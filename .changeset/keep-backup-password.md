---
default: patch
---

# Setting up backups of a disk again keeps the password of the earlier backups

Setting up a disk's backups again after they were stopped replaced the password that opens the earlier backups. Zeabur OSS now keeps it. Backups with typed keys can also be set up again.

If you already set up a disk's backups twice, check its **Backups** tab. When backups fail since then, the password in the Secret `<disk>-backup` no longer fits the backups in the storage.

- **You have a copy of the earlier password**: put it back as `RESTIC_PASSWORD` in that Secret. The earlier backups open again, and new ones go to the same folder.
- **You have no copy**: the earlier backups can't be opened. Stop the backups and set them up again with another folder, so that new backups run.

Keep a copy of `RESTIC_PASSWORD` outside the cluster.
