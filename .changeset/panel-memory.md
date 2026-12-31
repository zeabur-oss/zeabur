---
default: patch
---

# Several people can open the panel at once within its memory limit

Zeabur OSS uses much less memory when several people open **Home** or **Cluster** at the same moment, so Kubernetes no longer has to restart it and sign everyone out. The pages show the same as before. **Cluster** → **Security** and the lists of problems also need less memory on clusters with many services.
