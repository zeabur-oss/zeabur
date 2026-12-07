---
default: patch
---

# Zeabur makes a template's passwords and keys when you apply

- Deploying a template no longer makes its passwords and keys in the browser. The plan shows the Secret that holds them with a stand-in for each value, and Zeabur OSS makes new values when the change is applied.
- The `template` change creates the Secrets of the template's generated inputs; a request no longer sends them as `create` changes. A plan object for such a Secret has `fill` of type `generated`.
- An apply refuses with `409` when the template's generated keys changed after the plan.
