---
default: patch
---

# Advice about a database without a disk no longer loses its data

The advice to keep a database's data on a disk had a button that mounted an empty disk and replaced the replica, so the data was gone. Zeabur OSS now says to export the data first, add the disk and import the data. The review of every change that replaces or stops such a database names the data that is lost.
