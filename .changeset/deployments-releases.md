---
default: patch
---

# The Deployments tab lists releases

- One row per release, the running one first, with its image, time, who started it and its pods.
- Below the releases, **Recent activity** counts the warnings, crashed containers and object writes the cluster still keeps for the service, and opens to list them newest first.
- Roll back stays on each older release; the Events view keeps the raw events.
- A service with no release kept says so, not "No deployments yet".
