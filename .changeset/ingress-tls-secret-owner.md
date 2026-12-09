---
default: patch
---

# Attribute an Ingress TLS Secret to its workloads

The project sidebar no longer lists the TLS Secret of an Ingress (`spec.tls[].secretName`) as unused. The Secret now belongs to the workloads the Ingress routes to, as the Ingress does.
