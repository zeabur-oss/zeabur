---
default: patch
---

# Open pages read the cluster less often while nothing changes

Home and the problems on the cluster page are read when you open the page and when you come back to the tab, instead of every 30 seconds.

A project's page reads the project every 5 seconds while a service rolls out, and every 15 seconds otherwise. Its list of problems is read again when something in the project changed.
