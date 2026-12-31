---
default: patch
---

# A project's disks and Cluster → Disks agree

Both pages now show the same owner and size for a disk. **Data → Disks** no longer shows a disk that does not exist for a StatefulSet whose volumes are not made yet, and a volume that is still waiting for its disk shows the size it asks for. In the API, `GET /api/v1/projects/{project}` has the project's `disks`.
