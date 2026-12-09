---
default: patch
---

# The account menu shows your display name

The account menu shows the display name from Zeabur Identity. Without one, it shows your user name without `zeabur:`. Other user names show in full: the browser no longer cuts them at the last `:`.

Zeabur now installs Zeabur Identity v0.3.9, whose access tokens carry the display name. A new install maps it into the cluster's user `extra`. On an existing cluster, run `zeabur-identityctl kube-config` again and install its output, as in the install guide; until then, the menu shows the user name.
