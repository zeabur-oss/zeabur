---
default: patch
---

# Components install through Zeabur Catalog's engine

Zeabur plans and applies cluster components with the engine that Zeabur Catalog releases, so a component installs the same way from Zeabur and from `zeabur-catalog install`. An install that needs a newer CRD than one another tool installed, such as Gateway API's, now says which CRD and which versions, and how to fix it. The plan of a removal lists the namespaces it leaves. A cert-manager install finishes once its ACME issuers have registered their accounts.
