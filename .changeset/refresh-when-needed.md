---
default: patch
---

# Open pages read the cluster only while something moves

A project's page is read again every 5 seconds while a service rolls out, a build runs or a database starts. When everything is done, it stops.

After that it is read when you open the page, when you come back to the tab, after your own changes and when you select Refresh next to the update time. A page left in view does not show a change that comes from elsewhere, such as a push that starts a build, until then.

Home and the problems on the cluster page are read when you open the page and when you come back to the tab, instead of every 30 seconds.
