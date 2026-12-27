---
default: patch
---

# Deleting an object from its page can't delete a new one of the same name

When the object on the page is gone and a new one has its name, the deletion is refused and says so. A very large YAML diff no longer freezes the page: the changed part shows as removed lines, then added lines. Applying changes no longer waits for the experience program's report to be sent.
