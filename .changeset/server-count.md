---
default: minor
---

# Review Longhorn and Traefik settings as the cluster grows

**Cluster** and `zeaburctl lint` suggest more copies for new Longhorn volumes or a second Traefik replica when enough servers can run them. Cluster administrators can select **Review setting** to see the current suggestion before saving. Zeabur OSS skips settings you chose yourself.
