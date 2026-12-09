---
default: patch
---

# Stricter plan scope, API headers and GitHub App redirect

A project's apply takes a cluster-scoped write only when it is the project's own Namespace. Every `/api` answer carries `X-Content-Type-Options: nosniff`. Creating a GitHub App sends you back only to Zeabur's own origin, the same scheme, host and port as the public URL. The agent skill tells the agent never to print a Secret's values.
