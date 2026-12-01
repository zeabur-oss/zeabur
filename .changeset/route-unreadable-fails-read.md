---
default: patch
---

# A route outside the Gateway API standard channel fails the read of its project

An `HTTPRoute` that does not read as a standard-channel route, such as one with a filter type from the experimental channel, now fails the read of its project and the error names the route. Before, the project views left it out and only a change that looked routes up refused.
