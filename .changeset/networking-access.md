---
default: patch
---

# Passwords and IP allow lists move to each Ingress

The Networking tab no longer has an IP limits section. Under the domains, **Password and allowed IPs** lists each Ingress that Traefik serves. Its panel asks visitors for a password or lets in only some IP addresses on every domain of that Ingress, and its row shows which is on. Each domain's own panel now only sets its redirect. When an allow list can't be read, the panel shows the error and keeps the list as it is. Limiting where a service can connect moves to **Add rule** under **Connection rules**, and the **Outgoing** row shows the limit with **Edit**.
