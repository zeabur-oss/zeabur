---
default: patch
---

# Each read in the API answers with its content or its error

Usage, volumes, history, logs and Gateways in the API used to pair a list with a `state`, a `message` and `errors`. Each now has one value: `{"items": […]}` or `{"error": {…}}`, where `error.code` is `404` when the component is not installed and `403` when access is refused.
