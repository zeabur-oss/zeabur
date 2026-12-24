---
default: minor
---

# Home says what is wrong, what changed and whether there is room

The first line on Home says how many problems stop a service and how many other things need attention. The list below it starts with the problems that stop a service, and each row has one button that leads to the fix.

The list now also has what someone must act on before it stops a service: a cluster backup that failed, a member who can't sign in and whose invitation has expired, an expired API token, and a Kubernetes version that is no longer supported. You see them only if you can open the page they belong to.

Below the list are the three projects that changed last, and each server with its memory and disk. The cluster totals, the list of rolling services and the number of cluster notices are gone from Home; the Cluster page and the project pages show them.

When a read fails, Home says that it couldn't check everything instead of saying that all services are running.
