---
default: patch
---

# Reserved amounts suggested from measured use

When the cluster has the Vertical Pod Autoscaler component, each new service gets a `VerticalPodAutoscaler` that only measures it (`updateMode: Off`), and deleting the service with what it made deletes it. A service's Settings show the CPU and memory the recommender suggests reserving, with a button that puts them in the draft; nothing changes a running service by itself. A service made before the component has a button that starts measuring it.
