---
default: minor
---

# A project can't create plugin or forwardAuth Middlewares

Traefik runs a Middleware with its own permissions, which reach the whole cluster. Members can no longer create or change a Middleware of the type `plugin` or `forwardAuth` in a project. Redirects, passwords, IP limits, and every other type work as before, and so do the Middlewares you already have. An administrator can still create both types.
