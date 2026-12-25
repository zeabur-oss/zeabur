---
default: patch
---

# An upgrade can leave out a changed port that names no protocol

When you upgrade a component and keep a port setting that something else changed, Zeabur OSS now finds the port even if it names no protocol.
