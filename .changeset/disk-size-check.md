---
default: patch
---

# A disk size that can't be applied is refused before it is written

A disk can't shrink, and a storage class such as local-path can't make one larger. If you set such a size for VictoriaMetrics or VictoriaLogs, Zeabur OSS now says why at the setting and writes nothing. Before, the operator refused the size and then stopped applying every other change to that store.
