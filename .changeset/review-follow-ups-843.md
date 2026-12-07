---
default: patch
---

# Nodes no longer count pods as movable when PersistentVolumes cannot be listed

- When the person may not list PersistentVolumes, Nodes leaves out the movable, leaving and pinned pod counts and names `persistentvolumes` among the unreadable resources. Before, every pod counted as movable and none as pinned.
- The zh-TW and zh-CN warning about skipped cleanup uses everyday words.
