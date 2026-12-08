---
default: patch
---

# A stalled StatefulSet or DaemonSet shows on the status light; deploy notifications removed

A StatefulSet or DaemonSet that is rolling out and does not finish within 10 minutes now counts as stalled, as a Deployment does once it passes `progressDeadlineSeconds`. The status light shows **Rollout stuck** while an old replica still serves, and fails when none does.

The **Deploy failed** and **Deploy succeeded** notification events are removed. The status light and the **Crash loop** notification cover a stalled rollout. A channel saved with these events keeps its other events, and drops the removed ones the next time you save it. You do not need to do anything.
