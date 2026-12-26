---
default: patch
---

# Several changes in one review no longer get in each other's way

You can now do these together in one review:

- edit a container and roll the service back
- change the number of replicas and edit another part of the service's YAML
- remove every domain of a route
- edit a Secret and add a disk
