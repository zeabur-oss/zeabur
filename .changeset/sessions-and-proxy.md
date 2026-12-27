---
default: patch
---

# You stay signed in when the sign-in service is busy

When Zeabur Identity is busy or fails, your session goes on, and Zeabur OSS tries again after a few seconds. When you sign out, your session is over at once, also while it is being renewed.
