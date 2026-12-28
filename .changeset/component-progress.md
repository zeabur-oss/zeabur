---
default: minor
---

# Inspect component progress from the dashboard or zeaburctl

The component panel shows what is happening, the cause when known and what to do next. Open settings from the panel or expand **Details** for the step, Helm release and object the cluster is waiting for.

Cluster administrators can run `zeaburctl components status <id>` to see the current step, what it is waiting for and what to do next. Add `--output json` for scripts or `--action remove` to inspect a removal. `zeaburctl doctor` summarizes unfinished installations and gives the command for details.
