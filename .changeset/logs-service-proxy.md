---
default: patch
---

# Log history works without Zeabur Proxy

When Zeabur has no Zeabur Proxy, such as in Zeabur Desktop and `zeaburctl ui`, the Logs tab now reads log history from the cluster's VictoriaLogs through the Kubernetes API as you. This needs `get` on `services/proxy` for the log store's Service, which is the right to read every project's logs, and the page names it when it is missing. The log store is `observability/vlsingle-victoria-logs:9428` unless you set `--logs-service` (`ZEABUR_LOGS_SERVICE`, or `logsStore.service` in the Helm chart).
