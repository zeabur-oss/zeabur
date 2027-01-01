---
default: patch
---

# Terminals react while output is slow, and a service's history takes only the right it uses

A terminal accepts **Ctrl+C** and closes when you sign out, also while your browser can't keep up with what the process prints. When Zeabur OSS can't ask Kubernetes whether you may open a terminal, it says so and opens none. Before, it opened the terminal without an answer.

You can see and roll back the releases of a Deployment with the right to list ReplicaSets, and those of a StatefulSet or DaemonSet with the right to list ControllerRevisions. Zeabur OSS reads only the releases of that service, which is faster in projects with many services.
