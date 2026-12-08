---
default: patch
---

# Plan and apply from the command line

`zeaburctl plan --project <project>` saves the writes of a change to a file: a template (`--template`), the objects of a YAML file (`-f`) or any API `PlanRequest` (`--request`). It prints each write, the fields Helm, Argo CD, Flux or kubectl writes back, the risk and the warnings, or the API's answer with `--output json`. `zeaburctl apply plan.json` sends those writes back unchanged, and the server refuses a plan the cluster no longer matches. The prompt that has a coding agent deploy a template now uses them, so the agent shows you the plan before it writes.
