---
default: patch
---

# A plan doesn't write over what isn't its own

- Password protection and an uploaded certificate name the Secret or Middleware that already has their name, and leave it as it is. Changing the password changes only the `users` key.
- When a domain leaves a shared Ingress or HTTPRoute, its own route gets a name that is free.
- A build keeps the Secret with its credentials while one of its variables still reads it.
