---
default: patch
---

# A stalled StatefulSet or DaemonSet notifies, with a link to roll back

A StatefulSet or DaemonSet that is rolling out and has a pod not ready for 10 minutes now counts as a stuck rollout, as a Deployment does once it passes `progressDeadlineSeconds`. The status light says the rollout is stuck, and the **Deploy failed** notification fires for all three kinds. The **Deploy succeeded** notification also covers StatefulSets and DaemonSets. Both notifications link to the service, where you can confirm a plan that sets the previous release back. Zeabur does not roll back on its own.
