---
default: minor
---

# A service's Overview shows its state, domains and recent history on one screen

**Overview** starts with the state in words, since when or why, and at most two buttons for the next step. **Why and what to do** opens the evidence, the raw error, and **Copy diagnosis**. Below are the facts, one line each: every domain with what is wrong with it, and what the last deployment changed. The cause and the fix of a domain are on **Networking**. **Recent history** puts deployments, restarts, memory, and CPU on one time axis of 1 hour, 24 hours, or 7 days, and says from when it is known. Without a metrics store, it lists the deployments and the last restart of each container, and memory and CPU are facts.

A failing service shows its latest logs. A scheduled job shows its last and next run and its last 14 runs, and all runs are on the **Runs** tab. A database shows its address, password, last backup, and replicas, with the rest under **See connection details**. **Refresh** and the time of the last update are in the page's menu.

In the API, a service's releases say from when they are known (`knownSince`), and a CronJob's runs say when it runs next (`nextAt`).
