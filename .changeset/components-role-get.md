---
default: patch
---

# The ClusterRole for Components opens the page

**Cluster** → **Components** stayed closed even after an administrator applied the ClusterRole the page offers. The role could only list objects, but Zeabur also reads some of them by name. The role now has both rights, and covers the objects of the components you install from the catalog. The missing rights on the page match it.

If you applied the old role, copy it again from the page and apply it. Do the same if the page closes after someone installs another component.
