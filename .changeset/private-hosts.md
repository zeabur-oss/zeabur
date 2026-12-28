---
default: major
---

# Declare private hosts before upgrading the panel

Add each private host and port the panel needs to `allowedPrivateHosts` or `ZEABUR_ALLOWED_PRIVATE_HOSTS` (default port 443). Include Velero's S3 download endpoints, registries and their sign-in and layer hosts, GitHub App API overrides and catalog download hosts. Skip the build registry, metrics and logs Services, catalog and GitHub API already named at startup.

The panel can no longer read backups from an undeclared private host. Velero can still make backups. If the panel can't read an image, enter its port to deploy it.
