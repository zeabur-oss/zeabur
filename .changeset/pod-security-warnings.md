---
default: patch
---

# Pod Security warnings come from Kubernetes

Project namespaces now warn at the Pod Security `restricted` level, and the plan shows the warning Kubernetes returns for a service that does not meet it. Zeabur no longer works out a Pod Security level for each service itself, and the service list no longer shows one. A project without the warn label shows a suggestion on its page that adds it.
