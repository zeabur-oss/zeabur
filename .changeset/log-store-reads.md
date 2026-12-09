---
default: patch
---

# Fence the log store from project replicas

Zeabur in the cluster now reads the log store at its Service address, after checking that the person may `get` its `services/proxy`, as it does for the metrics store. Zeabur no longer adds its own NetworkPolicy for Zeabur Proxy to VictoriaLogs.

The cluster page now suggests a NetworkPolicy for the VictoriaLogs store from Zeabur Catalog. It lets in only the collector, vmagent, Zeabur and Zeabur Proxy. Zeabur on your computer still reads through the service proxy, so it shows log history only when the store runs on the node that runs kube-apiserver.
