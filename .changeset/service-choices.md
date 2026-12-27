---
default: patch
---

# New services keep the port and route you choose

Compose asks you to leave out services with zero replicas or start them with one and pause them after import. When you set both a service port and `PORT`, they must agree. The domain form uses the route you choose, and renaming a Gateway domain checks the new name against its listeners. Ending input at a `zeaburctl up` prompt cancels the upload.
