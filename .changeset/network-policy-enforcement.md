---
default: minor
---

# Warn when project network policies have no effect

The cluster page and `zeaburctl doctor` warn about project isolation on KubeSolo and on clusters whose administrators mark NetworkPolicy enforcement as disabled. The cluster gaps API returns the new fix kind `manual` when a cluster administrator must act.
