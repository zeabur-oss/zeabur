---
default: patch
---

# Secret key changes show what the server would store

A change to one key of a Secret now shows the Secret as Kubernetes would store it, taken from a dry run of the write, and never shows a value. The write fails if the Secret changed after the plan, so it no longer overwrites another change. To edit keys, a person now needs `get` on the Secret.
