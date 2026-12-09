---
default: patch
---

# Fence the metrics store from project replicas

Zeabur in the cluster now reads the default metrics store at its Service address, after checking that the person may `get` its `services/proxy`. The same people can read usage history, disk use and the store's state in Settings as before. When Zeabur Proxy is down, usage history no longer falls back to kube-apiserver's service proxy.

The cluster page now suggests a NetworkPolicy for the VictoriaMetrics store from Zeabur Catalog. It lets in only vmagent, vmalert, Zeabur and Zeabur Proxy, so replicas in projects can no longer query every project's metrics. Zeabur on your computer still reads through the service proxy, so it shows usage history only when the store runs on the node that runs kube-apiserver.
