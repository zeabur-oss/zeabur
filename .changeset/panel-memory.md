---
default: patch
---

# Zeabur uses less memory when many people open it at once

Zeabur OSS needs much less memory when several people open **Home** or **Cluster** at the same moment. Before, a few people at once could use up its memory, and Kubernetes then restarted it and signed everyone out. On a test cluster with 50 services, 20 people can now open **Home** in the same instant. The pages show the same as before. **Cluster** → **Security** and the lists of problems also need less memory on clusters with many services.

The memory limit of Zeabur's Pod is now 256 MiB instead of 128 MiB. Kubernetes does not reserve it, so Zeabur does not take more memory while few people use it.
