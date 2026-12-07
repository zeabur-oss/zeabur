---
default: patch
---

# Zeabur makes a template's passwords and keys when you apply

- Deploying a template no longer makes its passwords and keys in the browser. The plan shows the Secret that holds them with a stand-in for each value, and Zeabur OSS makes new values when the change is applied.
- A `create` change of a Secret takes `generate`: the `stringData` keys whose values the apply makes as random bytes (`bytes` 12 to 64, `encoding` `base64url` or `hex`). The plan object has `fill` of type `random`.
- The `template` change creates the Secrets of the template's generated inputs; a request no longer sends them as `create` changes.
