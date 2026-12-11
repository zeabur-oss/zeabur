---
default: patch
---

# Set the public DNS records and Kubernetes API address

Cluster admins can set **Public addresses** on the cluster page, for a cluster people reach through NAT, a CDN or a load balancer the cluster doesn't know about. The DNS records you write (A, AAAA, CNAME or another type such as ALIAS) are shown on the domain pages as written and in order, and the DNS check counts a domain as pointed when it resolves to an A or AAAA value or to an address a host name value resolves to. The Kubernetes API address becomes the `server` of the kubeconfig of each new API token and shows in the kubectl guide. With neither set, domain pages use the address the ingress reports, as before; a host name in that address is now looked up too.
