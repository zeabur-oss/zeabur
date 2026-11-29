---
default: minor
---

# Move replicas off and remove a node from its menu

The node menu on Cluster → Overview has **Move replicas off** and **Remove node**. Move replicas off picks the common `kubectl drain` flags and types the command into the cluster's kubectl terminal; you check it and press Enter. Remove node deletes the Node after a plan that warns about the only node, the last control-plane node or fewer than three left, replicas still on the node, and replicas whose volume is only on it. On a K3s or RKE2 server, deleting the Node also removes it from etcd.
