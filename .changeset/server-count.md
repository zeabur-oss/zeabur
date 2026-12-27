---
default: minor
---

# Review Longhorn and Traefik settings as the cluster grows

**Cluster** and `zeaburctl lint` suggest more copies for new Longhorn volumes and a second Traefik replica when the cluster has enough servers for them. **Review setting** fills in the suggested value, and nothing changes until you save. Values you set yourself stay as they are.
