---
default: patch
---

# A failed cluster change lists the namespaces it created

If saving the first S3 destination fails after Zeabur creates its namespace, the error lists that namespace alongside any other objects already written.
