---
default: patch
---

# Several small fixes in the CLI, the cluster page and restores

`zeaburctl ui` ends at most 5 seconds after Ctrl-C, also while a log is open.

The Cluster page names the next Kubernetes minor version, one ahead of yours, when an upgrade plan points further ahead.

A restore into an existing disk is refused while a pod uses the disk through a generic ephemeral volume.

A message about an image registry or a download names an address by its scheme, host and path.
