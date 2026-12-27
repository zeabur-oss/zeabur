---
default: patch
---

# The server's log says why an image on a private network couldn't be read

When Zeabur OSS can't connect to an image's registry on a private network, the form asks for the port and the image can still be deployed. The reason, such as a certificate that isn't trusted, is in the log of Zeabur's server. Zeabur Desktop and `zeaburctl ui` still give the reason in the answer.
