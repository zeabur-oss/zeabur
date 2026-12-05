---
default: patch
---

# Components added to a chart k3s or RKE2 installs get that chart's full settings

When a component such as CrowdSec adds settings to Traefik that k3s or RKE2 installed, Zeabur now also writes Traefik's own catalog settings, as it does for a Traefik it installed. Before, only the added settings were written, so CrowdSec found no access log and detected nothing.

Zeabur does this only when the cluster's chart has the same major version as the catalog's. Otherwise it refuses and says to upgrade the cluster or turn off its packaged chart. k3s 1.36 and older package Traefik charts 39 and 40, and the catalog uses chart 42.
