---
default: patch
---

# Field ownership comes from the server's dry run

A plan now learns which fields a change takes from Helm, Argo CD, Flux or another manager from the server's dry run, not from Zeabur's guess. The server names the fields each manager loses, so list entries whose key the server filled, such as a container port's `protocol`, are found too. A change that takes a field Helm, Argo CD or Flux owns is still refused, and the plan still names any other manager whose field it takes.
