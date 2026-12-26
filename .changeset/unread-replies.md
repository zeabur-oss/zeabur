---
default: patch
---

# A lost reply no longer leaves a template upgrade stuck

- If the cluster saved the record of a new deployment but its reply was lost, **Review what's left** finishes the same upgrade.
- When the cluster can't tell whether a change arrived, the review says so instead of saying that it was not made.
- If a cluster policy refuses the deployment record, the review shows the reason the policy gives.
- When an upgrade stopped partway, its form shows both the version that runs and the one that was recorded.
