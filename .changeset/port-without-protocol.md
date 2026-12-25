---
default: patch
---

# A template upgrade can keep a changed port that names no protocol

When you upgrade an app from a template and choose to keep a port setting that something else changed, Zeabur OSS now finds the port even if the template doesn't name its protocol.
