---
default: patch
---

# Network policy answers use namespace labels and ports

When you check which services can reach each other, Zeabur now reads the labels of the namespaces you can list, so a policy that admits a namespace by any label gives a clear answer. It also follows each Service port to the port the pod receives, and checks named ports, port ranges and protocols. Before, both cases showed "limited". A namespace you cannot list, or a service no Kubernetes Service selects, still shows "limited".
