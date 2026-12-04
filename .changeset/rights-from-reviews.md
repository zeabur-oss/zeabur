---
default: patch
---

# A closed button says which action is missing and whom to ask

- A closed button no longer names a role or a Kubernetes rule. It says which action you may not do, and to ask a project admin or a cluster administrator.
- The YAML view's Edit and Delete follow the object's own access reviews: `GET /api/v1/projects/{project}/objects/{group}/{version}/{resource}/{name}` answers `canEdit` and `canDelete`.
- `GET /api/v1/rights` is removed. Zeabur asks kube-apiserver what you may do and keeps no permission table of its own.
