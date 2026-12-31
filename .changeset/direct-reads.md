---
default: patch
---

# Two people can change different labels of a server at once

If two people change different labels of the same server, Zeabur OSS now keeps both changes. If they change the same label, the last change wins. Before, the second person had to start again.
