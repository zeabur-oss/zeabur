---
default: patch
---

# Object storage keys and connections are read more carefully

Files uses the same key as Connection. A key whose user has rights in a bucket shows as managed outside Zeabur. A gateway that accepts only HTTPS says that Zeabur can't open its files yet.
