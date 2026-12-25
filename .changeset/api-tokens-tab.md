---
default: minor
---

# API tokens have their own tab, and an expired one is renewed from its row

**Members** now has two tabs, **Members** and **API tokens**. An expired token has **Renew** on its row. A token opens in one drawer with its expiry, its access in each project and its deletion, and each says what happens to the programs that use it.

A new token needs a role in at least one project. Once it's created, choose how you use it: **kubectl or CI** gives a kubeconfig to copy or download, and **Call the API** gives the address, the token and the CA certificate. If the cluster has no Kubernetes API address set, Zeabur OSS asks for it and fills it in. If you close the token before you copy it, Zeabur OSS asks first, because it's shown only once.

The tab also opens for someone who can't read the cluster's members. In the answer to `GET /api/v1/members`, `items` now holds the list of members or the reason it couldn't be read, like `invitations` and `apiTokens`.
