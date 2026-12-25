---
default: minor
---

# `zeaburctl lint` lists what a namespace is missing and why its services fail

`zeaburctl lint -n <namespace>` prints the suggestions and diagnoses that the web interface shows, with their fixes and sources. Scripts and coding agents can read them with `--output json`. Without `-n`, it reads every namespace you can read except the ones of system components: Kubernetes, Zeabur and the components it installs. It works on any Kubernetes cluster, for namespaces that aren't projects too, and changes nothing. A warning or a failing service gives a non-zero exit code.

A new suggestion covers a database that runs from a plain PostgreSQL, MySQL, MariaDB, MongoDB, Redis or Valkey image on a disk without a backup schedule. It names an operator in Zeabur Catalog that gives a database backups and replicas, and links to the form that creates a new one.
