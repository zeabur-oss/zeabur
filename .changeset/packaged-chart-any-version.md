---
default: patch
---

# A packaged Traefik or KEDA of an older chart major takes Zeabur's settings

Zeabur no longer refuses to install a component when RKE2 or k3s ships Traefik or KEDA with a chart major other than the catalog's. Zeabur Catalog v0.7.18 writes only its own settings to the packaged chart's HelmChartConfig, so they apply to the version the cluster runs.
