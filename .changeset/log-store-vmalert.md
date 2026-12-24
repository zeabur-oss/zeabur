---
default: patch
---

# The log store's network policy lets Request metrics read it

**Request metrics** from Zeabur Catalog counts requests from the log store. The `zeabur-log-store` NetworkPolicy that Zeabur OSS offers under **Missing setup** used to block it, so it recorded no requests. If you already applied that policy, delete it with `kubectl delete networkpolicy zeabur-log-store -n observability`, then press **Fix** again on the cluster page. Between the two steps, any replica can connect to the log store.
