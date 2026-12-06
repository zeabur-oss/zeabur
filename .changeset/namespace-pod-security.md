---
default: patch
---

# A component's namespace gets the Pod Security level it declares

Zeabur sets a component's namespace to the Pod Security level the component declares. Before, Zeabur kept a namespace's level when it was looser. Now Zeabur keeps the current level only when Pods in the namespace break the declared level, and the plan shows the Pods that break it.
