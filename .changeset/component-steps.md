---
default: patch
---

# Installing a component writes only the step you reviewed

Reading how far an install has come no longer starts its next step. Zeabur OSS writes a step only when the page asks for that step, and only the objects that you saw in the review. If the step changed since then, the install stops and shows the new plan. Two tabs that install the same component write each step once.

A step or health check in progress names the object it waits for. When a write is refused halfway, the message lists the objects that were already written, and says when it's unknown whether a write was made.

For the API, `POST /cluster/components/{id}/apply` now takes `catalogVersion` and `step`, and a plan names the step that is due in `next`.
