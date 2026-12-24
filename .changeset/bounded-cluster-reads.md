---
default: patch
---

# Several people can open Zeabur OSS at once without restarting it

Zeabur OSS sends at most 64 requests to the Kubernetes API at a time, and the rest wait their turn. Before, each read opened a connection of its own, so a few people who opened Home together could use all of the server's memory. Kubernetes then restarted it and everyone was signed out.

Home and the problems on the cluster page no longer read every project again every 30 seconds. They are read when you open the page and when you come back to the tab.

A project's page reads the project every 5 seconds while a service rolls out, and every 15 seconds otherwise. Its list of problems is read again when something in the project changed.
