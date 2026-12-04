---
default: patch
---

# The project overview counts databases as services

The services table on a project's overview now lists the project's databases with the services, with their state, ready members and restarts, and sorts and filters them together. The service count and the health badge include them, so the overview, the sidebar and the projects list give the same number. The separate Databases panel is gone; New → Database still creates one. A project with only a database no longer shows the first-steps page.
