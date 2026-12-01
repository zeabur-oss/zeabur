---
default: patch
---

# A route with a filter Zeabur does not know no longer refuses the project

An HTTPRoute with a filter or a field outside the standard Gateway API channel now reads, so the project page and its plans work. A route with a field that does not read at all stays on the project page with that field named, and a plan stops only when it could change that route, a hostname, or a Service the route may send to.
