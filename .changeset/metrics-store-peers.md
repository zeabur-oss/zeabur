---
default: patch
---

# The metrics store accepts only its own components and Zeabur

Zeabur now adds a NetworkPolicy to the VictoriaMetrics component: its store (vmsingle, port 8428) accepts connections only from vmagent, vmalert and Zeabur Proxy. Zeabur still reads it through kube-apiserver's `services/proxy`. Replicas in projects can no longer query it directly.
