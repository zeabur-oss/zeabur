---
default: patch
---

# Small faults in deleting objects, plan diffs and applies

Deleting an object from its page is refused when the object changed or was replaced since it was read. A very large plan diff no longer freezes the page: the changed part shows as removed lines, then added lines. An apply no longer waits for the experience program before it answers.
