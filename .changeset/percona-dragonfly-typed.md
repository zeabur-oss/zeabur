---
default: patch
---

# Percona MongoDB and Dragonfly objects are read by their own schemas

Zeabur now reads Percona Server for MongoDB clusters and backups, and Dragonfly instances, with types made from the CRDs of Percona Operator for MongoDB v1.23.1 and Dragonfly Operator v1.7.1. An object that does not match its definition, such as a Percona cluster without `spec.image` or a replica set without `volumeSpec`, is listed as unreadable with the reason, and a plan that creates one stops with an error naming the object, instead of showing guessed details.
