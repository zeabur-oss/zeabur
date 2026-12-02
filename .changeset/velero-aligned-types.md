---
default: patch
---

# One Velero object that does not read no longer fails a project's backups

Zeabur reads Velero's schedules, backups, storage locations, volume backups, restores and download requests through types that list only the fields it uses, checked against the CRDs of the Velero release the catalogue installs. On a project's backups, a Velero schedule or backup that does not read is one row that says why and counts as possibly covering the project and its volumes; the other objects still show. Before, one such object made the whole answer fail. A Velero backup that does not read also counts as a backup a project deletion may lose. Fields of a schedule or storage location that Zeabur does not know stay as they are when Zeabur changes it.

A Velero or K8up backup that its operator has not picked up yet, with no status, now shows as running, not unknown. A Velero download request whose status does not read fails at once with the reason, not after the wait for a signed URL.
