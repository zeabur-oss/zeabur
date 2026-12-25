---
default: minor
---

# Home shows problems, recent projects and how full each server is

The first line on Home says how many problems affect services and how many other things need attention. The list below it starts with the problems that affect services, and each row has one button that opens the page where you fix it.

The list also has things that need action without affecting a service: a cluster backup that failed, a member with no sign-in method and no valid invitation, an expired API token, a security update for Zeabur OSS, and a Kubernetes version that is no longer supported.

Below the list, Home shows the three projects with the most recent changes, and how much memory and disk each server uses. The cluster totals, the list of services that are rolling out and the number of cluster notices are gone from Home. The Cluster page and the project pages show them.

When a read fails, Home says that it couldn't check everything instead of saying that all services are running.
