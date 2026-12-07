---
default: patch
---

# Node shells apply the reviewed writes, and the cluster kubectl terminal needs no token

- Opening or removing a node shell sends back the writes the plan showed, and Zeabur OSS writes those as you after checking that each is a write a node shell makes. The review no longer runs out after ten minutes.
- Opening the cluster kubectl terminal no longer carries a plan token. The apply checks that you're a cluster administrator, works the tools pod out again and starts it, or uses the one that still runs.
- `POST /api/v1/cluster/node-shells/apply` takes `writes` instead of `token`. `POST /api/v1/cluster/tools/apply` takes no body. Neither plan answer has `token` or `expiresAt`, and their `writes` have the shape of the other cluster plans.
