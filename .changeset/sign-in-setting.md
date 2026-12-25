---
default: major
---

# Security keys only is stored under `admin-sign-in`

**Security keys only** in **Cluster** → **Settings** sets `admin-sign-in` in the ConfigMap `zeabur-identity-settings`. The page also shows the values `any` and `passkey` when you set them with kubectl, and keeps them until you turn the switch on.

Zeabur Identity no longer reads the older key `admin-aal3`, and Zeabur OSS doesn't convert it. Before you upgrade, check whether your cluster has it:

```sh
kubectl -n zeabur-identity get configmap zeabur-identity-settings -o jsonpath='{.data.admin-aal3}{"\n"}' --ignore-not-found
```

If it prints `true`, make sure that every admin has a security key or a passkey stored on a single device, then run:

```sh
kubectl -n zeabur-identity patch configmap zeabur-identity-settings --type merge -p '{"data":{"admin-sign-in":"device-bound-passkey","admin-aal3":null}}'
```

Without this step, admins can also sign in with any passkey, or with a password and a code from an authenticator app.

In the API, `adminSignIn` replaces `adminAal3` in `/api/v1/settings/sign-in`.
