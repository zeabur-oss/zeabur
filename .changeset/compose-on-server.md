---
default: patch
---

# Import a Docker Compose file through the API

The `compose` change of the plan API takes a Compose file, the databases and object storage an operator should create in place of their images, and the public domains. The server then creates every service in one plan, with the connection variables already pointing to the new databases. The **Docker Compose** form uses the same change, so agents and scripts get the same result as the interface. Object storage has a `createObjectStorage` change that creates the store, its access key and its buckets together.
