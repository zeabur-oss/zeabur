---
default: patch
---

# The server builds a new group of shared variables

- `POST /api/v1/projects/{project}/shared-variables/plan` (`planSharedVariables`) takes `{name, kind, values}`, where `kind` is `ConfigMap` or `Secret`, and returns a `Draft` that creates the object with the `zeabur.com/shared-variables` label. A Secret keeps the values in `stringData`.
- The web no longer writes this label itself.
