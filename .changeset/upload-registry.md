---
default: patch
---

# An uploaded folder goes to the registry in `builds.registry`

When you upload a folder to build, Zeabur OSS now always sends it to the registry an administrator set in `builds.registry`. If Zeabur Builder issued the upload token for another registry, the upload stops and the message names both. Without `builds.registry`, the message says to set it. Zeabur Desktop and `zeaburctl ui` now read this setting from the cluster too.
