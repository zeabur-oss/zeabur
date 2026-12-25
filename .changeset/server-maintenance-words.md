---
default: patch
---

# Say in plain words what a server's maintenance waits for

Before the replicas of a server move, the drawer lists the services that stop first, then those that hold up the move. When a service can lose only some of its replicas at a time, the drawer says so. Long groups show five names, and the services that keep running are one line.
