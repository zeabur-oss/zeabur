---
default: patch
---

# Choose the projects SeaweedFS Operator handles

In the SeaweedFS Operator component, **Manage** now shows **Projects it handles** above **Values**. Pick the projects, or all namespaces, and Zeabur OSS writes the choice with your sign-in in the component plan. When you upgrade to chart 0.2.0 or later, the plan lists the namespaces that already hold object storage, and stops if a list would leave one out. A new project isn't added by itself: add it before its members create object storage. Members see a note on the object storage page when SeaweedFS isn't handling their project yet.
