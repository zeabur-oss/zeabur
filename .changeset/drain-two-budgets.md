---
default: patch
---

# Server maintenance names a service that two disruption budgets keep from moving

Kubernetes refuses to move a pod that more than one PodDisruptionBudget selects, whatever they allow. The maintenance page now says so before the move, with the name of each budget.
