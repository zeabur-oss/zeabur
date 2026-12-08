---
default: patch
---

# Every change in a plan shows what the server would store

A plan now sends every write to Kubernetes as a dry run before it shows the change, and shows the object as the server answers it: its defaults, such as the rolling update settings of a Deployment, come from the cluster and not from Zeabur. A YAML edit of a Secret sends the values typed as `stringData`, and changes only what the edit changed, after a check that each metadata field it changes, such as the labels, annotations or finalizers, is still as read.
