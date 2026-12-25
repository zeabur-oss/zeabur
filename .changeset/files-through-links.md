---
default: patch
---

# The Files tab protects disks and secrets that are reached through a link

In many images `/var/run` is a link to `/run`. A folder where a disk is mounted can no longer be deleted or moved when its path goes through such a link, which emptied the disk. The value of a secret mounted there is no longer shown or downloaded from the **Files** tab. If Zeabur OSS can't tell where a volume is mounted in the container, it says so, and doesn't delete or move anything.
