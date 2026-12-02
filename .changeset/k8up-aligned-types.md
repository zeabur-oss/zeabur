---
default: patch
---

# One K8up object that does not read no longer fails the backups page

Zeabur reads K8up's schedules, backups, restores and snapshots through types that list only the fields it uses, checked against the CRDs of the K8up release the catalogue installs. A schedule or run that does not read is one row that says why and counts as possibly covering every annotated volume; the other objects still show. Before, one such object made the whole backups answer fail. A snapshot or restore that does not read is named on the volume's restore panel, and a snapshot that does not read leaves the backups a project deletion would lose unknown, not none.
