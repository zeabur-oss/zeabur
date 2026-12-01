---
default: patch
---

# HTTPRoutes are read as the Gateway API standard channel defines them

A route that sets only `useDefaultGateways` and lists no `parentRefs` is now reported as attached to nothing, because that field is part of the experimental channel. Routes are read through the standard-channel types, so a route whose status lacks a field the API requires, such as a condition's `lastTransitionTime`, is not read.
