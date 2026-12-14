---
default: patch
---

# Secret values that are not strings stay hidden

An error about a Secret write no longer quotes a `data` or `stringData` value that is a number,
a boolean, a list or a map. Before, only string values were hidden.
