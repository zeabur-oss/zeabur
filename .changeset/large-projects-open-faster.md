---
default: patch
---

# Large projects open faster

Zeabur OSS prepares a project with many services, pods and old releases in much less time. In our measurement, a project with 50 services, 100 pods, 500 ReplicaSets and 200 variables from one ConfigMap took 2 ms in place of 23 ms. One with 400 services, 800 pods and 4,000 ReplicaSets took 22 ms in place of 6 seconds. The time to read the objects from the Kubernetes API is not in these numbers.

When it reads the pods, volume claims and events of the whole cluster, it no longer keeps the parts that no page uses.
