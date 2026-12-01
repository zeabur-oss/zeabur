---
default: patch
---

# Builds, volumes, members and notification channels are read as typed objects

Zeabur OSS reads uploaded-folder Builds, PersistentVolumes, member bindings and Users, and notification channels through typed fields. A field of another type in one of these objects no longer shows as a value Zeabur OSS guessed at; it reads as missing.
