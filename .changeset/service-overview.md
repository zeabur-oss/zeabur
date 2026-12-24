---
default: minor
---

# A service's Overview shows its state, addresses and recent history on one screen

**Overview** starts with the state in words, since when, the cause when something is wrong, and one next step. Below are the facts: each domain with what is wrong with it, the private address, and what the last deployment changed. **Recent history** puts deployments, restarts, memory, and CPU on one time axis of 1 hour, 24 hours, or 7 days, and says from when it is known. Without a metrics store, it lists the deployments and the last restart of each container, and memory and CPU are facts.

A failing service shows its last log lines. A scheduled job shows its last and next run and its last 14 runs. A database shows its address, password, and last backup in the same place, and its backups on the time axis.

In the API, a service's releases say from when they are known (`knownSince`), and a CronJob's runs say when it runs next (`nextAt`).
