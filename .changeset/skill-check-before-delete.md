---
default: patch
---

# Agents check that data can come back before they delete it

With the `zeabur-oss` skill, an agent that is asked to delete a project, volume, database or object storage first reads each volume's reclaim policy and the last finished backup, and tells you. If the data can't come back, it doesn't delete: it offers a backup, or you delete it in Zeabur OSS.
