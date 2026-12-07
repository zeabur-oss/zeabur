---
default: patch
---

# Read failures use Kubernetes' own answer shape

- A list the person may not read, an API the cluster does not serve, and an object that does not match its definition are all reported as a Kubernetes `Status` in `errors`, with its `reason` (`Forbidden`, `NotFound`, `Invalid`) and, for a field, the `field` that does not read.
- Rights such as "may change" use the shape of a `SubjectAccessReview` status: `allowed`, `denied`, `reason`.
- A conclusion that misses one of its inputs, such as a backup target's state or the Backups verdict, is shown as unknown with the failed read as its reason, never as "none" or "ok".
