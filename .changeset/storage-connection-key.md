---
default: patch
---

# Object storage keys and connections are read more carefully

Files uses the same key as Connection. A key whose user has rights in a bucket shows as managed outside Zeabur OSS. Object storage that accepts only HTTPS says that its files can't be opened there yet.
