---
default: minor
---

# See what would hold replicas back before you move them off a node

The **Move replicas off** dialog now lists the replicas that a PodDisruptionBudget does not let go right now, and the replicas that can be moved but that no other node can run, because their volume is only on this node or no other node has the labels they require. When you cannot read some of this, the dialog says what is missing.
