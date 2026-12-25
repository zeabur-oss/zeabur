---
default: minor
---

# Events are on the Logs tab

**Logs** of a service now switches between **Application**, **Requests** and **Events**, so what Kubernetes did sits next to what the service wrote. Databases and object stores have the same switch in place of their **Events** tab. Events with the same cause share a row across replicas, in plain words with the original message below. A Viewer, who can't read logs, still sees the events, in a tab named **Events**. Old links to events still work.

**Deployments** now lists deployments only.
