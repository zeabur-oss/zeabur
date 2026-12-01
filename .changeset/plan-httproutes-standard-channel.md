---
default: patch
---

# Domain changes read HTTPRoutes as the Gateway API standard channel defines them

Adding, redirecting and removing a domain, and the maintenance page, now read a route through the standard-channel types. A route that does not read as one, such as a rule with an unknown filter type, is treated as having no rules or hostnames instead of being read field by field.
