---
default: patch
---

# The address check no longer reports what it can't know

- A private address that sends to a port number the containers don't declare is shown as unknown. It's no longer reported as a problem, and Zeabur OSS no longer offers to change the port: a program can listen on a port without declaring it.
- A port given by name must be declared for the same protocol. A TCP address that names a UDP port is now reported.
- A new domain is no longer offered a Gateway's TCP, UDP or TLS listeners.
- After you change a route, it waits for the Gateway to report on the new version. An earlier answer no longer shows it as accepted or refused.
