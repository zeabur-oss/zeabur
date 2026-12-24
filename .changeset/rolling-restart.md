---
default: patch
---

# Updating a new service no longer drops requests

A replica of a service created with a port waits 5 seconds before it stops, so requests move to the new one first. The review now says the same about interruptions for any number of changes: the replicas are replaced one at a time, or the service may be down briefly.
