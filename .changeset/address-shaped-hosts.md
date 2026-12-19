---
default: patch
---

# A word in a variable's text no longer counts as a connection to a Service

A variable whose value is a sentence, such as `use the api with care`, no longer connects its service to the `api` Service. In text, a Service name counts only where it reads as an address: in a URL, before a port, after `@`, or with the namespace's DNS suffix. A value that is only a name, or a list of names, still counts.
