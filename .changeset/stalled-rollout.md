---
default: patch
---

# A StatefulSet or DaemonSet with a pod not ready for 10 minutes fails; deploy notifications removed

A StatefulSet or DaemonSet whose pod has not been ready for 10 minutes now fails on the status light as **Not ready for over 10 minutes**, whether an update is under way or not. The rollout panel says the same, and offers **Roll back** when there is an earlier release. Zeabur does not roll back on its own. A Deployment still shows **Rollout stuck** once it passes `progressDeadlineSeconds`.

The **Deploy failed** and **Deploy succeeded** notification events are removed. The status light and the **Crash loop** notification cover a stalled rollout. A channel saved with these events keeps its other events, and drops the removed ones the next time you save it. You do not need to do anything.
