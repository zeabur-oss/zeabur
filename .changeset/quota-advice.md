---
default: patch
---

# Limits and server advice match what the cluster will do

A change that removes some replicas and adds others is checked as a whole against the project's limits, so it is no longer refused when the result fits. A larger reservation is checked too, before anything is changed. When you reserve a server, Zeabur OSS also names the stopped services and scheduled tasks whose disk is only on that server. A service that can't start because its data is on a server that is gone or reserved says so, and a suggested reservation above a maximum says which maximum to raise.
