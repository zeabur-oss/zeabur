---
default: patch
---

# Three interface lines no longer say what is not true

- On the cluster overview, an issuer without ACME solvers, such as a CA issuer, no longer shows "—" before what it can sign.
- The note under node alerts no longer says alerts are kept per project. Node alerts belong to no project.
- The project delete plan points to "Restore deleted project" only when the cluster has a Velero backup of the project. Otherwise it says to restore a database or volume from its S3 backup in a new project, and links to the steps.
