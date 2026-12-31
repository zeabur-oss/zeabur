---
default: patch
---

# Zeabur uses less memory when several people open it at once

Zeabur OSS needs much less memory when several people open **Home** or **Cluster** at the same moment. Before, a few people at once could use up its memory, and Kubernetes then restarted it and signed everyone out. The pages show the same as before. **Cluster** → **Security** and the lists of problems also need less memory on clusters with many services.
