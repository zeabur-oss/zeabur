---
default: major
---

# Project members can see their own project's history by default

Viewers and Developers can see usage, request charts and uptime for their own project without extra setup. Developers can also see logs and the request list. Any Prometheus server can supply the metrics.

Before you upgrade, remove `proxy` from your Helm values, or add `--set proxy=null` to the upgrade command if it reuses the old values. If you set `proxy.logs.url`, set `logsStore.service` to `namespace/name:port` instead.

If you limited who can connect to the metrics or log store, **Suggestions** on the cluster page asks you to delete that policy and create it again.

To turn off project history, set `ownAccess.projectHistory: false`.
