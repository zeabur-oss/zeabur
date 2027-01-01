---
default: patch
---

# A correct CNAME is no longer reported as pointing elsewhere

In a project whose Ingresses are served at both an IP address and a host name, a domain with a correct CNAME to that host name could be shown as pointing elsewhere. The domain check now follows the CNAME in this case too.
