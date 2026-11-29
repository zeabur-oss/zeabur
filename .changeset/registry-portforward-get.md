---
default: patch
---

# zeaburctl up can reach the build registry again

The registry role now also grants `get` on `pods/portforward`. kube-apiserver checks a port-forward over WebSocket as `get`, so `zeaburctl up` from a Developer's computer was refused at the registry.
