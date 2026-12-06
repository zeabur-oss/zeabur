---
default: patch
---

# A public port says how to connect when no load balancer gives an address

A public port now always has a node port (`allocateLoadBalancerNodePorts: true`). On a cluster with no load balancer, such as kubeadm without MetalLB, the Networking tab says so next to the waiting port and points to the node addresses, which the cluster numbered, instead of only waiting.
