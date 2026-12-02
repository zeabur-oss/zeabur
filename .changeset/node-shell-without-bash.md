---
default: patch
---

# The node shell opens on a node without bash

A node shell on a node that has no `bash`, such as a k3d node, now starts `sh`. Before, the session ended at once with status 127.
