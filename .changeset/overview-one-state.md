---
default: patch
---

# A service's Overview says one state that includes its domains

- A running service whose domain isn't set up, points to another server or can't be reached no longer shows a green "Ready": the status names the domain.
- Each domain and the private address show once, as one line with its state, inside the status card. The DNS record to add is in Networking.
- The Connections card lists only the services this one connects to.
- Recent warnings that no cause explains are one line that leads to Deployments, in place of a card.
