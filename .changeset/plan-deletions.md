---
default: patch
---

# Deleting keeps what isn't yours to lose

- A database's disks are recognized by the replica numbers Kubernetes really gives, such as `0` and `1`. A disk whose name only looks similar, such as one that ends in `00`, stays out of the deletion.
- A route that also sends traffic to a backend you keep stays, including a backend in another project. It still names the service you deleted, so its traffic to that service fails until you edit the route.
- When you remove a disk from a service and delete it together, the review names any scheduled task that still uses the disk.
- Removing a component stops and asks for a new review if another object has taken the name of one you reviewed.
- In the API, `owned` works for workloads, databases and object stores. For any other object the answer now says so.
