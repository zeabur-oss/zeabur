---
default: patch
---

# Domain checks recognize a matching CNAME when addresses rotate

A domain that follows the configured CNAME to a working address no longer shows “Points elsewhere” just because a separate lookup of the target returned another IP.
