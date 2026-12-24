---
default: minor
---

# `zeaburctl lint` lists what a namespace is missing and why its services fail

`zeaburctl lint -n <namespace>` prints the suggestions and diagnoses that the web interface shows, with their fixes and sources, and `--output json` gives them to scripts and coding agents. Without `-n` it reads every namespace you can read. It works on any Kubernetes cluster, needs no Zeabur label, changes nothing, and exits with a non-zero code for a warning or a failing service.

A new suggestion covers a database that runs from a plain PostgreSQL, MySQL, MariaDB, MongoDB, Redis or Valkey image on a disk without a backup schedule. It names the operator in Zeabur Catalog that can back it up and run replicas, and opens the form that creates one.
