---
default: major
---

# Security keys only is stored under `admin-sign-in`

**Security keys only** in **Cluster** → **Settings** sets `admin-sign-in` in the ConfigMap `zeabur-identity-settings`. The page also shows the values `any` and `passkey` when you set them with kubectl, and keeps them until you turn the switch on.

If **Security keys only** is on, the Helm upgrade stops until the sign-in setting for administrators has its new name. The message names the script that changes it. With Argo CD, run the script before you sync. See the [upgrade notes](https://oss.zeabur.com/docs/zeabur/upgrade/notes#before-the-upgrade).

In the API, `adminSignIn` replaces `adminAal3` in `/api/v1/settings/sign-in`.
