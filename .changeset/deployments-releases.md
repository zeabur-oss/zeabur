---
default: patch
---

# The Deployments tab lists releases

- One row per release, the running one first, with its image, time, who started it and its pods.
- Warnings, terminations and writes nest under the release they happened in, as a count that opens.
- Roll back stays on each older release; the Events view keeps the raw events.
- A service with no release kept says so, not "No deployments yet".
