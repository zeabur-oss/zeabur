---
default: patch
---

# Error pages are made before the domains use them

When you turned on error pages, Zeabur OSS pointed the Ingress at their Service and Middleware before it made them. Every domain of that Ingress answered 404 until they were there, and stayed offline when the apply stopped in between. They are now made first. Traefik can still answer 404 for a second or two while it reads the change.
