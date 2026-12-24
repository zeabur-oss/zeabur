---
default: patch
---

# Several people can open Zeabur OSS at once without restarting it

Zeabur OSS sends at most 64 requests to the Kubernetes API at a time, and the rest wait their turn. Before, each read opened a connection of its own, so a few people who opened Home together could use all of the server's memory. Kubernetes then restarted it and everyone was signed out.

It also keeps less of what it reads in memory, and asks the Kubernetes API less often whether you may adopt each namespace.
