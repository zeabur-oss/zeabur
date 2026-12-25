---
default: patch
---

# `zeaburctl ui` can deploy templates that need a domain

Start it with `--cluster-issuer <name>`, or set `ZEABUR_CLUSTER_ISSUER`, to name the cert-manager ClusterIssuer that signs the certificates of new domains. Before, a template such as Grafana or Keycloak could not be deployed from `zeaburctl ui`, and the message named an option that only the installed Zeabur OSS had.
