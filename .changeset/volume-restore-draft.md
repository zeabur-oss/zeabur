---
default: patch
---

# The server builds the changes of a volume restore

- `POST /api/v1/projects/{project}/volumes/{claim}/restores/draft` takes a snapshot and where it goes, a new claim or the claim itself, and returns the changes to plan. The new claim copies the access modes, storage class, volume mode and size of the claim.
- `getVolumeRestores` no longer returns `template`. A claim with a `schedule` can be restored.
