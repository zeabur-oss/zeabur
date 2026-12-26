---
default: patch
---

# A plan reaches the services and servers you chose

- You can open a port only on a Service that sends to the chosen workload. The review names every workload that the port reaches, and warns about each database.
- When Kubernetes can't keep to the servers you chose, the plan says so and asks you to choose them by name.
- Pods of a new scheduled task no longer have a label that could send them the service's requests.
- When a debug terminal can't start because of its image, the next attempt uses the image you enter.
