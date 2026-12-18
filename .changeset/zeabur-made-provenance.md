---
default: patch
---

# Deleting a service selects only the objects labelled `zeabur.com/service`

Zeabur now writes the label `zeabur.com/service: <service>` on what it creates for a service, beside `app.kubernetes.io/name`: the Deployment, its Kubernetes Service, Secrets, volumes, routes from "Add domain", public and private ports, build variables and autoscaler. Deleting a service selects an object by default only when it has this label or a template's label. Other tools and hand-written YAML also write `app.kubernetes.io/name`, so an object with only that label is still listed but not selected.

Objects made by an earlier version have no `zeabur.com/service` label and are listed unselected. Select them in the list to delete them with the service.
