---
default: patch
---

# A suggestion's fix in the API names what to change

In `GET /api/v1/projects/{project}/gaps` and `GET /api/v1/cluster/gaps`, `fix` is now one object per kind of fix, such as `{"type": "backUpVolume", "claim": "…", "workload": {…}}` or `{"type": "limitConnections"}`. It replaces `kind`, `id` and the text in `params`. `zeaburctl doctor` now says in words what to do about each finding in the cluster.
