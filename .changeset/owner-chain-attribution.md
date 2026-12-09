---
default: patch
---

# Objects that own or are owned by a service's objects go with the service

An object that owns an object a service uses, such as an External Secrets `ExternalSecret` that writes a Secret the service reads, now goes with that service instead of Other resources. So does an object owned by an object of the service, such as a K8up `Restore` owned by the service's claim.

A restore Zeabur creates is now owned by the claim it restores, so it goes with the claim and Kubernetes deletes it with the claim.
