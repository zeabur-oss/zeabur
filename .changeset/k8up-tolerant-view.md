---
default: patch
---

# One K8up object that does not read no longer fails the backups page

Zeabur reads K8up's schedules, backups, restores and snapshots through the fields it uses, so a field of another shape, or one a newer K8up adds, leaves out only what needs it. A schedule or run that does not read is listed with the field and the K8up release, and counts as possibly covering every annotated volume. Before, one such object made the whole backups answer fail. A snapshot that does not read leaves the backups a project deletion would lose unknown, not none.
