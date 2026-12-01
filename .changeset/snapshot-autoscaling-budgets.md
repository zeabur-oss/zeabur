---
default: patch
---

# The project snapshot reads autoscalers and disruption budgets

Zeabur now lists a namespace's HorizontalPodAutoscalers and PodDisruptionBudgets with the person's credential and attributes each to the workload it names or selects. A person who may not list one of these kinds sees it under `unreadable`, as with the other kinds.
