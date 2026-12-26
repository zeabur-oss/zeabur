---
default: patch
---

# The port you open is the one on the protocol you chose

A Kubernetes Service can have the same port number on TCP and on UDP, such as 53 for DNS. **Open a port** now lists them as two ports, opens only the one you choose and shows the other as not open. Closing works the same way. The review and the list say `53/UDP` when the port isn't TCP.

The Service that opens a UDP port is now named like `dns-public-53-udp`. A UDP port that an earlier version opened stays open, and you can still close it. To open the same number on TCP as well, close that UDP port first, then open both.

In the API, a `publicPort` change must name its `protocol`: `TCP`, `UDP` or `SCTP`. The port that a public port opens and the plan's warnings about public ports have `protocol` too, and each port of a Service has `transport`.
