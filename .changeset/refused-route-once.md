---
default: patch
---

# A domain that its Gateway refuses is shown once

When a Gateway refuses an HTTPRoute, the services that the route sends requests to show it as a problem. The project's suggestions no longer repeat it. If the route belongs to no service, it stays in the suggestions.
