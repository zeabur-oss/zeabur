---
default: patch
---

# Compose import lists every form of privileged and cap_add

A Compose import now lists `privileged` when it is a string such as `"true"`, `yes` or a variable
that becomes one, as Docker Compose reads it. A `privileged`, `network_mode`, `pid`, `cap_add` or
`devices` value that Zeabur cannot read is listed as left out, instead of being skipped without a
word.
