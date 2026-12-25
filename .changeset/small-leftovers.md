---
default: patch
---

# Small faults in deleting objects, plan diffs and applies

Deleting an object from its page is refused when that object is gone and a new one has its name. A very large plan diff no longer freezes the page: the changed part shows as removed lines, then added lines. An apply no longer waits for the experience program before it answers.
