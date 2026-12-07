---
default: patch
---

# Database and object storage readiness from kstatus

A database and an object storage in the API send `status` (health and word, as a service does) in place of `state`. They also send `conditions` as the operator writes them, and `readiness` by the kstatus generic rule when the operator writes conditions. CloudNativePG, MariaDB Operator, MOCO and SeaweedFS send `readiness`; Dragonfly and the MongoDB operators write only a phase, so they send none.
