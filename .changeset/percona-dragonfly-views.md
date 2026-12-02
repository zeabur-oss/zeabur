---
default: patch
---

# Percona MongoDB and Dragonfly objects read through the fields Zeabur uses

A Percona MongoDB cluster or backup, or a Dragonfly store, with a field of another shape than its CRD gives it now stays in the list. Only what needs the field is left out, such as the state or the connection, and the database page names the field. A newer operator that adds a field or a value of an enum still reads.
