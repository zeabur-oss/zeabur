---
default: patch
---

# Velero, k3s and cert-manager objects are read by their own schemas

Zeabur now reads Velero backups and schedules, k3s Helm charts, system-upgrade-controller plans and cert-manager cluster issuers with types made from each tool's own definitions, and writes HTTPRoutes with the Gateway API project's types. What you see changes in a few places:

- On **Cluster** → **Backups**, a backup that Velero has queued or is about to start shows as running. A backup that Velero is deleting shows as unknown.
- A schedule, pause or **Back up now** plan is refused when the Velero schedule it changes does not match Velero's definition, instead of writing to it. Plans for the backup location still work.
- An object that does not match its tool's definition shows only its name, labels and annotations, without the details read from its spec or status.
