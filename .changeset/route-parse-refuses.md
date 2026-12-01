---
default: patch
---

# A plan over an HTTPRoute that does not read is refused

A route with a field the Gateway API standard channel does not define, such as a filter of an unknown type, used to read as a route without rules and hostnames, so adding, renaming, redirecting or removing a domain could miss it. The plan is now refused, and the problem names the route and what failed to read.
