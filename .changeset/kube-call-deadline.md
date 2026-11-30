---
default: patch
---

# A slow cluster no longer holds a page open

Every call to kube-apiserver now has a 30-second deadline. A call that passes it answers as a problem that says kube-apiserver did not answer in time, instead of waiting for up to five minutes. Opening a terminal, running a command and following logs are not cut off.
