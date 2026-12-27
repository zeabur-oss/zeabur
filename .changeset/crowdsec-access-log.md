---
default: patch
---

# CrowdSec warns when it can't understand the access log

**Cluster > Security** now warns when CrowdSec reads Traefik's access log but can't parse a single line. Set the log format to JSON so CrowdSec can detect new attacks.
