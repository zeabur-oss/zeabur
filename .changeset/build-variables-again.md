---
default: patch
---

# Build variables can be added again after the last one is removed

When you remove the last build variable of a service, or stop building it, its Secret for build variables is deleted too. The Secret used to stay, and the next build variable couldn't be added.
