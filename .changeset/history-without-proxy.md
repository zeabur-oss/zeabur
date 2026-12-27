---
default: major
---

# Choose which permissions the Zeabur server has

Viewers and Developers can see usage, request charts and uptime for their own project without extra setup. Developers can also see logs and the request list. Any Prometheus server can supply the metrics.

Before you upgrade, remove `proxy` from your Helm values, or add `--set proxy=null` to the upgrade command if it reuses the old values. If you set `proxy.logs.url`, set `logsStore.service` to `namespace/name:port` instead.

The server reads project history without Zeabur Proxy. Helm enables `ownAccess.terminals`, `ownAccess.catalogCopy` and `ownAccess.projectHistory` by default. Set any of them to `false` to omit that Role and RoleBinding. Removing a binding in the cluster also turns off the feature without a restart. Container terminals, the online catalog, current usage and current replica logs still work.
