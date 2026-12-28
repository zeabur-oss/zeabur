---
default: minor
---

# Keep builds on servers of their own

With two or more servers and Zeabur Builder, **Who can use it** on a server's page has a third choice, **Only for builds**. New builds of every project then run on that server, and services no longer start there. Services that already run there stay until their next restart or deployment. Choose **All services** to undo it.

For administrators, a recent build on the **Deployments** tab also shows the server it ran on.
