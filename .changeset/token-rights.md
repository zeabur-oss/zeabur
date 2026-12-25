---
default: minor
---

# See when an API token can do more than its roles say

If someone gave an API token rights outside Zeabur, for example with `kubectl`, its page now says so: "Can also read secret values in payments, given outside Zeabur", with the name of the binding. Zeabur OSS asks Kubernetes what the token can really do. Only administrators see it.
