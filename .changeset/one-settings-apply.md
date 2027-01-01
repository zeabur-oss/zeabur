---
default: major
---

# One API address applies every reviewed cluster setting

**BREAKING:** scripts that apply a reviewed plan for a cluster setting or a notification channel must be updated. They now send it to `POST /api/v1/cluster/settings/apply`, and name the setting in the request:

```json
{"setting": {"type": "nodeLabels", "node": "vps-3"}, "writes": []}
```

`writes` are the ones the plan returned. The answer is always `200` with the objects written. The addresses that end in `/plan` stay the same, and the panel and `zeaburctl` work as before. These addresses are gone:

- `/api/v1/cluster/ai-builder/apply`
- `/api/v1/cluster/backups/apply`
- `/api/v1/cluster/build-permissions/apply`
- `/api/v1/cluster/github-app/apply`
- `/api/v1/cluster/nodes/{node}/labels/apply`
- `/api/v1/cluster/nodes/{node}/maintenance/apply`
- `/api/v1/cluster/nodes/{node}/reservation/apply`
- `/api/v1/cluster/notifications/apply`
- `/api/v1/cluster/s3-destinations/apply`
- `/api/v1/cluster/store-fences/{name}/apply`
- `/api/v1/projects/{project}/notifications/apply`
