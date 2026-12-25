---
default: patch
---

# Several small fixes in the CLI, the cluster page and restores

`zeaburctl ui` ends at most 5 seconds after Ctrl-C, also while a log is open.

The Cluster page names the next Kubernetes minor version, one ahead of yours, when an upgrade plan points further ahead.

A restore into an existing disk is refused while a pod uses the disk through a generic ephemeral volume.

A message about an image registry or a download names an address by its scheme, host and path.

Each hostname has a redirect of its own, also when two hostnames differ only in a dot and a dash, such as `a.b.example.com` and `a-b.example.com`. Redirects that you have keep working.

Each namespace that you let into a project has a policy of its own, also when its name is long.

The Cluster page says when the NetworkPolicy of the metrics or log store differs from the default, and leaves it as it is.

The install guide says how to run only the step that failed again when cert-manager didn't install.
